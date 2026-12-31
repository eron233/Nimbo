//! How often pages may run an animation frame.
//!
//! Servo starts a new animation frame every 1000/120 ms for as long as a page animates
//! (servo-paint 0.9.0, `TimerRefreshDriver`). Each frame runs the page's
//! `requestAnimationFrame` callbacks, CSS animations, layout and a full render. Sites that
//! animate forever (a carousel, a spinner, an ad) therefore kept a whole core busy with
//! nobody touching them: Bing, Outlook, microsoft.com and AliExpress in the 29/12/2026 run
//! of tools/top-sites. Nimbo installs its own driver instead:
//!
//! - 60 frames a second while the user is acting on the window (scrolling, typing, pointing);
//! - 30 once the user has been still for a moment;
//! - 15 after ten seconds without input, unless the page is playing sound or video;
//! - 5 while another window has the focus.
//!
//! The 15 step is for pages whose own animation loop forces a full layout at every frame,
//! which Servo does far slower than Chrome: microsoft.com's store assistant redraws at every
//! frame and kept a core busy at 30 frames a second (tools/top-sites probe, 30/12/2026).
//!
//! Hidden tabs already run none: Servo does not animate a hidden `WebView`.
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use euclid::default::Size2D;
use servo::{DeviceIntRect, OffscreenRenderingContext, RefreshDriver, RenderingContext, RgbaImage};
use surfman::{Adapter, Connection, Surface, SurfaceTexture};
use winit::dpi::PhysicalSize;

/// The time between two frames, from whether the window has the focus and how long ago the
/// user last acted on it.
pub(crate) fn frame_interval(window_focused: bool, since_input: Duration, playing: bool) -> Duration {
    if !window_focused {
        Duration::from_millis(200)
    } else if since_input < Duration::from_millis(1500) {
        Duration::from_micros(16_667)
    } else if playing || since_input < Duration::from_secs(10) {
        Duration::from_micros(33_333)
    } else if nimbo::diagnostics::experiment("ocioso-5") {
        Duration::from_millis(200)
    } else {
        Duration::from_micros(66_667)
    }
}

type Callback = Box<dyn Fn() + Send + 'static>;

struct Shared {
    start: Instant,
    focused: AtomicBool,
    /// Whether the shown page plays sound or video.
    playing: AtomicBool,
    /// Milliseconds after `start` of the last input.
    last_input: AtomicU64,
    waiting: Mutex<Vec<Callback>>,
    wake: Condvar,
}

impl Shared {
    fn interval(&self) -> Duration {
        let since = self.start.elapsed().saturating_sub(Duration::from_millis(self.last_input.load(Ordering::Relaxed)));
        frame_interval(self.focused.load(Ordering::Relaxed), since, self.playing.load(Ordering::Relaxed))
    }
}

/// What the window tells the driver. Cheap to clone.
#[derive(Clone)]
pub(crate) struct Pacer(Arc<Shared>);

impl Pacer {
    pub(crate) fn new() -> Self {
        let shared = Arc::new(Shared {
            start: Instant::now(),
            focused: AtomicBool::new(true),
            playing: AtomicBool::new(false),
            last_input: AtomicU64::new(0),
            waiting: Mutex::new(Vec::new()),
            wake: Condvar::new(),
        });
        let thread_shared = Arc::downgrade(&shared);
        // Ends with the browser: the thread only holds a weak reference between frames.
        let _ = thread::Builder::new().name("NimboFramePacer".into()).spawn(move || {
            let mut last_frame = Instant::now();
            loop {
                let Some(shared) = thread_shared.upgrade() else { return };
                let mut waiting = shared.waiting.lock().unwrap_or_else(|e| e.into_inner());
                while waiting.is_empty() {
                    let (guard, timeout) = shared.wake.wait_timeout(waiting, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner());
                    waiting = guard;
                    if timeout.timed_out() && waiting.is_empty() && Arc::strong_count(&shared) == 1 {
                        return;
                    }
                }
                let due = last_frame + shared.interval();
                let now = Instant::now();
                if now < due {
                    // Input during the wait shortens it; wake up to recompute.
                    drop(shared.wake.wait_timeout(waiting, (due - now).min(Duration::from_millis(16))));
                    continue;
                }
                let callbacks = std::mem::take(&mut *waiting);
                drop(waiting);
                last_frame = Instant::now();
                for callback in callbacks {
                    callback();
                }
            }
        });
        Self(shared)
    }

    pub(crate) fn set_focused(&self, focused: bool) {
        self.0.focused.store(focused, Ordering::Relaxed);
        self.0.wake.notify_one();
    }

    pub(crate) fn set_playing(&self, playing: bool) {
        self.0.playing.store(playing, Ordering::Relaxed);
    }

    pub(crate) fn user_acted(&self) {
        let now = u64::try_from(self.0.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.0.last_input.store(now, Ordering::Relaxed);
        self.0.wake.notify_one();
    }
}

struct Driver(Pacer);

impl RefreshDriver for Driver {
    fn observe_next_frame(&self, start_frame_callback: Callback) {
        let shared = &(self.0).0;
        shared.waiting.lock().unwrap_or_else(|e| e.into_inner()).push(start_frame_callback);
        shared.wake.notify_one();
    }
}

/// The page's rendering context, unchanged except that its frames start with [`Pacer`].
pub(crate) struct PacedContext {
    inner: Rc<OffscreenRenderingContext>,
    driver: Rc<Driver>,
}

impl PacedContext {
    pub(crate) fn new(inner: Rc<OffscreenRenderingContext>, pacer: &Pacer) -> Self {
        Self { inner, driver: Rc::new(Driver(pacer.clone())) }
    }
}

impl RenderingContext for PacedContext {
    fn prepare_for_rendering(&self) {
        self.inner.prepare_for_rendering();
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        self.inner.read_to_image(source_rectangle)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.inner.size()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        self.inner.resize(size);
    }

    fn present(&self) {
        self.inner.present();
    }

    fn make_current(&self) -> Result<(), surfman::Error> {
        self.inner.make_current()
    }

    fn gleam_gl_api(&self) -> Rc<dyn gleam::gl::Gl> {
        self.inner.gleam_gl_api()
    }

    fn glow_gl_api(&self) -> Arc<egui_glow::glow::Context> {
        self.inner.glow_gl_api()
    }

    fn create_texture(&self, surface: Surface) -> Option<(SurfaceTexture, u32, Size2D<i32>)> {
        self.inner.create_texture(surface)
    }

    fn destroy_texture(&self, surface_texture: SurfaceTexture) -> Option<Surface> {
        self.inner.destroy_texture(surface_texture)
    }

    fn connection(&self) -> Option<Connection> {
        self.inner.connection()
    }

    fn refresh_driver(&self) -> Option<Rc<dyn RefreshDriver>> {
        Some(self.driver.clone())
    }

    fn adapter(&self) -> Option<Adapter> {
        self.inner.adapter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_slow_down_when_nobody_is_acting_on_them() {
        assert_eq!(frame_interval(true, Duration::from_millis(100), false), Duration::from_micros(16_667));
        assert_eq!(frame_interval(true, Duration::from_secs(5), false), Duration::from_micros(33_333));
        assert_eq!(frame_interval(true, Duration::from_secs(30), false), Duration::from_micros(66_667));
        assert_eq!(frame_interval(true, Duration::from_secs(30), true), Duration::from_micros(33_333));
        assert_eq!(frame_interval(false, Duration::from_millis(100), true), Duration::from_millis(200));
    }

    #[test]
    fn frames_start_no_faster_than_the_pace() {
        let pacer = Pacer::new();
        pacer.set_focused(false);
        let driver = Driver(pacer.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        let started = Instant::now();
        for _ in 0..3 {
            let sender = sender.clone();
            driver.observe_next_frame(Box::new(move || sender.send(Instant::now()).unwrap()));
            receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        // The first frame may start at once; the next two wait 200 ms each.
        assert!(started.elapsed() >= Duration::from_millis(390), "{:?}", started.elapsed());
    }
}

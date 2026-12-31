//! The window: owns the tabs, the engine and the interface, and connects them.
use std::error::Error;
use std::rc::Rc;
use std::time::{Duration, Instant};

use euclid::{Point2D, Rect, Size2D};
use nimbo::address::{Destination, Page};
use nimbo::download_response::{DownloadCompletion, DownloadInbox, PendingDownload, MAX_BYTES};
use nimbo::engine::{self, EngineOptions, Event, Host, ShieldRules};
use nimbo::gate::{self, Verdict};
use nimbo::profile::{self, Profile};
use nimbo::shield::Shield;
use nimbo::tabs::{TabId, Tabs};
use servo::{
    CompositionEvent, CompositionState, DevicePoint, EmbedderControl, EmbedderControlId, EventLoopWaker, ImeEvent, InputEvent, LoadStatus, MouseButtonAction,
    MouseButton, MouseButtonEvent, MouseLeftViewportEvent, MouseMoveEvent, OffscreenRenderingContext, RenderingContext, Servo, WebView,
    WheelDelta, WheelEvent, WheelMode, WindowRenderingContext,
};
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, Ime, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Fullscreen, Window};

use crate::input;
use crate::native_file_dialog::{self, FileChoice};
use crate::pacing::{PacedContext, Pacer};
use crate::ui::{self, Action};

/// Initial size of the page and interface, in logical pixels.
const WINDOW_SIZE: (f64, f64) = (1180.0, 760.0);
/// Delay before writing the session after a change, to group bursts of changes.
const SESSION_DELAY: Duration = Duration::from_secs(3);
const LINE: f64 = 76.0;
/// Longer than the engine takes to move focus, shorter than a second deliberate click.
const SELECT_RETRY: Duration = Duration::from_millis(150);

#[derive(Debug)]
pub enum Wake {
    Engine,
    Download,
    AccessibilityActivate,
    AccessibilityDeactivate,
    AccessibilityAction(egui::accesskit::ActionRequest),
}

impl From<egui_winit::accesskit_winit::Event> for Wake {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        match event.window_event {
            egui_winit::accesskit_winit::WindowEvent::InitialTreeRequested => Self::AccessibilityActivate,
            egui_winit::accesskit_winit::WindowEvent::AccessibilityDeactivated => Self::AccessibilityDeactivate,
            egui_winit::accesskit_winit::WindowEvent::ActionRequested(request) => Self::AccessibilityAction(request),
        }
    }
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        // Fails only while the application is closing.
        let _ = self.0.send_event(Wake::Engine);
    }
}

pub struct Browser {
    // Fields drop in order: views and engine go before the graphics context and the window.
    tabs: Tabs<WebView>,
    state: ui::State,
    // Cancel before dropping Servo's networking runtime.
    download_inbox: Option<DownloadInbox>,
    pending_download: Option<(TabId, PendingDownload)>,
    active_download: Option<(TabId, servo::WebViewId, DownloadCompletion)>,
    host: Rc<Host>,
    servo: Servo,
    painter: egui_glow::Painter,
    egui: egui_winit::State,
    page_context: Rc<OffscreenRenderingContext>,
    window_context: Rc<WindowRenderingContext>,
    window: Window,

    profile: Profile,
    primitives: Vec<egui::ClippedPrimitive>,
    textures: egui::TexturesDelta,
    /// Page area in physical pixels, from the top left of the window.
    content: Rect<i32, euclid::UnknownUnit>,
    shown: Option<TabId>,
    page_focused: bool,
    page_cursor: servo::Cursor,
    pointer: Point2D<f64, euclid::UnknownUnit>,
    pointer_in_page: bool,
    modifiers: ModifiersState,
    fullscreen: bool,
    interface_dirty: bool,
    repaint_at: Option<Instant>,
    session_due: Option<Instant>,
    /// Paces the page's animation frames; see `pacing.rs`.
    pacer: Pacer,
    frames: FrameStats,
    /// The latest `<select>` menu and when it was requested.
    select_opened: Option<(EmbedderControlId, Instant)>,
    /// Title of the window, to change it only when needed.
    title: String,
}

/// Background tabs that keep their page in memory, most recently used first. Older ones are
/// released (like after `suspend_after_minutes`) and load again when shown. Ten tabs cost
/// Nimbo 2.4 GB against Chrome's 1.7 GB on 29/12/2026 before this limit.
const LIVE_BACKGROUND_TABS: usize = 4;

/// Which OpenGL driver draws, for the diagnostic log: on a machine without a graphics card
/// ANGLE falls back to Microsoft's software rasterizer, which spends the processor.
#[allow(unsafe_code)]
fn note_renderer(gl: &egui_glow::glow::Context) {
    use egui_glow::glow::HasContext;
    if nimbo::diagnostics::enabled() {
        // SAFETY: the context was made current just above; these calls only read strings.
        let (vendor, renderer) = unsafe { (gl.get_parameter_string(egui_glow::glow::VENDOR), gl.get_parameter_string(egui_glow::glow::RENDERER)) };
        nimbo::diagnostics::note("video", &format!("{vendor} / {renderer}"));
    }
}

/// Frame counts for the diagnostic log (`NIMBO_DIAGNOSTICO=1`), every five seconds.
struct FrameStats {
    since: Instant,
    reported: u32,
    drawn: u32,
    drawing: Duration,
}

impl FrameStats {
    fn new() -> Self {
        Self { since: Instant::now(), reported: 0, drawn: 0, drawing: Duration::ZERO }
    }

    fn report(&mut self, now: Instant) {
        if now.duration_since(self.since) < Duration::from_secs(5) {
            return;
        }
        if nimbo::diagnostics::enabled() && (self.reported > 0 || self.drawn > 0) {
            let seconds = now.duration_since(self.since).as_secs_f64();
            nimbo::diagnostics::note("quadros", &format!(
                "{:.0}/s pedidos pela página, {:.0}/s desenhados, {:.0} ms desenhando por segundo",
                f64::from(self.reported) / seconds, f64::from(self.drawn) / seconds, self.drawing.as_secs_f64() * 1000.0 / seconds,
            ));
        }
        *self = Self::new();
    }
}

/// Whether the initial window fits a screen with space left for its frame and the taskbar.
/// Otherwise its buttons could end up outside the screen.
fn has_room(screen: winit::dpi::LogicalSize<f64>) -> bool {
    screen.width >= WINDOW_SIZE.0 + 80.0 && screen.height >= WINDOW_SIZE.1 + 120.0
}

impl Browser {
    pub fn new(event_loop: &ActiveEventLoop, proxy: &EventLoopProxy<Wake>, profile: Profile, open: Vec<Destination>) -> Result<Self, Box<dyn Error>> {
        let title = if profile.is_private() { "Nimbo (privado)" } else { "Nimbo" };
        // Hidden until the first frame; screen readers also need the adapter before it shows.
        let window = event_loop.create_window(
            crate::system::with_icon(Window::default_attributes())
                .with_title(title)
                .with_theme(window_theme(profile.settings.theme))
                .with_visible(false)
                .with_inner_size(winit::dpi::LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1))
                .with_min_inner_size(winit::dpi::LogicalSize::new(420.0, 320.0)),
        )?;
        let window_context = WindowRenderingContext::new(event_loop.display_handle()?, window.window_handle()?, window.inner_size())
            .map_err(|e| format!("não foi possível iniciar o vídeo (OpenGL): {e:?}"))?;
        let window_context = Rc::new(window_context);
        window_context.make_current().map_err(|e| format!("{e:?}"))?;
        let page_context = Rc::new(window_context.offscreen_context(at_least_one(window.inner_size())));

        let context = egui::Context::default();
        ui::apply_theme(&context, profile.settings.theme, profile.settings.accent);
        let mut egui = egui_winit::State::new(context, egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), window.theme(), None);
        egui.init_accesskit(event_loop, &window, proxy.clone());
        let painter = egui_glow::Painter::new(window_context.glow_gl_api(), "", None, false)?;
        note_renderer(&window_context.glow_gl_api());
        egui.set_max_texture_side(painter.max_texture_side());

        let rules = ShieldRules { enabled: profile.settings.block_ads, exceptions: profile.settings.shield_exceptions.clone() };
        let pacer = Pacer::new();
        let paced_context: Rc<dyn RenderingContext> = Rc::new(PacedContext::new(page_context.clone(), &pacer));
        let host = Host::new(paced_context, Shield::new(profile.filter_lists()), rules, gate::public_web());
        host.set_scale(window.scale_factor() as f32);
        host.set_theme(engine::page_theme(profile.settings.theme, window.theme() == Some(winit::window::Theme::Dark)));
        // Only the Windows loopback lab subscribes. There is no page-side
        // IPC and no public-web download path in this experimental build.
        let download_inbox = if cfg!(windows) && (!gate::public_web() || gate::isolated()) {
            let proxy = proxy.clone();
            DownloadInbox::subscribe_with_waker(move || {
                let _ = proxy.send_event(Wake::Download);
            }).ok()
        } else { None };
        // Inside the sandbox the job allows one process, so pages run in this one.
        let options = EngineOptions { data: profile.dir().map(|d| d.join("engine")), multiprocess: !gate::isolated() };
        let servo = engine::start(options, Box::new(Waker(proxy.clone())), &host);

        let mut tabs = Tabs::default();
        if profile.settings.restore_session && !profile.is_private() {
            tabs.restore(&profile.session);
        }
        for destination in open {
            tabs.open(destination, true);
        }
        if tabs.is_empty() {
            tabs.open(Destination::Page(Page::NewTab), true);
        }
        let notice = (!profile.warnings.is_empty()).then(|| profile.warnings.join(" "));
        let mut browser = Self {
            tabs,
            state: ui::State { notice, ..Default::default() },
            download_inbox,
            pending_download: None,
            active_download: None,
            host,
            servo,
            painter,
            egui,
            page_context,
            window_context,
            window,
            profile,
            primitives: Vec::new(),
            textures: egui::TexturesDelta::default(),
            content: Rect::zero(),
            shown: None,
            page_focused: false,
            page_cursor: servo::Cursor::Default,
            pointer: Point2D::zero(),
            pointer_in_page: false,
            modifiers: ModifiersState::empty(),
            fullscreen: false,
            interface_dirty: true,
            repaint_at: None,
            session_due: None,
            pacer,
            frames: FrameStats::new(),
            select_opened: None,
            title: title.to_owned(),
        };
        // Lay out once so that the first page starts at its final size.
        browser.run_interface();
        browser.sync();
        browser.window.set_visible(true);
        if browser.window.current_monitor().is_some_and(|m| !has_room(m.size().to_logical(m.scale_factor()))) {
            browser.window.set_maximized(true);
        }
        browser.window.request_redraw();
        Ok(browser)
    }

    fn refresh(&mut self) {
        self.interface_dirty = true;
        self.window.request_redraw();
    }

    fn view(&self) -> Option<WebView> {
        self.tabs.active()?.view.clone()
    }

    pub fn on_wake(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Engine => self.pump(event_loop),
            Wake::Download => self.poll_downloads(),
            Wake::AccessibilityActivate => {
                // AccessKit asks asynchronously for an initial tree. egui
                // starts with accessibility disabled, so merely repainting
                // leaves the platform adapter's placeholder tree unchanged.
                self.egui.egui_ctx().enable_accesskit();
                self.refresh();
            },
            Wake::AccessibilityDeactivate => {
                // Follow the native eframe integration: stop building tree
                // updates when no assistive technology is using this adapter.
                self.egui.egui_ctx().disable_accesskit();
            },
            Wake::AccessibilityAction(request) => {
                self.egui.on_accesskit_action_request(request);
                self.refresh();
            },
        }
    }

    /// Let the engine work and apply what it reports.
    fn pump(&mut self, event_loop: &ActiveEventLoop) {
        self.servo.spin_event_loop();
        for event in self.host.take_events() {
            self.apply(event);
        }
        self.sync();
        self.poll_downloads();
        if self.tabs.is_empty() {
            self.exit(event_loop);
        }
    }

    fn apply(&mut self, event: Event) {
        let active = self.view().map(|v| v.id());
        let is_active = |view: &WebView| Some(view.id()) == active;
        // Frames and cursor moves are frequent and do not change the interface.
        match &event {
            Event::Frame(view) => {
                self.frames.reported += 1;
                if is_active(view) {
                    self.window.request_redraw();
                }
                return;
            },
            Event::Cursor(view, cursor) => {
                if is_active(view) {
                    self.page_cursor = *cursor;
                    self.show_cursor();
                }
                return;
            },
            _ => {},
        }
        macro_rules! tab {
            ($view:expr) => {{
                let id = $view.id();
                self.tabs.find_mut(|v| v.id() == id)
            }};
        }
        match event {
            Event::Url(view, url) => {
                if let Some(tab) = tab!(view) {
                    tab.report_url(url);
                }
                if is_active(&view) && !self.state.address_edited {
                    self.state.show_address(self.tabs.active().map(|t| &t.destination));
                }
                self.session_changed();
            },
            Event::Title(view, title) => {
                if let Some(tab) = tab!(view) {
                    tab.title = title;
                }
                self.session_changed();
            },
            Event::Navigating(view) => {
                if let Some(tab) = tab!(view) {
                    tab.loading = true;
                    tab.navigating = true;
                }
            },
            Event::Load(view, status) => {
                let mut visit = None;
                if let Some(tab) = tab!(view) {
                    tab.loading = !matches!(status, LoadStatus::Complete | LoadStatus::Stopped);
                    tab.navigating &= status == LoadStatus::Started;
                    match status {
                        LoadStatus::Started => {
                            tab.blocked = 0;
                            tab.playing = false;
                        },
                        LoadStatus::Complete => visit = Some((tab.title.clone(), tab.destination.clone())),
                        _ => {},
                    }
                }
                if let Some((title, Destination::Web(url))) = visit
                    && matches!(url.scheme(), "http" | "https" | "file")
                {
                    let saved = self.profile.record_visit(&title, url.as_str());
                    self.report(saved, "guardar o histórico");
                }
            },
            Event::Status(view, status) => {
                if is_active(&view) {
                    self.state.status = status;
                }
            },
            Event::Playing(view, playing) => {
                if let Some(tab) = tab!(view) {
                    tab.playing = playing;
                }
            },
            Event::Fullscreen(view, on) => {
                if is_active(&view) {
                    self.set_fullscreen(on);
                }
            },
            Event::Opened(view) => {
                let blank = url::Url::parse("about:blank").expect("constant address");
                let id = self.tabs.open(Destination::Web(blank), true);
                if let Some(tab) = self.tabs.get_mut(id) {
                    tab.view = Some(view);
                    tab.loading = true;
                }
            },
            Event::Closed(view) => {
                if let Some(id) = tab!(view).map(|t| t.id) {
                    self.close(id);
                }
            },
            Event::Crashed(view) => {
                if let Some(tab) = tab!(view) {
                    tab.view = None;
                    tab.loading = false;
                    tab.navigating = false;
                    tab.playing = false;
                    tab.crashed = true;
                }
                self.forget_controls(&view);
            },
            Event::Control(view, control) => {
                if matches!(control, EmbedderControl::InputMethod(_)) {
                    self.window.set_ime_allowed(true);
                }
                if matches!(control, EmbedderControl::SelectElement(_)) {
                    self.select_opened = Some((control.id(), Instant::now()));
                }
                self.state.controls.push((view.id(), control));
            },
            Event::HideControl(id) => {
                self.state.controls.retain(|(_, c)| c.id() != id);
                // Servo 0.9 withdraws a menu when its element gains focus, so the first click on
                // a `<select>` would do nothing. Press again now that it has focus.
                if self.select_opened.take_if(|(select, _)| *select == id).is_some_and(|(_, at)| at.elapsed() < SELECT_RETRY)
                    && self.pointer_in_page
                    && let Some(view) = self.view()
                {
                    for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
                        view.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, self.page_point().into())));
                    }
                }
            },
            Event::Permission(view, request) => self.state.permissions.push((view.id(), request)),
            Event::Icon(view) => {
                if let Some(id) = tab!(view).map(|t| t.id) {
                    match view.favicon().and_then(|image| ui::tab_icon(&image)) {
                        Some(image) => {
                            let icon = self.egui.egui_ctx().load_texture("site", image, egui::TextureOptions::LINEAR);
                            self.state.icons.insert(id, icon);
                        },
                        None => {
                            self.state.icons.remove(&id);
                        },
                    }
                }
            },
            Event::Found(view, current, total) => {
                if is_active(&view)
                    && let Some(find) = &mut self.state.find
                {
                    find.found = Some((current, total));
                }
            },
            Event::AdBlocked(view) => {
                if let Some(tab) = tab!(view) {
                    tab.blocked += 1;
                }
            },
            Event::PopupBlocked => self.state.notice = Some("Uma janela pop-up foi bloqueada.".into()),
            Event::Locked(url) => {
                let host = url.host_str().unwrap_or("site externo");
                self.state.notice = Some(format!("{host} não foi aberto: sites externos ainda estão bloqueados nesta versão."));
            },
            Event::Frame(_) | Event::Cursor(..) => unreachable!("handled above"),
        }
        self.refresh();
    }

    fn forget_controls(&mut self, view: &WebView) {
        self.state.controls.retain(|(id, _)| *id != view.id());
        self.state.permissions.retain(|(id, _)| *id != view.id());
    }

    fn report(&mut self, result: std::io::Result<()>, what: &str) {
        if let Err(error) = result {
            self.state.notice = Some(format!("Não foi possível {what}: {error}"));
            self.refresh();
        }
    }

    fn session_changed(&mut self) {
        if !self.profile.is_private() {
            self.session_due.get_or_insert_with(|| Instant::now() + SESSION_DELAY);
        }
    }

    fn save_session(&mut self) {
        self.session_due = None;
        let saved = self.profile.save_session(self.tabs.save());
        self.report(saved, "salvar a sessão");
    }

    /// Make the engine reflect the selected tab, loading it when needed.
    fn sync(&mut self) {
        let Some(tab) = self.tabs.active_mut() else { return };
        let id = tab.id;
        let mut created = false;
        if tab.view.is_none()
            && !tab.crashed
            && let Destination::Web(url) = &tab.destination
            && self.host.verdict(url) == Verdict::Allow
        {
            let view = self.host.open(&self.servo, url.clone());
            let zoom = tab.page_zoom();
            if zoom != 1.0 {
                view.set_page_zoom(zoom);
            }
            tab.view = Some(view);
            tab.edited = false; // This is a fresh view, not a history notification.
            tab.loading = true;
            created = true;
        }
        if self.shown == Some(id) && !created {
            return;
        }
        for tab in self.tabs.iter().filter(|t| t.id != id) {
            if let Some(view) = &tab.view {
                view.hide();
            }
        }
        if self.shown != Some(id) {
            self.shown = Some(id);
            self.state.status = None;
            self.state.find = None;
            self.state.show_address(self.tabs.active().map(|t| &t.destination));
            self.session_changed();
        }
        self.page_cursor = servo::Cursor::Default;
        let view = self.view();
        if let Some(view) = &view {
            view.show();
            view.resize(self.page_size());
        }
        let blank = self.tabs.active().is_some_and(|t| t.destination == Destination::Page(Page::NewTab));
        self.state.focus_address = blank;
        self.focus_page(view.is_some());
        self.refresh();
    }

    /// Whether a menu or dialog drawn for the active page is waiting for an answer.
    fn page_menu_open(&self) -> bool {
        let Some(id) = self.view().map(|v| v.id()) else { return false };
        self.state.controls.iter().any(|(view, control)| {
            *view == id && !matches!(control, EmbedderControl::InputMethod(_) | EmbedderControl::Tooltip(_))
        })
    }

    fn focus_page(&mut self, focused: bool) {
        self.page_focused = focused;
        if focused {
            self.egui.egui_ctx().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        if let Some(view) = self.view() {
            view.set_focused(focused);
        }
    }

    fn close(&mut self, id: TabId) {
        if let Some(view) = self.tabs.get_mut(id).and_then(|t| t.view.take()) {
            self.forget_controls(&view);
        }
        self.tabs.close(id);
        self.poll_downloads();
        self.state.icons.remove(&id);
        self.session_changed();
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        self.refresh();
    }

    fn perform(&mut self, action: Action) {
        match action {
            Action::Go(destination) => {
                self.cancel_active_tab_download();
                let loadable = matches!(&destination, Destination::Web(url) if self.host.verdict(url) == Verdict::Allow);
                let Some(tab) = self.tabs.active_mut() else { return };
                tab.crashed = false;
                // Servo ignores a load while another is pending, so that case needs a new view.
                if let (Destination::Web(url), Some(view), true) = (&destination, &tab.view, loadable && !tab.navigating) {
                    view.load(url.clone());
                    tab.navigating = true;
                    tab.loading = true;
                } else {
                    if let Some(view) = tab.view.take() {
                        self.state.controls.retain(|(id, _)| *id != view.id());
                        self.state.permissions.retain(|(id, _)| *id != view.id());
                    }
                    // Only clear the guard when this action actually discards
                    // the old view. A same-view load can be a fragment change.
                    tab.edited = false;
                    tab.title.clear();
                    tab.loading = false;
                    tab.navigating = false;
                    tab.blocked = 0;
                }
                tab.destination = destination;
                self.state.show_address(self.tabs.active().map(|t| &t.destination));
                self.shown = None;
                self.session_changed();
            },
            Action::OpenTab(destination) => {
                // Reuse a tab already showing the same internal page.
                let existing = match destination {
                    Destination::Page(page) if page != Page::NewTab => self.tabs.iter().find(|t| t.destination == destination).map(|t| t.id),
                    _ => None,
                };
                match existing {
                    Some(id) => self.tabs.activate(id),
                    None => {
                        self.tabs.open(destination, true);
                    },
                }
            },
            Action::Activate(id) => self.tabs.activate(id),
            Action::Close(id) => self.close(id),
            Action::Pin(id) => {
                self.tabs.toggle_pin(id);
                self.session_changed();
            },
            Action::Reopen => {
                self.tabs.reopen();
            },
            Action::Back => {
                if let Some(view) = self.view().filter(|v| v.can_go_back()) {
                    self.cancel_active_tab_download();
                    view.go_back(1);
                }
            },
            Action::Forward => {
                if let Some(view) = self.view().filter(|v| v.can_go_forward()) {
                    self.cancel_active_tab_download();
                    view.go_forward(1);
                }
            },
            Action::Reload => {
                self.cancel_active_tab_download();
                if let Some(view) = self.view() {
                    view.reload();
                } else if let Some(tab) = self.tabs.active_mut() {
                    // `sync` creates a new view for a crashed or refused page.
                    tab.crashed = false;
                }
            },
            Action::ToggleBookmark => {
                if let Some(tab) = self.tabs.active()
                    && matches!(tab.destination, Destination::Web(_))
                {
                    let (title, address) = (tab.label().to_owned(), tab.destination.address().to_owned());
                    let saved = self.profile.toggle_bookmark(&title, &address);
                    self.report(saved, "salvar os favoritos");
                }
            },
            Action::RemoveBookmark(address) => {
                if self.profile.is_bookmarked(&address) {
                    let saved = self.profile.toggle_bookmark("", &address);
                    self.report(saved, "salvar os favoritos");
                }
            },
            Action::ToggleShield(host) => {
                let exceptions = &mut self.profile.settings.shield_exceptions;
                if !exceptions.remove(&host) {
                    exceptions.insert(host);
                }
                self.settings_changed();
                if let Some(view) = self.view() {
                    view.reload();
                }
            },
            Action::SuspendBackground => {
                let protected = self.protected_tabs();
                let count = self.suspend_idle(Instant::now(), Duration::ZERO, &protected);
                self.state.notice = Some(if count == 0 {
                    "Nenhuma aba em segundo plano pode ser suspensa agora.".into()
                } else {
                    format!("{count} aba(s) em segundo plano suspensa(s). Reabrem ao selecionar; não há garantia de preservar o estado da página.")
                });
            },
            Action::SettingsChanged => self.settings_changed(),
            Action::ClearHistory => {
                let cleared = self.profile.clear_history();
                self.report(cleared, "limpar o histórico");
            },
            Action::ClearSiteData(selection) => {
                // Only a confirmed browser settings action may clear data.
                if !selection.any() || !self.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings))) {
                    return;
                }
                let report = engine::clear_selected_site_data(&self.servo, selection);
                self.state.notice = Some(report.notice());
            },
            Action::ImportBookmarks => {
                if !self.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings))) {
                    return;
                }
                if self.profile.is_private() {
                    self.state.notice = Some("Importação indisponível na janela privada.".into());
                } else {
                    match self.profile.import_bookmarks(&profile::other_browsers()) {
                        Ok(0) => self.state.notice = Some("Nenhum favorito novo encontrado no Chrome ou no Edge.".into()),
                        Ok(added) => self.state.notice = Some(format!("{added} favoritos importados.")),
                        Err(error) => self.report(Err(error), "salvar os favoritos"),
                    }
                }
            },
            Action::ConfirmDownload => self.confirm_download(),
            Action::CancelDownload => self.cancel_download(),
            Action::ImportHistory => self.choose_profile_file(FileChoice::ImportHistory),
            Action::ImportBookmarksHtml => self.choose_profile_file(FileChoice::ImportBookmarks),
            Action::ExportBookmarksHtml => self.choose_profile_file(FileChoice::ExportBookmarks),
            Action::ExportHistory => self.choose_profile_file(FileChoice::ExportHistory),
            #[cfg(windows)]
            Action::ListCredentials => self.manage_credentials(crate::vault_dialog::Operation::List),
            #[cfg(windows)]
            Action::SaveCredential(site, user) => self.manage_credentials(crate::vault_dialog::Operation::Save(site, user)),
            #[cfg(windows)]
            Action::RemoveCredential(key) => self.manage_credentials(crate::vault_dialog::Operation::Remove(key)),
            Action::Find(step) => {
                if let (Some(find), Some(view)) = (&self.state.find, self.view()) {
                    self.host.find(&view, &find.text, step);
                }
            },
            Action::CloseFind => {
                self.state.find = None;
                self.focus_page(self.view().is_some());
            },
            Action::Answered => self.host.user_acted(),
        }
    }

    fn download_source_exists(&self, tab: TabId, webview: servo::WebViewId) -> bool {
        self.tabs.iter().any(|entry| entry.id == tab
            && entry.view.as_ref().is_some_and(|view| view.id() == webview))
    }

    /// Woken by the network offer and completion; no idle polling or
    /// background download history. Never open a save dialog automatically.
    fn poll_downloads(&mut self) {
        if self.pending_download.as_ref().is_some_and(|(tab, offer)| {
            offer.expired() || !self.download_source_exists(*tab, offer.source_webview())
        }) {
            self.pending_download.take();
            self.state.download = None;
            self.state.notice = Some("A oferta de download expirou ou a aba foi fechada.".into());
            self.refresh();
        }
        if let Some((tab, webview, completion)) = &self.active_download {
            if !self.download_source_exists(*tab, *webview) {
                completion.cancel();
            }
            if let Some(result) = completion.poll() {
                self.active_download.take();
                self.state.download = None;
                self.state.notice = Some(match result {
                    Ok(saved) if saved.cleanup_warning.is_some() =>
                        format!("Arquivo salvo ({} bytes); o arquivo temporário pode precisar de limpeza.", saved.bytes),
                    Ok(saved) => format!("Arquivo salvo ({} bytes).", saved.bytes),
                    Err(_) => "Download cancelado ou incompleto; nenhum arquivo final novo foi publicado.".into(),
                });
                self.refresh();
            }
        }
        if self.pending_download.is_some() || self.active_download.is_some() {
            return;
        }
        let Some(offer) = self.download_inbox.as_ref().and_then(DownloadInbox::poll) else { return };
        let tab = self.tabs.iter().find(|tab| tab.view.as_ref().is_some_and(|view| {
            view.id() == offer.source_webview()
        })).map(|tab| tab.id);
        let Some(tab) = tab else { return };
        if offer.expired() || (gate::public_web() && !gate::isolated()) || !url::Url::parse(offer.source_url()).is_ok_and(|url| {
            self.host.verdict(&url) == Verdict::Allow
        }) {
            offer.reject();
            return;
        }
        self.state.download = Some(ui::DownloadNotice {
            tab, source: offer.source_url().to_owned(), suggested: offer.suggestion().to_owned(),
            expected: offer.expected(), saving: false, cancelling: false,
        });
        self.pending_download = Some((tab, offer));
        if self.fullscreen {
            self.set_fullscreen(false);
        }
        self.refresh();
    }

    // Revalidate trusted browser chrome state both before and after the
    // modal native file dialog. Switching tabs during a modal loop cannot
    // authorize a response from the old tab.
    #[cfg(windows)]
    fn download_consent_valid(&self, tab: TabId, offer: &PendingDownload) -> bool {
        (!gate::public_web() || gate::isolated()) && !offer.expired()
            && self.download_source_exists(tab, offer.source_webview())
            && self.tabs.active().map(|entry| entry.id) == Some(tab)
            && url::Url::parse(offer.source_url()).is_ok_and(|url| self.host.verdict(&url) == Verdict::Allow)
    }

    fn confirm_download(&mut self) {
        #[cfg(windows)]
        {
            let Some((tab, offer)) = self.pending_download.take() else { return };
            let webview = offer.source_webview();
            // The requesting tab must be active while selecting the exact
            // destination; background pages can only display a pending offer.
            if !self.download_consent_valid(tab, &offer) {
                self.state.download = None;
                return;
            }
            let owner = self.window.window_handle().ok().and_then(|handle| {
                match handle.as_raw() {
                    winit::raw_window_handle::RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
                    _ => None,
                }
            });
            let Some(owner) = owner else {
                self.state.download = None;
                return;
            };
            if crate::broker::connected() {
                self.confirm_download_through_broker(tab, webview, owner, offer);
                return;
            }
            match crate::native_file_dialog::choose_download(owner, offer.suggestion()) {
                Ok(Some(path)) if self.download_consent_valid(tab, &offer) => {
                    // Selecting Save in the native dialog is explicit consent
                    // for this one path and original HTTP response.
                    match offer.approve(&path, MAX_BYTES) {
                        Ok(completion) => {
                            if let Some(notice) = &mut self.state.download {
                                notice.saving = true;
                            }
                            self.active_download = Some((tab, webview, completion));
                            self.poll_downloads();
                            return;
                        }
                        Err(_) => self.state.notice = Some("Destino inválido, já existente ou oferta expirada. Nenhum arquivo foi substituído.".into()),
                    }
                }
                Ok(None) => offer.reject(),
                Ok(Some(_)) => {
                    offer.reject();
                    self.state.notice = Some("A oferta expirou ou a aba de origem mudou. Inicie novamente se desejar.".into());
                },
                Err(_) => self.state.notice = Some("Não foi possível selecionar o destino do download.".into()),
            }
            self.state.download = None;
        }
    }

    /// Sandboxed: the broker asks where to save and writes the file; the bytes cross the
    /// channel. The tab checks run again after the dialog, as for the native one.
    #[cfg(windows)]
    fn confirm_download_through_broker(&mut self, tab: TabId, webview: servo::WebViewId, owner: isize, offer: PendingDownload) {
        use crate::broker::{self, Request, Response};
        let chosen = broker::call(&Request::DownloadChoose { suggestion: offer.suggestion().to_owned(), owner }, &[]);
        match chosen {
            Ok((Response::Saved, _)) if self.download_consent_valid(tab, &offer) => {
                let start: nimbo::download_response::StartDestination = Box::new(|expected| {
                    Ok(Box::new(broker::RemoteDownload::begin(expected)?) as Box<dyn nimbo::download_response::Destination>)
                });
                match offer.approve_through(MAX_BYTES, start) {
                    Ok(completion) => {
                        if let Some(notice) = &mut self.state.download {
                            notice.saving = true;
                        }
                        self.active_download = Some((tab, webview, completion));
                        self.poll_downloads();
                        return;
                    },
                    Err(_) => {
                        let _ = broker::call(&Request::DownloadCancel, &[]);
                        self.state.notice = Some("A oferta expirou. Nenhum arquivo foi criado.".into());
                    },
                }
            },
            Ok((Response::Saved, _)) => {
                let _ = broker::call(&Request::DownloadCancel, &[]);
                offer.reject();
                self.state.notice = Some("A oferta expirou ou a aba de origem mudou. Inicie novamente se desejar.".into());
            },
            Ok((Response::Cancelled, _)) => offer.reject(),
            Ok((Response::Failed(message), _)) => {
                offer.reject();
                self.state.notice = Some(message);
            },
            _ => {
                offer.reject();
                self.state.notice = Some("Não foi possível selecionar o destino do download.".into());
            },
        }
        self.state.download = None;
    }

    fn cancel_active_tab_download(&mut self) {
        let Some(tab) = self.tabs.active().map(|entry| entry.id) else { return };
        if self.pending_download.as_ref().is_some_and(|(id, _)| *id == tab)
            || self.active_download.as_ref().is_some_and(|(id, _, _)| *id == tab)
        {
            // A new navigation in the same WebView can retain its id.
            // Reject immediately instead of waiting for the network's
            // cancellation notification. Other tabs' downloads are untouched.
            self.cancel_download();
        }
    }

    fn cancel_download(&mut self) {
        if let Some((_, offer)) = self.pending_download.take() {
            offer.reject();
            self.state.download = None;
        } else if let Some((_, _, completion)) = &self.active_download {
            completion.cancel();
            if let Some(notice) = &mut self.state.download {
                notice.cancelling = true;
            }
        }
        self.refresh();
    }

    fn choose_profile_file(&mut self, choice: FileChoice) {
        if !self.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings))) {
            return;
        }
        // The action originates only in trusted browser settings. Even a
        // synthetic action must not read or export a private profile.
        if self.profile.is_private() {
            self.state.notice = Some("Importação e exportação indisponíveis na janela privada.".into());
            return;
        }
        let Some(owner) = self.native_owner() else {
            self.state.notice = Some("Seletor de arquivos disponível apenas em uma janela Windows.".into());
            return;
        };
        #[cfg(windows)]
        if crate::broker::connected() {
            self.exchange_through_broker(owner, choice);
            return;
        }
        let selected = match native_file_dialog::choose(owner, choice) {
            Ok(Some(path)) => path,
            Ok(None) => return, // Cancellation does not read or write anything.
            Err(error) => {
                self.report(Err(error), "selecionar o arquivo");
                return;
            }
        };
        let result = match choice {
            FileChoice::ImportHistory => self.profile.import_chrome_history(&selected).map(|report|
                format!("Histórico: {} visitas importadas; {} ignoradas; {} duplicadas ou antigas.",
                    report.imported, report.skipped, report.duplicate_or_older)),
            FileChoice::ImportBookmarks => self.profile.import_bookmarks_html(&selected)
                .map(|count| format!("{count} favoritos importados.")),
            FileChoice::ExportBookmarks => self.profile.export_bookmarks_html(&selected)
                .map(|count| format!("{count} favoritos exportados.")),
            FileChoice::ExportHistory => self.profile.export_chrome_history(&selected)
                .map(|count| format!("{count} visitas exportadas.")),
        };
        match result {
            Ok(notice) => self.state.notice = Some(notice),
            Err(error) => self.report(Err(error), "importar ou exportar os dados locais"),
        }
    }

    /// The Win32 handle of the browser window, which owns native dialogs.
    fn native_owner(&self) -> Option<isize> {
        self.window.window_handle().ok().and_then(|handle| match handle.as_raw() {
            winit::raw_window_handle::RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        })
    }

    /// Sandboxed import and export: the broker shows the dialog and moves the bytes, and
    /// Nimbo's own code reads or writes them through a file in this profile.
    #[cfg(windows)]
    fn exchange_through_broker(&mut self, owner: isize, choice: FileChoice) {
        use crate::broker::{self, Exchange, Request, Response};
        let Some(dir) = self.profile.dir().map(std::path::Path::to_path_buf) else { return };
        let exchange = Exchange::from_choice(choice);
        let extension = if matches!(choice, FileChoice::ImportBookmarks | FileChoice::ExportBookmarks) { "html" } else { "json" };
        let result: std::io::Result<Option<String>> = (|| match choice {
            FileChoice::ImportHistory | FileChoice::ImportBookmarks => {
                let bytes = match broker::call(&Request::Import { exchange, owner }, &[])? {
                    (Response::Data, bytes) => bytes,
                    (Response::Cancelled, _) => return Ok(None),
                    (Response::Failed(message), _) => return Err(std::io::Error::other(message)),
                    _ => return Err(std::io::Error::other("resposta inesperada")),
                };
                let copy = broker::save_exchange(&dir, extension, &bytes)?;
                let imported = if choice == FileChoice::ImportHistory {
                    self.profile.import_chrome_history(&copy).map(|report| format!(
                        "Histórico: {} visitas importadas; {} ignoradas; {} duplicadas ou antigas.",
                        report.imported, report.skipped, report.duplicate_or_older))
                } else {
                    self.profile.import_bookmarks_html(&copy).map(|count| format!("{count} favoritos importados."))
                };
                let _ = std::fs::remove_file(&copy);
                imported.map(Some)
            },
            FileChoice::ExportBookmarks | FileChoice::ExportHistory => {
                let (copy, file) = broker::new_exchange_file(&dir, extension)?;
                drop(file);
                // Nimbo's export writes only new files.
                std::fs::remove_file(&copy)?;
                let exported = if choice == FileChoice::ExportBookmarks {
                    self.profile.export_bookmarks_html(&copy).map(|count| format!("{count} favoritos exportados."))
                } else {
                    self.profile.export_chrome_history(&copy).map(|count| format!("{count} visitas exportadas."))
                };
                let bytes = exported.as_ref().ok().map(|_| std::fs::read(&copy)).transpose();
                let _ = std::fs::remove_file(&copy);
                let (notice, bytes) = (exported?, bytes?.unwrap_or_default());
                match broker::call(&Request::Export { exchange, owner }, &bytes)? {
                    (Response::Saved, _) => Ok(Some(notice)),
                    (Response::Cancelled, _) => Ok(None),
                    (Response::Failed(message), _) => Err(std::io::Error::other(message)),
                    _ => Err(std::io::Error::other("resposta inesperada")),
                }
            },
        })();
        match result {
            Ok(Some(notice)) => self.state.notice = Some(notice),
            Ok(None) => {},
            Err(error) => self.report(Err(error), "importar ou exportar os dados locais"),
        }
    }

    #[cfg(windows)]
    fn manage_credentials(&mut self, operation: crate::vault_dialog::Operation) {
        // Only chrome settings can reach the local manager. In particular a
        // private profile cannot open the persistent vault even if an action
        // is synthesized here, and a web page can't supply a credential key.
        if self.profile.is_private()
            || !self.tabs.active().is_some_and(|tab| matches!(&tab.destination, Destination::Page(Page::Settings)))
        {
            self.state.credentials = None;
            return;
        }
        let owner = self.native_owner().unwrap_or(0);
        let result = if crate::broker::connected() {
            // Sandboxed: only the broker can open the vault and show its prompts.
            let operation = match operation {
                crate::vault_dialog::Operation::List => crate::broker::VaultOperation::List,
                crate::vault_dialog::Operation::Save(site, user) => crate::broker::VaultOperation::Save { site, user },
                crate::vault_dialog::Operation::Remove(key) => crate::broker::VaultOperation::Remove { origin: key.origin().to_owned(), user: key.username().to_owned() },
            };
            match crate::broker::call(&crate::broker::Request::Vault { operation, owner }, &[]) {
                Ok((crate::broker::Response::Credentials { keys, notice }, _)) => Ok((
                    keys.into_iter().map(|(origin, user)| nimbo_vault::management::CredentialKey::listed(origin, user)).collect(),
                    notice,
                )),
                _ => Err(()),
            }
        } else {
            crate::vault_dialog::manage(owner, self.profile.dir(), operation)
                .map(|result| (result.keys, result.notice.map(str::to_owned)))
                .map_err(|_| ())
        };
        match result {
            Ok((keys, notice)) => {
                self.state.credentials = Some(keys);
                if let Some(notice) = notice { self.state.notice = Some(notice); }
            }
            Err(_) => {
                self.state.credentials = None;
                // Do not include origin, username, paths or password in log/error text.
                self.state.notice = Some("O cofre não pôde ser aberto ou alterado. Confira a origem HTTPS, o usuário e as permissões; os dados existentes não são redefinidos.".into());
            }
        }
    }

    fn settings_changed(&mut self) {
        let settings = &self.profile.settings;
        ui::apply_theme(self.egui.egui_ctx(), settings.theme, settings.accent);
        self.window.set_theme(window_theme(settings.theme));
        self.apply_page_theme(self.window.theme());
        *self.host.rules.borrow_mut() = ShieldRules { enabled: settings.block_ads, exceptions: settings.shield_exceptions.clone() };
        let saved = self.profile.save_settings();
        self.report(saved, "salvar as configurações");
    }

    /// Tell every page, and pages opened later, which color scheme to prefer.
    fn apply_page_theme(&self, window: Option<winit::window::Theme>) {
        let theme = engine::page_theme(self.profile.settings.theme, window == Some(winit::window::Theme::Dark));
        self.host.set_theme(theme);
        for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
            view.notify_theme_change(theme);
        }
    }

    fn page_size(&self) -> PhysicalSize<u32> {
        at_least_one(PhysicalSize::new(self.content.width().max(0) as u32, self.content.height().max(0) as u32))
    }

    fn run_interface(&mut self) {
        self.interface_dirty = false;
        let context = self.egui.egui_ctx().clone();
        let raw = self.egui.take_egui_input(&self.window);
        let mut actions = Vec::new();
        let mut page_area = egui::Rect::NOTHING;
        let verdict = match self.tabs.active().map(|t| &t.destination) {
            Some(Destination::Web(url)) => Some(self.host.verdict(url)),
            _ => None,
        };
        let label = self.tabs.active().map_or("", |t| t.label());
        let program = if self.profile.is_private() { "Nimbo (privado)" } else { "Nimbo" };
        let title = format!("{} – {program}", label.chars().take(120).collect::<String>());
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
        let output = context.run_ui(raw, |ui| {
            let model = ui::Model { tabs: &self.tabs, profile: &mut self.profile, fullscreen: self.fullscreen, verdict };
            page_area = ui::draw(ui, &mut self.state, model, &mut actions);
        });
        self.egui.handle_platform_output(&self.window, output.platform_output);
        self.show_cursor();
        self.primitives = context.tessellate(output.shapes, output.pixels_per_point);
        self.textures.append(output.textures_delta);
        let delay = output.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        self.repaint_at = Instant::now().checked_add(delay).filter(|_| delay < Duration::from_secs(3600));

        let scale = output.pixels_per_point;
        let min = (page_area.min * scale).round();
        let max = (page_area.max * scale).round();
        self.content = Rect::new(Point2D::new(min.x as i32, min.y as i32), Size2D::new((max.x - min.x) as i32, (max.y - min.y) as i32));

        if !actions.is_empty() {
            for action in actions {
                self.perform(action);
            }
            self.sync();
            self.poll_downloads();
            self.refresh();
        }
    }

    fn redraw(&mut self) {
        let started = Instant::now();
        self.draw();
        self.frames.drawn += 1;
        self.frames.drawing += started.elapsed();
    }

    fn draw(&mut self) {
        if self.interface_dirty {
            self.run_interface();
        }
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let view = self.view();
        if let Some(view) = &view {
            if self.page_context.size() != self.page_size() {
                view.resize(self.page_size());
            }
            view.paint();
        }
        if self.window_context.make_current().is_err() {
            return;
        }
        self.window_context.prepare_for_rendering();
        let gl = self.window_context.glow_gl_api();
        egui_glow::painter::clear(&gl, size.into(), [1.0; 4]);
        if view.is_some()
            && let Some(blit) = self.page_context.render_to_parent_callback()
        {
            // OpenGL counts rows from the bottom of the window.
            let bottom = size.height as i32 - self.content.max_y();
            blit(&gl, Rect::new(Point2D::new(self.content.min_x(), bottom), self.content.size));
        }
        let scale = self.egui.egui_ctx().pixels_per_point();
        self.painter.paint_and_update_textures(size.into(), scale, &self.primitives, &mut self.textures);
        self.window_context.present();
    }

    fn show_cursor(&self) {
        if !self.pointer_in_page {
            return;
        }
        match input::cursor(self.page_cursor) {
            Some(icon) => {
                self.window.set_cursor(icon);
                self.window.set_cursor_visible(true);
            },
            None => self.window.set_cursor_visible(false),
        }
    }

    /// Whether the pointer is on the page itself, not on a popup above it.
    fn over_page(&self) -> bool {
        if self.view().is_none() || !self.content.to_f64().contains(self.pointer) {
            return false;
        }
        let context = self.egui.egui_ctx();
        let scale = f64::from(context.pixels_per_point());
        let position = egui::pos2((self.pointer.x / scale) as f32, (self.pointer.y / scale) as f32);
        context.layer_id_at(position).is_none_or(|layer| layer.order == egui::Order::Background)
    }

    fn page_point(&self) -> DevicePoint {
        DevicePoint::new((self.pointer.x - f64::from(self.content.min_x())) as f32, (self.pointer.y - f64::from(self.content.min_y())) as f32)
    }

    pub fn on_window_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        match &event {
            WindowEvent::CloseRequested => return self.exit(event_loop),
            WindowEvent::RedrawRequested => return self.redraw(),
            WindowEvent::Focused(focused) => self.pacer.set_focused(*focused),
            WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. } => {
                self.pacer.user_acted();
            },
            _ => {},
        }
        match &event {
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::KeyboardInput { event: key, .. } => {
                if key.state == ElementState::Pressed && self.shortcut(key) {
                    self.sync();
                    self.refresh();
                    return if self.tabs.is_empty() { self.exit(event_loop) };
                }
                if self.page_focused
                    && !self.page_menu_open()
                    && let Some(view) = self.view()
                {
                    if key.state == ElementState::Pressed {
                        self.host.user_acted();
                        if key.text.is_some()
                            && let Some(tab) = self.tabs.active_mut()
                        {
                            tab.edited = true;
                        }
                    }
                    view.notify_input_event(InputEvent::Keyboard(input::keyboard(key, self.modifiers)));
                    return;
                }
            },
            WindowEvent::Ime(ime) if self.page_focused && !self.page_menu_open() => {
                if let Some(view) = self.view() {
                    let event = match ime {
                        Ime::Preedit(text, _) => ImeEvent::Composition(CompositionEvent { state: CompositionState::Update, data: text.clone() }),
                        Ime::Commit(text) => {
                            if let Some(tab) = self.tabs.active_mut() {
                                tab.edited = true;
                            }
                            ImeEvent::Commit(text.clone())
                        },
                        Ime::Disabled => ImeEvent::Dismissed,
                        Ime::Enabled => return,
                    };
                    view.notify_input_event(InputEvent::Ime(event));
                }
                return;
            },
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    self.window_context.resize(*size);
                }
            },
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                let scale = *scale_factor as f32;
                self.host.set_scale(scale);
                for view in self.tabs.iter().filter_map(|t| t.view.as_ref()) {
                    view.set_hidpi_scale_factor(euclid::Scale::new(scale));
                }
            },
            WindowEvent::ThemeChanged(theme) => self.apply_page_theme(Some(*theme)),
            _ => {},
        }
        if self.pointer_event(&event) {
            return;
        }
        if self.egui.on_window_event(&self.window, &event).repaint {
            self.refresh();
        }
    }

    /// Route pointer input. Returns true when the page alone should receive it.
    fn pointer_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = Point2D::new(position.x, position.y);
                let inside = self.over_page();
                let left = self.pointer_in_page && !inside;
                self.pointer_in_page = inside;
                if let Some(view) = self.view() {
                    if inside {
                        view.notify_input_event(InputEvent::MouseMove(MouseMoveEvent::new(self.page_point().into())));
                    } else if left {
                        view.notify_input_event(InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
                        self.window.set_cursor_visible(true);
                    }
                }
                // The interface still tracks the pointer, for hover effects and open menus.
                false
            },
            WindowEvent::CursorLeft { .. } => {
                if std::mem::take(&mut self.pointer_in_page)
                    && let Some(view) = self.view()
                {
                    view.notify_input_event(InputEvent::MouseLeftViewport(MouseLeftViewportEvent::default()));
                }
                false
            },
            WindowEvent::MouseInput { state, button, .. } => {
                let inside = self.over_page();
                // Clicking a menu drawn for the page must not take focus from it.
                if *state == ElementState::Pressed && inside != self.page_focused && (inside || !self.page_menu_open()) {
                    self.focus_page(inside);
                    self.refresh();
                }
                if inside && let Some(view) = self.view() {
                    let action = match state {
                        ElementState::Pressed => {
                            self.host.user_acted();
                            MouseButtonAction::Down
                        },
                        ElementState::Released => MouseButtonAction::Up,
                    };
                    view.notify_input_event(InputEvent::MouseButton(MouseButtonEvent::new(action, input::button(*button), self.page_point().into())));
                }
                // Popups close when the user clicks elsewhere, so the interface sees clicks too.
                false
            },
            WindowEvent::MouseWheel { delta, .. } if self.over_page() => {
                let (x, y, mode) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (f64::from(*x) * LINE, f64::from(*y) * LINE, WheelMode::DeltaLine),
                    MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
                };
                if self.modifiers.control_key() {
                    self.zoom(if y > 0.0 { 1.1 } else { 1.0 / 1.1 });
                } else if let Some(view) = self.view() {
                    let delta = WheelDelta { x, y, z: 0.0, mode };
                    view.notify_input_event(InputEvent::Wheel(WheelEvent::new(delta, self.page_point().into(), input::modifiers(self.modifiers))));
                }
                true
            },
            _ => false,
        }
    }

    fn zoom(&mut self, factor: f32) {
        if let Some(tab) = self.tabs.active() {
            let scale = tab.page_zoom() * factor;
            self.set_zoom(scale);
        }
    }

    fn set_zoom(&mut self, scale: f32) {
        let Some(tab) = self.tabs.active_mut() else { return };
        if tab.view.is_none() || !tab.set_page_zoom(scale) {
            return;
        }
        if let Some(view) = &tab.view {
            view.set_page_zoom(tab.page_zoom());
        }
        self.session_changed();
    }

    /// Returns whether there is a page to search.
    fn open_find(&mut self) -> bool {
        if self.view().is_none() {
            return false;
        }
        self.focus_page(false);
        self.state.find.get_or_insert_default().focus = true;
        true
    }

    fn find_again(&mut self, back: bool) -> bool {
        if self.state.find.is_none() {
            return self.open_find();
        }
        self.perform(Action::Find(if back { -1 } else { 1 }));
        true
    }

    /// Chrome-compatible shortcuts. Returns whether the key was used.
    fn shortcut(&mut self, key: &KeyEvent) -> bool {
        let (ctrl, shift, alt) = (self.modifiers.control_key(), self.modifiers.shift_key(), self.modifiers.alt_key());
        let active = self.tabs.active().map(|t| t.id);
        let action = match key.logical_key.as_ref() {
            // AltGr reports Ctrl+Alt on Windows and must keep typing characters.
            Key::Character(text) if ctrl && !alt => match (text.to_lowercase().as_str(), shift) {
                ("t", false) => Action::OpenTab(Destination::Page(Page::NewTab)),
                ("t", true) => Action::Reopen,
                ("w", false) => match active {
                    Some(id) => Action::Close(id),
                    None => return false,
                },
                ("r", _) => Action::Reload,
                ("d", false) => Action::ToggleBookmark,
                ("f", false) => return self.open_find(),
                ("g", _) => return self.find_again(shift),
                ("h", false) => Action::OpenTab(Destination::Page(Page::History)),
                ("o", true) => Action::OpenTab(Destination::Page(Page::Bookmarks)),
                ("l", false) => {
                    self.focus_page(false);
                    self.state.focus_address = true;
                    return true;
                },
                ("+" | "=", _) => {
                    self.zoom(1.1);
                    return true;
                },
                ("-", _) => {
                    self.zoom(1.0 / 1.1);
                    return true;
                },
                ("0", _) => {
                    self.set_zoom(1.0);
                    return true;
                },
                ("9", false) => {
                    self.tabs.activate_index(self.tabs.len().saturating_sub(1));
                    return true;
                },
                (digit @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"), false) => {
                    self.tabs.activate_index(usize::from(digit.as_bytes()[0] - b'1'));
                    return true;
                },
                _ => return false,
            },
            Key::Named(NamedKey::Tab) if ctrl && !alt => {
                self.tabs.cycle(!shift);
                return true;
            },
            Key::Named(NamedKey::ArrowLeft) if alt && !ctrl => Action::Back,
            Key::Named(NamedKey::ArrowRight) if alt && !ctrl => Action::Forward,
            Key::Named(NamedKey::F3) => return self.find_again(shift),
            Key::Named(NamedKey::Escape) if self.state.find.is_some() && !self.page_menu_open() => Action::CloseFind,
            Key::Named(NamedKey::F5) => Action::Reload,
            Key::Named(NamedKey::F6) => {
                self.focus_page(false);
                self.state.focus_address = true;
                return true;
            },
            Key::Named(NamedKey::F11) => {
                self.set_fullscreen(!self.fullscreen);
                return true;
            },
            _ => return false,
        };
        self.perform(action);
        true
    }

    /// Do not discard the renderer while its trusted download consent,
    /// native dialog, or permission action still needs the view.
    fn protected_tabs(&self) -> Vec<TabId> {
        self.tabs.iter().filter(|tab| {
            self.pending_download.as_ref().is_some_and(|(id, _)| *id == tab.id)
                || self.active_download.as_ref().is_some_and(|(id, _, _)| *id == tab.id)
                || tab.view.as_ref().is_some_and(|view| {
                    self.state.controls.iter().any(|(id, _)| *id == view.id())
                        || self.state.permissions.iter().any(|(id, _)| *id == view.id())
                })
        }).map(|tab| tab.id).collect()
    }

    fn suspend_idle(&mut self, now: Instant, limit: Duration, protected: &[TabId]) -> usize {
        let mut count = 0;
        for id in self.tabs.idle_excluding(now, limit, protected) {
            if let Some(view) = self.tabs.get_mut(id).and_then(|t| t.view.take()) {
                self.forget_controls(&view);
                count += 1;
            }
        }
        if count > 0 { self.refresh(); }
        count
    }

    /// Release the oldest background pages once more than `LIVE_BACKGROUND_TABS` are open.
    fn suspend_beyond_budget(&mut self, protected: &[TabId]) {
        let mut count = 0;
        let keep = if nimbo::diagnostics::experiment("abas-3") { 3 } else { LIVE_BACKGROUND_TABS };
        for id in self.tabs.beyond_live_budget(keep, protected) {
            if let Some(view) = self.tabs.get_mut(id).and_then(|t| t.view.take()) {
                self.forget_controls(&view);
                count += 1;
            }
        }
        if count > 0 {
            self.refresh();
        }
    }

    /// Run due work and return when to wake next; `None` sleeps until something happens.
    pub fn on_idle(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self.repaint_at.is_some_and(|at| at <= now) {
            self.repaint_at = None;
            self.refresh();
        }
        self.frames.report(now);
        self.pacer.set_playing(self.tabs.active().is_some_and(|t| t.playing));
        if self.session_due.is_some_and(|at| at <= now) {
            self.save_session();
        }
        let limit = Duration::from_secs(u64::from(self.profile.settings.suspend_after_minutes) * 60);
        let mut suspend_at = None;
        if !limit.is_zero() {
            let protected = self.protected_tabs();
            self.suspend_beyond_budget(&protected);
            self.suspend_idle(now, limit, &protected);
            // Only an eligible background tab contributes a wake deadline.
            // Pending operations will wake the browser normally when they finish.
            let eligible = self.tabs.idle_excluding(now, Duration::ZERO, &protected);
            suspend_at = self.tabs.iter().filter(|t| eligible.contains(&t.id)).map(|t| t.last_active + limit).min();
        }
        [self.repaint_at, self.session_due, suspend_at].into_iter().flatten().min()
    }

    fn exit(&mut self, event_loop: &ActiveEventLoop) {
        self.cancel_download();
        self.save_session();
        event_loop.exit();
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.window_context.make_current();
        self.painter.destroy();
    }
}

fn at_least_one(size: PhysicalSize<u32>) -> PhysicalSize<u32> {
    PhysicalSize::new(size.width.max(1), size.height.max(1))
}

#[cfg(test)]
mod tests {
    use super::has_room;
    use winit::dpi::LogicalSize;

    #[test]
    fn small_screens_get_a_maximized_window() {
        for (width, height) in [(1024.0, 768.0), (1280.0, 800.0), (1366.0, 768.0)] {
            assert!(!has_room(LogicalSize::new(width, height)), "{width}x{height}");
        }
        assert!(has_room(LogicalSize::new(1920.0, 1080.0)));
    }
}


/// Title bar and system controls: forced by the browser theme, or left to Windows on Sistema.
fn window_theme(theme: profile::Theme) -> Option<winit::window::Theme> {
    match theme {
        profile::Theme::Dark => Some(winit::window::Theme::Dark),
        profile::Theme::Light => Some(winit::window::Theme::Light),
        profile::Theme::System => None,
    }
}

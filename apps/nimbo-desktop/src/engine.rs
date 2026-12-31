//! The boundary with Servo: network policy, blocking and page events.
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use servo::{
    ConsoleLogLevel, CreateNewWebViewRequest, Cursor, EmbedderControl, EmbedderControlId, EventLoopWaker, JSValue, LoadStatus,
    MediaSessionEvent, MediaSessionPlaybackState, NavigationRequest, Opts, OutputOptions, PermissionRequest, Preferences,
    RenderingContext, Servo, ServoBuilder, ServoDelegate, ServoError, StorageType, UserContentManager, UserScript, WebResourceLoad,
    WebResourceResponse, WebView,
    WebViewBuilder, WebViewDelegate,
};
use url::Url;

use crate::diagnostics;
use crate::gate::{self, Verdict};
use crate::shield::Shield;
use crate::site_data::{SiteDataSelection, SiteDataSnapshot};

/// Pages may open a new tab only shortly after the user interacted with them.
const ACTIVATION: Duration = Duration::from_secs(1);

/// Something the interface must react to. Queued, so that engine callbacks never re-enter it.
pub enum Event {
    Url(WebView, Url),
    Title(WebView, String),
    /// The page of the tab was requested, and has not replaced the current one yet.
    Navigating(WebView),
    Load(WebView, LoadStatus),
    Frame(WebView),
    Cursor(WebView, Cursor),
    Status(WebView, Option<String>),
    Playing(WebView, bool),
    Fullscreen(WebView, bool),
    /// A page opened a new view, already loading.
    Opened(WebView),
    Closed(WebView),
    Crashed(WebView),
    Control(WebView, EmbedderControl),
    HideControl(EmbedderControlId),
    Permission(WebView, PermissionRequest),
    Icon(WebView),
    /// Result of [`Host::find`]: the selected match, counted from 1, and how many there are.
    Found(WebView, usize, usize),
    AdBlocked(WebView),
    PopupBlocked,
    /// A public address was refused while the isolation gate is closed.
    Locked(Url),
}

/// Blocker state the interface can change at any time.
#[derive(Default, Clone)]
pub struct ShieldRules {
    pub enabled: bool,
    pub exceptions: BTreeSet<String>,
}

/// Receives every engine callback for all tabs of a window.
pub struct Host {
    context: Rc<dyn RenderingContext>,
    shield: Shield,
    pub rules: RefCell<ShieldRules>,
    public_web: bool,
    events: RefCell<Vec<Event>>,
    last_input: Cell<Option<Instant>>,
    scale: Cell<f32>,
    /// Color scheme pages are told to prefer; Servo assumes light until told.
    theme: Cell<servo::Theme>,
    /// Lets the delegate hand itself to views created by pages.
    this: Weak<Host>,
    /// Only with the diagnostic log: the probe script in `assets/sonda-diagnostico.js`.
    probe: RefCell<Option<Rc<UserContentManager>>>,
}

impl Host {
    pub fn new(context: Rc<dyn RenderingContext>, shield: Shield, rules: ShieldRules, public_web: bool) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            context,
            shield,
            rules: RefCell::new(rules),
            public_web,
            events: RefCell::default(),
            last_input: Cell::new(None),
            scale: Cell::new(1.0),
            theme: Cell::new(servo::Theme::Light),
            this: this.clone(),
            probe: RefCell::new(None),
        })
    }

    pub fn open(self: &Rc<Self>, servo: &Servo, url: Url) -> WebView {
        if diagnostics::enabled() && !diagnostics::experiment("sem-sonda") && self.probe.borrow().is_none() {
            let manager = UserContentManager::new(servo);
            manager.add_script(Rc::new(UserScript::new(include_str!("../assets/sonda-diagnostico.js").into(), None)));
            *self.probe.borrow_mut() = Some(Rc::new(manager));
        }
        self.finish(WebViewBuilder::new(servo, self.context.clone()).url(url))
    }

    fn finish(self: &Rc<Self>, builder: WebViewBuilder) -> WebView {
        let builder = match self.probe.borrow().as_ref() {
            Some(manager) => builder.user_content_manager(manager.clone()),
            None => builder,
        };
        let view = builder.hidpi_scale_factor(euclid::Scale::new(self.scale.get())).delegate(self.clone()).build();
        view.notify_theme_change(self.theme.get());
        view
    }

    pub fn set_scale(&self, scale: f32) {
        self.scale.set(scale);
    }

    /// Color scheme for views created from now on. Existing views must be notified by the caller.
    pub fn set_theme(&self, theme: servo::Theme) {
        self.theme.set(theme);
    }

    /// Record a click or key press sent to a page.
    pub fn user_acted(&self) {
        self.last_input.set(Some(Instant::now()));
    }

    /// Select a match of `text` in the page: the current one, or `step` matches away. The script
    /// runs inside the page, so a hostile page can see the text and lie about the result.
    pub fn find(self: &Rc<Self>, view: &WebView, text: &str, step: i32) {
        let text = serde_json::Value::from(text);
        let (host, target) = (Rc::downgrade(self), view.clone());
        view.evaluate_javascript(format!("{}({text}, {step})", FIND.trim_end()), move |result| {
            let count = |value: &JSValue| if let JSValue::Number(n) = value { *n as usize } else { 0 };
            let (current, total) = match result {
                Ok(JSValue::Array(values)) if values.len() == 2 => (count(&values[0]), count(&values[1])),
                _ => (0, 0),
            };
            if let Some(host) = host.upgrade() {
                host.push(Event::Found(target, current, total));
            }
        });
    }

    pub fn take_events(&self) -> Vec<Event> {
        self.events.take()
    }

    pub fn verdict(&self, url: &Url) -> Verdict {
        gate::check(url, self.public_web)
    }

    fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
    }

    fn refuse(&self, load: WebResourceLoad) {
        let url = load.request().url.clone().into_url();
        load.intercept(WebResourceResponse::new(url)).cancel();
    }

    fn shielded(&self, page: &Url) -> bool {
        let rules = self.rules.borrow();
        rules.enabled && !page.host_str().is_some_and(|h| rules.exceptions.contains(h))
    }
}

impl WebViewDelegate for Host {
    fn notify_url_changed(&self, view: WebView, url: Url) {
        self.push(Event::Url(view, url));
    }
    fn notify_page_title_changed(&self, view: WebView, title: Option<String>) {
        self.push(Event::Title(view, title.unwrap_or_default()));
    }
    fn notify_load_status_changed(&self, view: WebView, status: LoadStatus) {
        diagnostics::note("carga", &format!("{status:?}"));
        self.push(Event::Load(view, status));
    }
    fn notify_new_frame_ready(&self, view: WebView) {
        self.push(Event::Frame(view));
    }
    fn notify_cursor_changed(&self, view: WebView, cursor: Cursor) {
        self.push(Event::Cursor(view, cursor));
    }
    fn notify_favicon_changed(&self, view: WebView) {
        self.push(Event::Icon(view));
    }
    fn notify_status_text_changed(&self, view: WebView, status: Option<String>) {
        self.push(Event::Status(view, status));
    }
    fn notify_media_session_event(&self, view: WebView, event: MediaSessionEvent) {
        if let MediaSessionEvent::PlaybackStateChange(state) = event {
            self.push(Event::Playing(view, matches!(state, MediaSessionPlaybackState::Playing)));
        }
    }
    fn notify_fullscreen_state_changed(&self, view: WebView, fullscreen: bool) {
        self.push(Event::Fullscreen(view, fullscreen));
    }
    fn notify_closed(&self, view: WebView) {
        self.push(Event::Closed(view));
    }
    fn notify_crashed(&self, view: WebView, reason: String, backtrace: Option<String>) {
        diagnostics::note("parou", &reason);
        if let Some(backtrace) = backtrace {
            diagnostics::note("pilha", &backtrace);
        }
        self.push(Event::Crashed(view));
    }
    fn show_console_message(&self, _view: WebView, level: ConsoleLogLevel, message: String) {
        diagnostics::note(&format!("console-{level:?}"), &message);
    }
    fn show_embedder_control(&self, view: WebView, control: EmbedderControl) {
        self.push(Event::Control(view, control));
    }
    fn hide_embedder_control(&self, _view: WebView, id: EmbedderControlId) {
        self.push(Event::HideControl(id));
    }
    fn request_permission(&self, view: WebView, request: PermissionRequest) {
        self.push(Event::Permission(view, request));
    }

    fn request_navigation(&self, _view: WebView, request: NavigationRequest) {
        match self.verdict(&request.url) {
            Verdict::Allow => request.allow(),
            verdict => {
                if verdict == Verdict::Locked {
                    self.push(Event::Locked(request.url.clone()));
                }
                request.deny();
            },
        }
    }

    fn request_create_new(&self, _parent: WebView, request: CreateNewWebViewRequest) {
        // One gesture opens at most one tab.
        let allowed = self.last_input.take().is_some_and(|at| at.elapsed() <= ACTIVATION);
        match self.this.upgrade().filter(|_| allowed) {
            Some(this) => {
                let view = this.finish(request.builder(self.context.clone()));
                self.push(Event::Opened(view));
            },
            None => self.push(Event::PopupBlocked),
        }
    }

    /// Every request passes here. Our vendored servo-net reports the current
    /// target at every redirect, so both the gate and Shield can check it.
    /// `start` also keeps the connection-layer restriction active.
    fn load_web_resource(&self, view: WebView, load: WebResourceLoad) {
        let request = load.request();
        let url = request.url.clone().into_url();
        if diagnostics::enabled() {
            let main = if request.is_for_main_frame { " (pagina)" } else { "" };
            diagnostics::note("pedido", &format!("{:?}{main} {}", request.destination, diagnostics::address(&url)));
        }
        if request.is_for_main_frame {
            self.push(Event::Navigating(view.clone()));
        }
        if gate::check_request(&url, self.public_web, request.is_redirect) != Verdict::Allow {
            if !request.is_for_main_frame {
                return self.refuse(load);
            }
            // A cancelled page load would leave the tab stuck, so answer with a page instead.
            self.push(Event::Locked(url.clone()));
            let mut answer = load.intercept(WebResourceResponse::new(url));
            answer.send_body_data(REFUSED.as_bytes().to_vec());
            return answer.finish();
        }
        // While a page is loading, the view may still report the previous one; prefer the referrer.
        let page = request.referrer_url.clone().map(|u| u.into_url()).or_else(|| view.url());
        let kind = format!("{:?}", request.destination).to_ascii_lowercase();
        let kind = if kind == "none" { "" } else { &kind };
        if let Some(page) = page
            && self.shielded(&page)
            && self.shield.blocks(&url, &page, kind)
        {
            self.push(Event::AdBlocked(view));
            self.refuse(load);
        }
    }
}

const FIND: &str = include_str!("find.js");

const REFUSED: &str = "<!doctype html><meta charset=utf-8><title>Bloqueado</title><p>O Nimbo não abriu este endereço.";

/// Requests not tied to a tab, such as those from service workers.
struct Background(Weak<Host>);

impl ServoDelegate for Background {
    fn notify_error(&self, error: ServoError) {
        diagnostics::note("erro-servo", &format!("{error:?}"));
    }
    fn show_console_message(&self, level: ConsoleLogLevel, message: String) {
        diagnostics::note(&format!("console-{level:?}"), &message);
    }
    fn load_web_resource(&self, load: WebResourceLoad) {
        let Some(host) = self.0.upgrade() else {
            let url = load.request().url.clone().into_url();
            load.intercept(WebResourceResponse::new(url)).cancel();
            return;
        };
        let request = load.request();
        let url = request.url.clone().into_url();
        let ad = request
            .referrer_url
            .clone()
            .map(|u| u.into_url())
            .is_some_and(|page| host.shielded(&page) && host.shield.blocks(&url, &page, ""));
        if ad || gate::check_request(&url, host.public_web, request.is_redirect) != Verdict::Allow {
            host.refuse(load);
        }
    }
}

/// Number of site-data records and HTTP cache entries still present after the
/// supported Servo 0.9 clearing operations completed. A live webpage can
/// immediately recreate its own data, so this is a snapshot, not an enduring
/// privacy guarantee.
#[derive(Debug, PartialEq, Eq)]
pub struct ClearSiteDataReport {
    pub remaining_sites: usize,
    pub remaining_cache_entries: usize,
}

/// Clear only explicitly selected categories exposed by the pinned Servo
/// engine. No JS is injected, no profile paths are removed, and unsupported
/// stores are not represented as cleared.
pub fn clear_selected_site_data(servo: &Servo, selection: SiteDataSelection) -> SiteDataSnapshot {
    let sites = servo.site_data_manager();
    let mut web_storage = StorageType::empty();
    if selection.local_storage {
        web_storage |= StorageType::Local;
    }
    if selection.session_storage {
        web_storage |= StorageType::Session;
    }
    if !web_storage.is_empty() {
        let names: Vec<String> = sites.site_data(web_storage).into_iter().map(|site| site.name()).collect();
        sites.clear_site_data(&names.iter().map(String::as_str).collect::<Vec<_>>(), web_storage);
    }
    if selection.cookies {
        // The all-cookie operation also covers cookies that were not enumerated.
        sites.clear_cookies(None);
    }
    let network = servo.network_manager();
    if selection.http_cache {
        network.clear_cache();
    }
    SiteDataSnapshot {
        cookies_remaining: selection.cookies.then(|| sites.site_data(StorageType::Cookies).len()),
        local_storage_remaining: selection.local_storage.then(|| sites.site_data(StorageType::Local).len()),
        session_storage_remaining: selection.session_storage.then(|| sites.site_data(StorageType::Session).len()),
        http_cache_remaining: selection.http_cache.then(|| network.cache_entries().len()),
    }
}

/// Retain the all-supported-category operation for existing engine tests
/// and callers. Use explicit flags rather than assuming future StorageType
/// variants are covered by our implementation.
pub fn clear_supported_site_data(servo: &Servo) -> ClearSiteDataReport {
    let report = clear_selected_site_data(servo, SiteDataSelection::all());
    let known = StorageType::Cookies | StorageType::Local | StorageType::Session;
    ClearSiteDataReport {
        remaining_sites: servo.site_data_manager().site_data(known).len(),
        remaining_cache_entries: report.http_cache_remaining.unwrap_or(0),
    }
}

pub struct EngineOptions {
    /// `None` keeps cookies and site storage in temporary files.
    pub data: Option<PathBuf>,
    /// Run pages in separate processes. This contains crashes; it is not a security sandbox.
    pub multiprocess: bool,
}

/// Trades a little CPU for much less memory. After 15 script-heavy pages in one tab, these took
/// the process tree from 714 to about 322 MiB; constant allocation in a page costs about 10% more CPU.
fn limit_memory(preferences: &mut Preferences) {
    // Only the pages one step away stay alive; going further back loads the page again.
    preferences.session_history_max_length = 1;
    if diagnostics::experiment("gc-padrao") {
        // Test: SpiderMonkey's own collection pacing, to tell whether the tuning below costs
        // processor on script-heavy pages (Bing spent half a core in helper threads, 29/12).
        return;
    }
    // Collect script memory sooner and give empty blocks back to the system.
    preferences.js_mem_gc_low_frequency_heap_growth = 120;
    preferences.js_mem_gc_high_frequency_heap_growth_min = 120;
    preferences.js_mem_gc_high_frequency_heap_growth_max = 150;
    preferences.js_mem_gc_malloc_threshold_base_mb = 16;
    preferences.js_mem_gc_empty_chunk_count_min = 0;
}

/// Servo features that are off by default but that many sites need to show anything.
/// IntersectionObserver is experimental in Servo 0.9 (`dom_intersection_observer_enabled`);
/// without it 15 of Brazil's 50 most visited sites threw "IntersectionObserver is not
/// defined" on 29/12 (Netflix, Spotify, Nubank, Serasa, Yahoo, LinkedIn among them), and some
/// showed only their own error page. See docs/CONVERSAS_LUME_CLAUDE.md.
fn enable_web_features(preferences: &mut Preferences) {
    preferences.dom_intersection_observer_enabled = true;
}

/// Engine settings tried only in diagnostic runs (`NIMBO_DIAGNOSTICO=1,<name>`), to measure
/// one change at a time before it becomes the default.
fn try_experiments(preferences: &mut Preferences) {
    if diagnostics::experiment("sem-ion") {
        preferences.js_ion_enabled = false;
    }
    if diagnostics::experiment("sem-offthread") {
        preferences.js_offthread_compilation_enabled = false;
    }
    if diagnostics::experiment("cache-pequeno") {
        preferences.network_http_cache_size = 1000;
    }
    if diagnostics::experiment("layout-1") {
        preferences.layout_threads = 1;
    }
}

pub fn start(options: EngineOptions, waker: Box<dyn EventLoopWaker>, host: &Rc<Host>) -> Servo {
    let opts = Opts {
        // A failing page must not take the browser down with it.
        hard_fail: false,
        multiprocess: options.multiprocess,
        // Servo has no sandbox on Windows, and the one on Linux (gaol 0.2.1) kills pages at
        // start: its 2015 system call list lacks prlimit64. This is why `gate` stays closed.
        sandbox: false,
        temporary_storage: options.data.is_none(),
        config_dir: options.data,
        // Only with the opt-in diagnostic log: where the engine spends its time, by category,
        // written next to the log when the browser closes.
        time_profiling: (diagnostics::enabled() && !diagnostics::experiment("sem-sonda"))
            .then(|| OutputOptions::FileName(std::env::temp_dir().join("nimbo-perfil.tsv").to_string_lossy().into_owned())),
        ..Opts::default()
    };
    let mut preferences = Preferences::default();
    limit_memory(&mut preferences);
    enable_web_features(&mut preferences);
    try_experiments(&mut preferences);
    if !host.public_web {
        // Everything but loopback goes to a proxy on port 0, where no connection can succeed.
        preferences.network_http_proxy_uri = "http://127.0.0.1:0".into();
        preferences.network_https_proxy_uri = "http://127.0.0.1:0".into();
        preferences.network_http_no_proxy = "localhost,127.0.0.0/8,::1".into();
    }
    let servo = ServoBuilder::default()
        .opts(opts)
        .preferences(preferences)
        .event_loop_waker(waker)
        .build();
    servo.set_delegate(Rc::new(Background(Rc::downgrade(host))));
    servo
}


/// Color scheme pages should prefer (`prefers-color-scheme`): the browser's own choice,
/// or the system's when the user left it on Sistema.
pub fn page_theme(choice: crate::profile::Theme, system_dark: bool) -> servo::Theme {
    use crate::profile::Theme;
    match choice {
        Theme::Dark => servo::Theme::Dark,
        Theme::Light => servo::Theme::Light,
        Theme::System if system_dark => servo::Theme::Dark,
        Theme::System => servo::Theme::Light,
    }
}

#[cfg(test)]
mod page_theme_tests {
    use super::page_theme;
    use crate::profile::Theme;

    #[test]
    fn pages_follow_the_browser_theme_and_the_system_only_when_asked() {
        assert_eq!(page_theme(Theme::Dark, false), servo::Theme::Dark);
        assert_eq!(page_theme(Theme::Light, true), servo::Theme::Light);
        assert_eq!(page_theme(Theme::System, true), servo::Theme::Dark);
        assert_eq!(page_theme(Theme::System, false), servo::Theme::Light);
    }
}

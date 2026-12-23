//! Windows-only native laboratory. No WebView, web engine, network or external crates.
//! Unsafe code is confined to the Win32 adapter, not the command model.
#[cfg(not(windows))]
fn main() {
    println!("Nimbo desktop laboratory currently targets Windows.");
}

#[cfg(windows)]
#[path = "nimbo_desktop_session_file/mod.rs"]
mod session_file;

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionSmoke {
    Disabled,
    Restart,
    Checkpoint,
}


#[cfg(windows)]
#[derive(Clone, Copy)]
enum WindowIdentity<'a> {
    Laboratory,
    Profile(&'a str),
    Private,
}

#[cfg(windows)]
impl WindowIdentity<'_> {
    fn title(self) -> String {
        match self {
            Self::Laboratory => "Nimbo - offline laboratory".into(),
            Self::Profile(name) => format!("Nimbo - profile {name} (offline)"),
            Self::Private => "Nimbo - private window (offline)".into(),
        }
    }
}


#[cfg(windows)]
fn main() -> Result<(), String> {
    let mut smoke = false;
    let mut local_page_lab = false;
    let mut transport_fixture = false;
    let mut isolated_transport_fixture = false;
    let mut session_path: Option<std::path::PathBuf> = None;
    let mut session_smoke = SessionSmoke::Disabled;
    let mut profile = None;
    let mut profile_root: Option<std::path::PathBuf> = None;
    let mut private = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--session-file" {
            if session_path.is_some() { return Err("Specify only one session file".into()); }
            session_path = Some(args.next().ok_or("Missing session file path")?.into());
        }
        if arg == "--profile" {
            if profile.is_some() { return Err("Specify only one profile".into()); }
            profile = Some(session_file::ProfileName::parse(&args.next().ok_or("Missing profile name")?)?);
        }
        if arg == "--profile-root" {
            if profile_root.is_some() { return Err("Specify only one profile root".into()); }
            profile_root = Some(args.next().ok_or("Missing profile root")?.into());
        }
        if arg == "--private" { private = true; }
        if arg == "--session-smoke" || arg == "--session-checkpoint-smoke" {
            if session_smoke != SessionSmoke::Disabled { return Err("Select only one session test mode".into()); }
            session_smoke = if arg == "--session-smoke" { SessionSmoke::Restart } else { SessionSmoke::Checkpoint };
        }
        if arg == "--smoke" { smoke = true; }
        if arg == "--local-page-lab" { local_page_lab = true; }
        if arg == "--transport-fixture-smoke" { transport_fixture = true; }
        if arg == "--isolated-transport-fixture-smoke" { isolated_transport_fixture = true; }
    }
    if (transport_fixture || isolated_transport_fixture) && (!smoke || local_page_lab || (transport_fixture && isolated_transport_fixture)) {
        return Err("Select exactly one transport fixture mode with --smoke".into());
    }
    if profile_root.is_some() && profile.is_none() {
        return Err("--profile-root requires --profile".into());
    }
    if profile.is_some() && session_path.is_some() {
        return Err("Choose either --profile or --session-file".into());
    }
    let persistent = session_path.is_some() || profile.is_some();
    if private && (persistent || session_smoke != SessionSmoke::Disabled
        || local_page_lab || transport_fixture || isolated_transport_fixture)
    {
        return Err("Private windows do not accept persistence or transport fixtures".into());
    }
    if persistent && (smoke || local_page_lab || transport_fixture || isolated_transport_fixture) {
        return Err("Session files require the normal window or a session test mode".into());
    }
    if session_smoke != SessionSmoke::Disabled && !persistent {
        return Err("Session smoke requires --profile or --session-file".into());
    }
    if let Some(profile) = profile.as_ref() {
        session_path = Some(profile.session_path(profile_root.as_deref())?);
    }
    let identity = if private {
        WindowIdentity::Private
    } else if let Some(profile) = profile.as_ref() {
        WindowIdentity::Profile(profile.as_str())
    } else {
        WindowIdentity::Laboratory
    };
    win::run(smoke, local_page_lab, transport_fixture || isolated_transport_fixture, isolated_transport_fixture,
        session_path.as_deref(), session_smoke, identity)
}

// None leaves the message to normal dispatch; Some(false) consumes auto-repeat.
#[cfg(any(windows, test))]
fn address_enter(address: isize, target: isize, message: u32, key: usize, flags: isize) -> Option<bool> {
    (address != 0 && target == address && message == 0x0100 && key == 0x0d)
        .then_some(flags & (1 << 30) == 0)
}

#[cfg(windows)]
mod win {
    mod local_page { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bin/nimbo_desktop_local_page/mod.rs")); }
    use super::{session_file::SessionFile, SessionSmoke, WindowIdentity};
    use nimbo_core::desktop::{address, body, title, Command, DesktopModel, LocalDestination};
    use nimbo_core::raster::{fixture_scene, Surface};
    use std::{cell::RefCell, ffi::c_void, mem::size_of, ptr};

    type Handle = isize;
    type LResult = isize;
    type WndProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> LResult;

    #[repr(C)]
    struct WndClass {
        style: u32,
        proc: Option<WndProc>,
        cls_extra: i32,
        wnd_extra: i32,
        instance: Handle,
        icon: Handle,
        cursor: Handle,
        background: Handle,
        menu: *const u16,
        class: *const u16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Point { x: i32, y: i32 }
    #[repr(C)]
    #[derive(Default)]
    struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: Handle, message: u32, wparam: usize, lparam: isize,
        time: u32, point: Point, private: u32,
    }
    #[repr(C)]
    struct PaintStruct {
        dc: Handle, erase: i32, rect: Rect, restore: i32, inc_update: i32, reserved: [u8; 32],
    }
    #[repr(C)]
    struct BitmapInfoHeader {
        size: u32, width: i32, height: i32, planes: u16, bit_count: u16,
        compression: u32, size_image: u32, x_ppm: i32, y_ppm: i32,
        clr_used: u32, clr_important: u32,
    }
    #[repr(C)]
    struct BitmapInfo { header: BitmapInfoHeader, colors: [u32; 1] }
    #[repr(C)]
    struct InitControls { size: u32, classes: u32 }
    #[repr(C)]
    struct TabItem {
        mask: u32, state: u32, state_mask: u32,
        text: *mut u16, text_max: i32, image: i32, param: isize,
    }
    #[repr(C)]
    struct Notify { from: Handle, id: usize, code: u32 }
    #[repr(C)]
    struct MinMaxInfo {
        reserved: Point, max_size: Point, max_position: Point,
        min_track: Point, max_track: Point,
    }

    #[repr(C)]
    struct Accel { flags: u8, key: u16, command: u16 }
    const _: [(); 6] = [(); size_of::<Accel>()];

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Handle;
    }
    #[link(name = "comctl32")]
    extern "system" {
        fn InitCommonControlsEx(init: *const InitControls) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(index: i32) -> Handle;
        fn StretchDIBits(dc: Handle, x: i32, y: i32, dw: i32, dh: i32,
            sx: i32, sy: i32, sw: i32, sh: i32, bits: *const c_void,
            info: *const BitmapInfo, usage: u32, rop: u32) -> i32;
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn CreateDIBSection(dc: Handle, info: *const BitmapInfo, usage: u32,
            bits: *mut *mut c_void, section: Handle, offset: u32) -> Handle;
        fn SelectObject(dc: Handle, object: Handle) -> Handle;
        fn DeleteObject(object: Handle) -> i32;
        fn DeleteDC(dc: Handle) -> i32;
        fn GetPixel(dc: Handle, x: i32, y: i32) -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClass) -> u16;
        fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32,
            x: i32, y: i32, w: i32, h: i32, parent: Handle, menu: Handle,
            instance: Handle, param: *mut c_void) -> Handle;
        fn DefWindowProcW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> LResult;
        fn DestroyWindow(hwnd: Handle) -> i32;
        fn ShowWindow(hwnd: Handle, cmd: i32) -> i32;
        fn IsWindowVisible(hwnd: Handle) -> i32;
        fn UpdateWindow(hwnd: Handle) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
        fn PeekMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32, remove: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> LResult;
        fn IsDialogMessageW(hwnd: Handle, msg: *mut Msg) -> i32;
        fn CreateAcceleratorTableW(entries: *const Accel, count: i32) -> Handle;
        fn TranslateAcceleratorW(hwnd: Handle, table: Handle, msg: *mut Msg) -> i32;
        fn DestroyAcceleratorTable(table: Handle) -> i32;
        fn PostQuitMessage(code: i32);
        fn SetTimer(hwnd: Handle, id: usize, delay_ms: u32, callback: Option<unsafe extern "system" fn(Handle, u32, usize, u32)>) -> usize;
        fn KillTimer(hwnd: Handle, id: usize) -> i32;
        fn SendMessageW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> LResult;
        fn GetClientRect(hwnd: Handle, rect: *mut Rect) -> i32;
        fn ScreenToClient(hwnd: Handle, point: *mut Point) -> i32;
        fn ClientToScreen(hwnd: Handle, point: *mut Point) -> i32;
        fn GetFocus() -> Handle;
        fn SetFocus(hwnd: Handle) -> Handle;
        fn GetKeyState(key: i32) -> i16;
        fn DrawFocusRect(dc: Handle, rect: *const Rect) -> i32;
        fn GetCapture() -> Handle;
        fn SetCapture(hwnd: Handle) -> Handle;
        fn ReleaseCapture() -> i32;
        fn GetDlgItem(hwnd: Handle, id: i32) -> Handle;
        fn IsWindowEnabled(hwnd: Handle) -> i32;
        fn MoveWindow(hwnd: Handle, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
        fn SetWindowTextW(hwnd: Handle, text: *const u16) -> i32;
        fn GetWindowTextW(hwnd: Handle, text: *mut u16, capacity: i32) -> i32;
        fn EnableWindow(hwnd: Handle, enabled: i32) -> i32;
        fn BeginPaint(hwnd: Handle, paint: *mut PaintStruct) -> Handle;
        fn EndPaint(hwnd: Handle, paint: *const PaintStruct) -> i32;
        fn InvalidateRect(hwnd: Handle, rect: *const Rect, erase: i32) -> i32;
    }

    const WM_TIMER: u32 = 0x0113;
    const SESSION_TIMER: usize = 1;
    const WORKER_NAVIGATION_TIMER: usize = 2;
    const SESSION_CHECKPOINT_MS: u32 = 400;
    const WM_CLOSE: u32 = 0x0010;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
    const WM_PAINT: u32 = 0x000f;
    const WM_MOUSEWHEEL: u32 = 0x020a;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_CAPTURECHANGED: u32 = 0x0215;
    const WM_GETMINMAXINFO: u32 = 0x0024;
    const WM_NOTIFY: u32 = 0x004e;
    const WM_COMMAND: u32 = 0x0111;
    const WM_SETFONT: u32 = 0x0030;
    const TCM_GETITEMCOUNT: u32 = 0x1304;
    const TCM_DELETEALLITEMS: u32 = 0x1309;
    const TCM_GETCURSEL: u32 = 0x130b;
    const TCM_SETCURSEL: u32 = 0x130c;
    const TCM_INSERTITEMW: u32 = 0x133e;
    const TCN_SELCHANGE: u32 = (-551_i32) as u32;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00cf_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const EM_SETLIMITTEXT: u32 = 0x00c5;
    const ADDRESS_LIMIT: usize = 127;
    const CONTENT_X: i32 = 20;
    const CONTENT_Y: i32 = 294;
    const GO: usize = 113;
    const TOGGLE_HISTORY: usize = 118;
    const CLEAR_HISTORY: usize = 119;
    const SET_GROUP: usize = 120;
    const CLEAR_GROUP: usize = 121;
    const GROUP_NAME: usize = 122;
    const NEW_PRIVATE: usize = 123;
    const TOGGLE_FAVORITE: usize = 114;
    const FAVORITE_BUTTONS: [(usize, LocalDestination, &str); 3] = [
        (115, LocalDestination::NewTab, "New tab"),
        (116, LocalDestination::Documents, "Documents"),
        (117, LocalDestination::About, "About"),
    ];
    const NEW: usize = 101;
    const CLOSE: usize = 102;
    const BACK: usize = 103;
    const FORWARD: usize = 104;
    const DOCS: usize = 105;
    const ABOUT: usize = 106;
    const REOPEN: usize = 107;
    const NEXT_TAB: usize = 108;
    const PREVIOUS_TAB: usize = 109;
    const CTRL_KEY: u8 = 0x01 | 0x08;
    const SHIFT_KEY: u8 = 0x04;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn last_error(context: &str) -> String {
        format!("{context}: {}", std::io::Error::last_os_error())
    }

    struct Window {
        model: DesktopModel,
        session_dirty: bool,
        local_document: Option<nimbo_core::dom::Document>,
        worker_surface: Option<local_page::WorkerView>,
        worker_fixture: Option<bool>,
        pending_worker: Option<PendingWorkerNavigation>,
        queued_scroll_y: Option<u32>,
        wheel_delta: i32,
        pressed_link: Option<(Point, LocalDestination)>,
        focused_link: Option<usize>,
        tab: Handle,
        buttons: [Handle; 7],
        group_name: Handle,
        set_group: Handle,
        clear_group: Handle,
        private_button: Handle,
        address: Handle,
        go: Handle,
        favorite_toggle: Handle,
        history_button: Handle,
        clear_history_button: Handle,
        history_visible: bool,
        favorite_buttons: [Handle; 3],
        page: Handle,
        status: Handle,
    }

    struct PendingWorkerNavigation {
        load: std::thread::JoinHandle<Result<local_page::WorkerView, String>>,
        scroll_y: Option<u32>,
        cancelled: bool,
    }

    thread_local! {
        static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    }

    // All handles belong to this UI thread. Child controls are destroyed with parent.
    unsafe fn child(parent: Handle, instance: Handle, class: &str, text: &str,
                    style: u32, id: usize) -> Result<Handle, String> {
        let handle = CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style, 0, 0, 0, 0, parent,
            id as Handle, instance, ptr::null_mut());
        if handle == 0 { return Err(last_error(class)); }
        SendMessageW(handle, WM_SETFONT, GetStockObject(17) as usize, 1);
        Ok(handle)
    }

    unsafe fn set_text(handle: Handle, text: &str) {
        SetWindowTextW(handle, wide(text).as_ptr());
    }

    unsafe fn layout(parent: Handle, state: &Window) {
        let mut rect = Rect::default();
        if GetClientRect(parent, &mut rect) == 0 { return; }
        let w = rect.right.max(0);
        let h = rect.bottom.max(0);
        MoveWindow(state.tab, 8, 8, (w - 16).max(0), 30, 1);
        for (i, button) in state.buttons.iter().enumerate() {
            MoveWindow(*button, 8 + i as i32 * 78, 46, 72, 29, 1);
        }
        MoveWindow(state.address, 8, 83, (w - 80).max(0), 25, 1);
        MoveWindow(state.go, (w - 66).max(8), 83, 58, 25, 1);
        MoveWindow(state.favorite_toggle, 8, 112, 130, 25, 1);
        for (index, control) in state.favorite_buttons.iter().enumerate() {
            MoveWindow(*control, 144 + index as i32 * 92, 112, 86, 25, 1);
        }
        MoveWindow(state.history_button, 420, 112, 120, 25, 1);
        MoveWindow(state.group_name, 8, 142, (w - 276).max(0), 25, 1);
        MoveWindow(state.set_group, (w - 260).max(8), 142, 78, 25, 1);
        MoveWindow(state.clear_group, (w - 180).max(8), 142, 76, 25, 1);
        MoveWindow(state.private_button, (w - 102).max(8), 142, 94, 25, 1);
        MoveWindow(state.clear_history_button, 20, 172, 148, 25, 1);
        let page_top = if state.history_visible { 204 } else { 184 };
        MoveWindow(state.page, 20, page_top, (w - 40).max(0),
            100.min((h - page_top - 38).max(0)), 1);
        MoveWindow(state.status, 8, (h - 27).max(0), (w - 16).max(0), 20, 1);
        InvalidateRect(parent, ptr::null(), 1);
    }

    fn bitmap_info(width: u32, height: u32) -> BitmapInfo {
        BitmapInfo {
            header: BitmapInfoHeader {
                size: size_of::<BitmapInfoHeader>() as u32,
                width: width as i32, height: -(height as i32),
                planes: 1, bit_count: 32, compression: 0, size_image: 0,
                x_ppm: 0, y_ppm: 0, clr_used: 0, clr_important: 0,
            },
            colors: [0],
        }
    }

    // A synchronous GDI copy from the bounded Rust-owned pixel buffer.
    unsafe fn present(dc: Handle, x: i32, y: i32, surface: &Surface) -> i32 {
        let w = surface.width() as i32;
        let h = surface.height() as i32;
        let info = bitmap_info(surface.width(), surface.height());
        StretchDIBits(dc, x, y, w, h, 0, 0, w, h,
            surface.pixels().as_ptr().cast(), &info, 0, 0x00cc0020)
    }

    unsafe fn paint_window(hwnd: Handle) {
        let mut paint: PaintStruct = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut paint);
        if dc != 0 {
            with_state(|state| {
                let mut rect = Rect::default();
                if !state.history_visible && GetClientRect(hwnd, &mut rect) != 0 {
                    let width = (rect.right - 40).clamp(0, 1920) as u32;
                    let height = (rect.bottom - 328).clamp(0, 1080) as u32;
                    if let Some(page) = state.model.active_page() {
                        if address(page) == LocalDestination::Documents.address() {
                            if let Some(view) = state.worker_surface.as_ref() {
                                present(dc, CONTENT_X, CONTENT_Y, &view.viewport.surface);
                                if GetFocus() == state.page {
                                    if let Some(index) = state.focused_link {
                                        for region in view.viewport.focus_regions(index) {
                                            let left = CONTENT_X + region.x;
                                            let top = CONTENT_Y + region.y;
                                            DrawFocusRect(dc, &Rect { left, top, right: left + region.width as i32,
                                                bottom: top + region.height as i32 });
                                        }
                                    }
                                }
                                return;
                            }
                        }
                        let surface = if let Some(doc) = lab_document(state, page) {
                            local_page::render(doc, width, height)
                        } else { fixture_scene(page, width, height) };
                        if let Ok(surface) = surface {
                            present(dc, CONTENT_X, CONTENT_Y, &surface);
                        }
                    }
                }
            });
            EndPaint(hwnd, &paint);
        }
    }

    unsafe fn refresh(state: &Window) -> Result<(), String> {
        // The control copies text during synchronous TCM_INSERTITEMW.
        if SendMessageW(state.tab, TCM_DELETEALLITEMS, 0, 0) == 0 {
            return Err("Could not clear tab control".into());
        }
        for (i, tab) in state.model.session().tabs().iter().enumerate() {
            let label = match tab.group() {
                Some(group) => format!("[{group}] {}", title(tab.page())),
                None => title(tab.page()).to_owned(),
            };
            let mut label = wide(&label);
            let mut item = TabItem {
                mask: 1, state: 0, state_mask: 0,
                text: label.as_mut_ptr(), text_max: 0, image: -1, param: 0,
            };
            if SendMessageW(state.tab, TCM_INSERTITEMW, i, &mut item as *mut _ as isize) < 0 {
                return Err("Could not insert native tab".into());
            }
        }
        if let Some(index) = state.model.selected_index() {
            SendMessageW(state.tab, TCM_SETCURSEL, index, 0);
        }
        if let Some(page) = state.model.active_page() {
            set_text(state.address, address(page));
            refresh_page(state);
        }
        let current = state.model.active_page().map(address).and_then(LocalDestination::from_address);
        let marked = current.is_some_and(|page| is_favorite(&state.model, page));
        EnableWindow(state.favorite_toggle, current.is_some() as i32);
        set_text(state.favorite_toggle, if marked { "Remove favorite" } else { "Add favorite" });
        for (index, (_, page, _)) in FAVORITE_BUTTONS.iter().enumerate() {
            EnableWindow(state.favorite_buttons[index], is_favorite(&state.model, *page) as i32);
        }
        set_text(state.group_name, state.model.active_group().unwrap_or_default());
        let grouped = state.model.active_group().is_some();
        if !grouped && GetFocus() == state.clear_group { SetFocus(state.group_name); }
        EnableWindow(state.clear_group, grouped as i32);
        refresh_history_controls(state);
        EnableWindow(state.buttons[6], state.model.can_reopen_tab() as i32);
        set_text(state.status, "OFFLINE | Ctrl+T/W: open/close | Ctrl+Shift+T: reopen | Ctrl+Tab: switch");
        Ok(())
    }

    unsafe fn refresh_history_controls(state: &Window) {
        let back = state.model.can_go_back();
        let forward = state.model.can_go_forward();
        let clear = state.history_visible && (back || forward);
        if !clear && GetFocus() == state.clear_history_button {
            SetFocus(state.history_button);
        }
        EnableWindow(state.buttons[2], back as i32);
        EnableWindow(state.buttons[3], forward as i32);
        EnableWindow(state.clear_history_button, clear as i32);
    }

    fn lab_document<'a>(state: &'a Window, page: &nimbo_core::Page) -> Option<&'a nimbo_core::dom::Document> {
        if address(page) == LocalDestination::Documents.address() { state.local_document.as_ref() } else { None }
    }

    unsafe fn refresh_page(state: &Window) {
        if state.history_visible {
            set_text(state.page, &state.model.history_preview());
        } else if let Some(page) = state.model.active_page() {
            if state.worker_surface.is_some() && address(page) == LocalDestination::Documents.address() {
                set_text(state.page, "Nimbo transport fixture (worker pixels)");
            } else if let Some(doc) = lab_document(state, page) {
                set_text(state.page, &doc.display_text());
            } else {
                set_text(state.page, &body(page));
            }
        }
    }

    fn is_favorite(model: &DesktopModel, page: LocalDestination) -> bool {
        model.favorites().any(|marked| marked.address() == page.address())
    }

    impl Window {
        fn apply(&mut self, command: Command) -> Result<(), nimbo_core::CoreError> {
            self.model.execute(command)?;
            self.session_dirty = true;
            Ok(())
        }
    }

    unsafe fn execute(state: &mut Window, command: Command) {
        state.pressed_link = None;
        state.focused_link = None;
        state.queued_scroll_y = None;
        state.wheel_delta = 0;
        if let Some(pending) = state.pending_worker.as_mut() {
            pending.cancelled = true;
        }
        if let Err(error) = state.apply(command) {
            set_text(state.status, &error.to_string());
        } else if let Err(error) = refresh(state) {
            set_text(state.status, &error);
        }
    }

    fn open_private_window() -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        std::process::Command::new(executable).arg("--private")
            .creation_flags(CREATE_NO_WINDOW).spawn()
            .map(|_| ()).map_err(|error| format!("Open private window: {error}"))
    }

    unsafe fn change_tab_group(state: &mut Window, clear: bool) {
        let mut buffer = [0u16; nimbo_core::MAX_GROUP_BYTES + 2];
        let name = if clear {
            None
        } else {
            let length = GetWindowTextW(state.group_name, buffer.as_mut_ptr(), buffer.len() as i32);
            if length <= 0 || length as usize >= buffer.len() - 1 {
                set_text(state.status, "Enter a group name of at most 48 UTF-8 bytes.");
                return;
            }
            let Ok(name) = String::from_utf16(&buffer[..length as usize]) else {
                set_text(state.status, "Invalid tab group name.");
                return;
            };
            Some(name)
        };
        match state.model.set_active_group(name.as_deref()) {
            Ok(()) => {
                state.session_dirty = true;
                if let Err(error) = refresh(state) { set_text(state.status, &error); }
            }
            Err(error) => set_text(state.status, &error.to_string()),
        }
    }

    unsafe fn read_address(control: Handle) -> Option<String> {
        let mut text = [0u16; ADDRESS_LIMIT + 1];
        let len = GetWindowTextW(control, text.as_mut_ptr(), text.len() as i32);
        // Reject a saturated buffer: SetWindowTextW is not subject to the edit limit.
        if len <= 0 || len as usize >= ADDRESS_LIMIT {
            return None;
        }
        String::from_utf16(&text[..len as usize]).ok()
    }

    unsafe fn dispatch_address_key(hwnd: Handle, msg: &Msg) -> bool {
        if msg.message != 0x0100 || msg.wparam != 0x0d { return false; }
        let mut consumed = false;
        with_state(|state| {
            if let Some(submit) = super::address_enter(state.address, msg.hwnd, msg.message,
                msg.wparam, msg.lparam) {
                consumed = true;
                if submit { submit_address(hwnd, state); }
            }
        });
        if consumed { InvalidateRect(hwnd, ptr::null(), 1); }
        consumed
    }

    unsafe fn submit_address(hwnd: Handle, state: &mut Window) {
        let input = read_address(state.address);
        if let Some(page) = input.as_deref().and_then(LocalDestination::from_address) {
            if matches!(page, LocalDestination::Documents) && state.worker_surface.is_none() {
                if let Some(isolated) = state.worker_fixture {
                    start_worker_navigation(hwnd, state, isolated, None);
                    return;
                }
            }
            execute(state, Command::Navigate(page));
        } else {
            if let Some(pending) = state.pending_worker.as_mut() {
                pending.cancelled = true;
            }
            state.queued_scroll_y = None;
            if let Some(page) = state.model.active_page() {
                set_text(state.address, address(page));
            }
            set_text(state.status, "Offline: only nimbo://newtab, nimbo://documents and nimbo://about.");
        }
    }

    unsafe fn start_worker_navigation(hwnd: Handle, state: &mut Window, isolated: bool, scroll_y: Option<u32>) {
        if let Some(pending) = state.pending_worker.as_ref() {
            if pending.cancelled {
                if scroll_y.is_none() {
                    if let Some(page) = state.model.active_page() {
                        set_text(state.address, address(page));
                    }
                }
                set_text(state.status, "The previous transport fixture is still closing.");
            }
            return;
        }
        if SetTimer(hwnd, WORKER_NAVIGATION_TIMER, 25, None) == 0 {
            let error = last_error("SetTimer worker navigation");
            if scroll_y.is_none() {
                if let Some(page) = state.model.active_page() {
                    set_text(state.address, address(page));
                }
            }
            set_text(state.status, &error);
            return;
        }
        let frame = state.worker_surface.as_ref().map(|view| view.frame.clone());
        match std::thread::Builder::new().spawn(move || {
            local_page::load_worker_view(isolated, scroll_y.unwrap_or(0), frame)
        }) {
            Ok(load) => {
                state.pending_worker = Some(PendingWorkerNavigation { load, scroll_y, cancelled: false });
                if scroll_y.is_none() { set_text(state.status, "Loading transport fixture…"); }
            }
            Err(error) => {
                KillTimer(hwnd, WORKER_NAVIGATION_TIMER);
                if scroll_y.is_none() {
                    if let Some(page) = state.model.active_page() {
                        set_text(state.address, address(page));
                    }
                }
                set_text(state.status, &format!("Start transport fixture: {error}"));
            }
        }
    }

    unsafe fn finish_worker_navigation(hwnd: Handle, state: &mut Window) {
        if !state.pending_worker.as_ref().is_some_and(|pending| pending.load.is_finished()) {
            return;
        }
        let Some(pending) = state.pending_worker.take() else { return };
        KillTimer(hwnd, WORKER_NAVIGATION_TIMER);
        let result = pending.load.join().unwrap_or_else(|_| Err("Transport fixture worker stopped".into()));
        if pending.cancelled { return; }
        if pending.scroll_y.is_none()
            && read_address(state.address).as_deref() != Some(LocalDestination::Documents.address()) {
            set_text(state.status, "Transport fixture cancelled.");
            return;
        }
        match result {
            Ok(view) => {
                if state.worker_surface.as_ref().is_some_and(|previous| previous.viewport.max_scroll_y != view.viewport.max_scroll_y) {
                    state.queued_scroll_y = None;
                    set_text(state.status, "Renderer returned inconsistent scroll bounds.");
                    return;
                }
                state.pressed_link = None;
                state.worker_surface = Some(view);
                if pending.scroll_y.is_none() {
                    execute(state, Command::Navigate(LocalDestination::Documents));
                }
            }
            Err(error) => {
                state.queued_scroll_y = None;
                if pending.scroll_y.is_none() {
                    if let Some(page) = state.model.active_page() {
                        set_text(state.address, address(page));
                    }
                }
                set_text(state.status, &error);
            }
        }
        InvalidateRect(hwnd, ptr::null(), 1);
        if let (Some(target), Some(view), Some(isolated)) =
            (state.queued_scroll_y.take(), state.worker_surface.as_ref(), state.worker_fixture)
        {
            if target != view.viewport.scroll_y {
                start_worker_navigation(hwnd, state, isolated, Some(target));
            }
        }
    }

    fn worker_is_visible(state: &Window) -> bool {
        !state.history_visible && state.worker_surface.is_some()
            && state.model.active_page().map(address) == Some(LocalDestination::Documents.address())
    }

    unsafe fn request_worker_scroll(hwnd: Handle, state: &mut Window, delta: i32) {
        let Some(view) = state.worker_surface.as_ref() else { return };
        let current = intended_worker_scroll(state, view.viewport.scroll_y);
        let target = current.saturating_add_signed(delta).min(view.viewport.max_scroll_y);
        scroll_worker_to(hwnd, state, target);
    }

    fn intended_worker_scroll(state: &Window, displayed_y: u32) -> u32 {
        let pending_y = state.pending_worker.as_ref().and_then(|pending| pending.scroll_y);
        state.queued_scroll_y.or(pending_y).unwrap_or(displayed_y)
    }

    unsafe fn scroll_worker_to(hwnd: Handle, state: &mut Window, target: u32) {
        let (Some(view), Some(isolated)) = (state.worker_surface.as_ref(), state.worker_fixture)
            else { return };
        if target == intended_worker_scroll(state, view.viewport.scroll_y) { return; }
        if let Some(pending) = state.pending_worker.as_ref() {
            if !pending.cancelled { state.queued_scroll_y = Some(target); }
        } else {
            start_worker_navigation(hwnd, state, isolated, Some(target));
        }
    }

    unsafe fn move_worker_link_focus(hwnd: Handle, state: &mut Window, backwards: bool) -> bool {
        let Some(view) = state.worker_surface.as_ref() else { return false };
        let links = view.viewport.keyboard_links();
        let index = match (state.focused_link, backwards) {
            (None, false) => Some(0),
            (None, true) => links.len().checked_sub(1),
            (Some(index), false) => index.checked_add(1),
            (Some(index), true) => index.checked_sub(1),
        };
        state.focused_link = index.filter(|index| *index < links.len());
        if let Some(index) = state.focused_link {
            let target = if view.viewport.focus_regions(index).next().is_some() {
                view.viewport.scroll_y
            } else {
                links[index].scroll_y
            };
            scroll_worker_to(hwnd, state, target);
        }
        InvalidateRect(hwnd, ptr::null(), 1);
        state.focused_link.is_some()
    }

    unsafe fn dispatch_worker_key(hwnd: Handle, msg: &Msg) -> bool {
        if msg.message != 0x0100 { return false; }
        let delta = match msg.wparam {
            0x21 => -(nimbo_core::raster::LAB_HEIGHT as i32),
            0x22 => nimbo_core::raster::LAB_HEIGHT as i32,
            0x23 => i32::MAX,
            0x24 => i32::MIN,
            0x26 => -16,
            0x28 => 16,
            _ => 0,
        };
        let mut handled = false;
        with_state(|state| {
            if msg.hwnd != state.page || !worker_is_visible(state) { return; }
            if msg.wparam == 0x09 {
                handled = move_worker_link_focus(hwnd, state, GetKeyState(0x10) < 0);
            } else if msg.wparam == 0x0d {
                if let (Some(index), Some(view)) = (state.focused_link, state.worker_surface.as_ref()) {
                    handled = true;
                    if msg.lparam & (1 << 30) == 0 && view.viewport.focus_regions(index).next().is_some() {
                        if let Some(link) = view.viewport.keyboard_links().get(index) {
                            let destination = link.destination;
                            execute(state, Command::Navigate(destination));
                            InvalidateRect(hwnd, ptr::null(), 1);
                        }
                    }
                }
            } else if delta != 0 {
                request_worker_scroll(hwnd, state, delta);
                handled = true;
            }
        });
        handled
    }

    fn worker_view_contains(point: &Point) -> bool {
        (CONTENT_X..CONTENT_X + nimbo_core::raster::LAB_WIDTH as i32).contains(&point.x)
            && (CONTENT_Y..CONTENT_Y + nimbo_core::raster::LAB_HEIGHT as i32).contains(&point.y)
    }

    fn message_point(parameter: isize) -> Point {
        Point { x: parameter as i16 as i32, y: (parameter >> 16) as i16 as i32 }
    }

    fn worker_link_at(state: &Window, point: &Point) -> Option<LocalDestination> {
        if !worker_is_visible(state) { return None; }
        state.worker_surface.as_ref()?.viewport.local_link_at(point.x - CONTENT_X, point.y - CONTENT_Y)
    }

    fn with_state(f: impl FnOnce(&mut Window)) {
        // Win32 may synchronously re-enter the callback while a control is updated.
        // Ignore nested notifications rather than panic across the FFI boundary.
        WINDOW.with(|slot| {
            if let Ok(mut borrow) = slot.try_borrow_mut() {
                if let Some(state) = borrow.as_mut() { f(state); }
            }
        });
    }

    unsafe extern "system" fn window_proc(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> LResult {
        match msg {
            WM_GETMINMAXINFO if lp != 0 => {
                let info = &mut *(lp as *mut MinMaxInfo);
                info.min_track = Point { x: 580, y: 388 };
                0
            }
            WM_SIZE => { with_state(|state| layout(hwnd, state)); 0 }
            WM_PAINT => { paint_window(hwnd); 0 }
            WM_LBUTTONDOWN => {
                let point = message_point(lp);
                let mut handled = false;
                with_state(|state| {
                    state.pressed_link = None;
                    if worker_view_contains(&point) && worker_is_visible(state) {
                        SetFocus(state.page);
                        state.focused_link = None;
                        InvalidateRect(hwnd, ptr::null(), 1);
                        handled = true;
                        if let Some(destination) = worker_link_at(state, &point) {
                            state.pressed_link = Some((point, destination));
                            SetCapture(hwnd);
                        }
                    }
                });
                if handled { 0 } else { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_LBUTTONUP => {
                let point = message_point(lp);
                let mut handled = false;
                with_state(|state| {
                    let pressed = state.pressed_link.take();
                    if GetCapture() == hwnd { ReleaseCapture(); }
                    let Some((start, destination)) = pressed else { return };
                    handled = true;
                    if start.x.abs_diff(point.x) <= 4 && start.y.abs_diff(point.y) <= 4
                        && worker_link_at(state, &point).is_some_and(|target| target.address() == destination.address())
                    {
                        execute(state, Command::Navigate(destination));
                        InvalidateRect(hwnd, ptr::null(), 1);
                    }
                });
                if handled { 0 } else { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_CAPTURECHANGED => {
                with_state(|state| state.pressed_link = None);
                DefWindowProcW(hwnd, msg, wp, lp)
            }
            WM_MOUSEWHEEL if wp & 0x0008 == 0 => {
                let mut point = message_point(lp);
                if ScreenToClient(hwnd, &mut point) == 0 || !worker_view_contains(&point) {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                let mut handled = false;
                with_state(|state| {
                    if !worker_is_visible(state) { return; }
                    handled = true;
                    state.wheel_delta += (wp >> 16) as i16 as i32;
                    let steps = state.wheel_delta / 120;
                    state.wheel_delta %= 120;
                    request_worker_scroll(hwnd, state, -steps * 24);
                });
                if handled { 0 } else { DefWindowProcW(hwnd, msg, wp, lp) }
            }
            WM_TIMER if wp == WORKER_NAVIGATION_TIMER => {
                with_state(|state| finish_worker_navigation(hwnd, state));
                0
            }
            WM_COMMAND => {
                let id = wp & 0xffff;
                let source = (wp >> 16) & 0xffff;
                if source != 0 && !(source == 1 && lp == 0 &&
                    matches!(id, NEW | CLOSE | REOPEN | NEXT_TAB | PREVIOUS_TAB | NEW_PRIVATE)) {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                if id == NEW_PRIVATE {
                    with_state(|state| {
                        if (source == 0 && lp == state.private_button) || (source == 1 && lp == 0) {
                            if let Err(error) = open_private_window() { set_text(state.status, &error); }
                        }
                    });
                    return 0;
                }
                if id == SET_GROUP || id == CLEAR_GROUP {
                    with_state(|state| {
                        let expected = if id == SET_GROUP { state.set_group } else { state.clear_group };
                        if source == 0 && lp == expected { change_tab_group(state, id == CLEAR_GROUP); }
                    });
                    InvalidateRect(hwnd, ptr::null(), 1);
                    return 0;
                }
                if id == GO {
                    with_state(|state| {
                        if source == 0 && lp == state.go {
                            submit_address(hwnd, state);
                        }
                    });
                    InvalidateRect(hwnd, ptr::null(), 1);
                    return 0;
                }
                if id == TOGGLE_HISTORY {
                    with_state(|state| {
                        if source == 0 && lp == state.history_button {
                            state.history_visible = !state.history_visible;
                            set_text(state.history_button, if state.history_visible { "Close history" } else { "History" });
                            refresh_history_controls(state);
                            ShowWindow(state.clear_history_button, if state.history_visible { 8 } else { 0 });
                            refresh_page(state);
                            layout(hwnd, state);
                        }
                    });
                    InvalidateRect(hwnd, ptr::null(), 1);
                    return 0;
                }
                if id == CLEAR_HISTORY {
                    with_state(|state| {
                        if source == 0 && lp == state.clear_history_button && state.history_visible &&
                            (state.model.can_go_back() || state.model.can_go_forward()) {
                            match state.apply(Command::ClearHistory) {
                                Ok(()) => {
                                    refresh_page(state);
                                    refresh_history_controls(state);
                                    set_text(state.status, "Tab history cleared. Current page kept.");
                                }
                                Err(error) => set_text(state.status, &error.to_string()),
                            }
                        }
                    });
                    return 0;
                }
                if id == TOGGLE_FAVORITE || FAVORITE_BUTTONS.iter().any(|(cmd, _, _)| *cmd == id) {
                    with_state(|state| {
                        if source != 0 { return; }
                        if id == TOGGLE_FAVORITE && lp == state.favorite_toggle {
                            if let Some(page) = state.model.active_page().map(address).and_then(LocalDestination::from_address) {
                                let cmd = if is_favorite(&state.model, page) {
                                    Command::Unmark(page)
                                } else {
                                    Command::MarkCurrent
                                };
                                execute(state, cmd);
                            }
                        } else if let Some((_, (_, page, _))) = FAVORITE_BUTTONS.iter().enumerate()
                            .find(|(i, (cmd, _, _))| *cmd == id && lp == state.favorite_buttons[*i]) {
                            execute(state, Command::OpenMark(*page));
                        }
                    });
                    InvalidateRect(hwnd, ptr::null(), 1);
                    return 0;
                }
                let cmd = match id {
                    NEW => Command::NewTab, CLOSE => Command::CloseTab,
                    BACK => Command::Back, FORWARD => Command::Forward,
                    DOCS => Command::Documents, ABOUT => Command::About,
                    REOPEN => Command::ReopenTab,
                    NEXT_TAB => Command::CycleTab { backwards: false },
                    PREVIOUS_TAB => Command::CycleTab { backwards: true },
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                };
                with_state(|state| execute(state, cmd));
                InvalidateRect(hwnd, ptr::null(), 1);
                0
            }
            WM_NOTIFY if lp != 0 => {
                // Pointer is valid for the duration of the synchronous OS notification.
                let notify = &*(lp as *const Notify);
                with_state(|state| {
                    if notify.from == state.tab && notify.code == TCN_SELCHANGE {
                        let index = SendMessageW(state.tab, TCM_GETCURSEL, 0, 0);
                        if index >= 0 { execute(state, Command::Select(index as usize)); }
                    }
                });
                InvalidateRect(hwnd, ptr::null(), 1);
                0
            }
            WM_DESTROY => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe fn create_controls(hwnd: Handle, instance: Handle, model: DesktopModel, local_document: Option<nimbo_core::dom::Document>, worker_fixture: Option<bool>) -> Result<Window, String> {
        let tab = child(hwnd, instance, "SysTabControl32", "", WS_TABSTOP, 100)?;
        let mut buttons = [0; 7];
        for (i, (id, label)) in [(NEW, "New +"), (CLOSE, "Close"), (BACK, "Back"),
                                  (FORWARD, "Forward"), (DOCS, "Documents"), (ABOUT, "About"), (REOPEN, "Reopen")]
            .into_iter().enumerate() {
            buttons[i] = child(hwnd, instance, "BUTTON", label, WS_TABSTOP, id)?;
        }
        let address = child(hwnd, instance, "EDIT", "", WS_BORDER | WS_TABSTOP, 110)?;
        SendMessageW(address, EM_SETLIMITTEXT, ADDRESS_LIMIT, 0);
        let go = child(hwnd, instance, "BUTTON", "Go", WS_TABSTOP, GO)?;
        let group_name = child(hwnd, instance, "EDIT", "", WS_TABSTOP | 0x0080, GROUP_NAME)?;
        SendMessageW(group_name, 0x00C5, nimbo_core::MAX_GROUP_BYTES + 1, 0); // EM_SETLIMITTEXT
        let set_group = child(hwnd, instance, "BUTTON", "Set group", WS_TABSTOP, SET_GROUP)?;
        let clear_group = child(hwnd, instance, "BUTTON", "Ungroup", WS_TABSTOP, CLEAR_GROUP)?;
        let private_button = child(hwnd, instance, "BUTTON", "New private", WS_TABSTOP, NEW_PRIVATE)?;
        let favorite_toggle = child(hwnd, instance, "BUTTON", "Add favorite", WS_TABSTOP, TOGGLE_FAVORITE)?;
        let mut favorite_buttons = [0; 3];
        for (index, (id, _, label)) in FAVORITE_BUTTONS.iter().enumerate() {
            favorite_buttons[index] = child(hwnd, instance, "BUTTON", label, WS_TABSTOP, *id)?;
        }
        let history_button = child(hwnd, instance, "BUTTON", "History", WS_TABSTOP, TOGGLE_HISTORY)?;
        let clear_history_button = child(hwnd, instance, "BUTTON", "Clear tab history", WS_TABSTOP, CLEAR_HISTORY)?;
        ShowWindow(clear_history_button, 0);
        EnableWindow(clear_history_button, 0);
        let page = child(hwnd, instance, "STATIC", "", if worker_fixture.is_some() { WS_TABSTOP } else { 0 }, 111)?;
        let status = child(hwnd, instance, "STATIC", "", 0, 112)?;
        Ok(Window { model, session_dirty: false, local_document, worker_surface: None, worker_fixture, pending_worker: None, queued_scroll_y: None, wheel_delta: 0, pressed_link: None, focused_link: None, tab, buttons, group_name, set_group, clear_group, private_button, address, go, favorite_toggle, favorite_buttons, history_button, clear_history_button, history_visible: false, page, status })
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    mod loopback_fixture {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/loopback_page.rs"));
    }

    #[cfg(all(test, target_arch = "x86_64"))]
    #[test]
    fn paints_loopback_page_with_window_presenter() {
        let surface = loopback_fixture::received_page_surface();
        // Sample actual ink, plus a nearby layout/background pixel.
        let ink = surface.pixels().iter().position(|p| *p == 0x00ff0000)
            .expect("page must contain red text");
        let x = (ink % surface.width() as usize) as i32;
        let y = (ink / surface.width() as usize) as i32;
        unsafe {
            let dc = CreateCompatibleDC(0);
            assert_ne!(dc, 0, "test GDI device context");
            let info = bitmap_info(surface.width(), surface.height());
            let mut bits = ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
            if bitmap == 0 {
                DeleteDC(dc);
                panic!("test GDI bitmap");
            }
            let old = SelectObject(dc, bitmap);
            if old == 0 || old == -1 {
                DeleteObject(bitmap);
                DeleteDC(dc);
                panic!("select test GDI bitmap");
            }
            let copied = present(dc, 0, 0, &surface);
            let back = GetPixel(dc, 0, 0);
            let card = GetPixel(dc, 4, 4);
            let glyph = GetPixel(dc, x, y);
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            assert!(copied > 0);
            assert_eq!(back, 0x00f9f5f1);
            assert_eq!(card, 0x00ffffff);
            assert_eq!(glyph, 0x000000ff);
        }
    }

    unsafe fn raster_smoke() -> Result<(), String> {
        let surface = fixture_scene(&nimbo_core::Page::NewTab, 320, 200)
            .map_err(|e| format!("Raster fixture: {e:?}"))?;
        let dc = CreateCompatibleDC(0);
        if dc == 0 { return Err(last_error("CreateCompatibleDC")); }
        let info = bitmap_info(320, 200);
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        if bitmap == 0 {
            DeleteDC(dc);
            return Err(last_error("CreateDIBSection"));
        }
        let old = SelectObject(dc, bitmap);
        if old == 0 || old == -1 {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return Err(last_error("SelectObject"));
        }
        let rows = present(dc, 0, 0, &surface);
        // COLORREF packs red in the low byte. Check accent and background.
        let accent = GetPixel(dc, 32, 32);
        let background = GetPixel(dc, 0, 0);
        let paragraph = GetPixel(dc, 36, 56);
        let glyph_gap = GetPixel(dc, 34, 32);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        if rows <= 0 || accent != 0x00eb6325 || background != 0x00f9f5f1 || paragraph != 0x00554133 || glyph_gap != 0x00ffffff {
            return Err(format!("Raster transfer mismatch: rows={rows}, accent={accent:#x}, background={background:#x}, paragraph={paragraph:#x}, gap={glyph_gap:#x}"));
        }
        println!("Nimbo CPU raster to Win32 DIB: passed");
        println!("Nimbo CSS layout to Win32 pixels: passed");
        println!("Nimbo bitmap glyphs to Win32 pixels: passed");
        Ok(())
    }

    // Verify actual Win32 pixel transfer using the independent worker's surface.
    unsafe fn worker_pixel_smoke(surface: &Surface) -> Result<(), String> {
        let (x, accent_x, y) = surface.pixels().chunks_exact(surface.width() as usize)
            .enumerate().find_map(|(y, row)| {
                let ink = row.iter().position(|p| *p == 0xff0000)?;
                let accent = row.iter().position(|p| *p == 0x00ff00)?;
                (ink >= 2 && y >= 2 && accent > ink).then_some((ink as i32, accent as i32, y as i32))
            }).ok_or("Worker outline text did not share the native line")?;
        let flex_row = surface.pixels().chunks_exact(surface.width() as usize)
            .position(|row| row[0] == 0xed8000 && row[16] == 0x7733dd)
            .ok_or("Worker flex items did not retain the expected row and gap")? as i32;
        let centered_row = surface.pixels().chunks_exact(surface.width() as usize)
            .position(|row| row[107] != 0x6655aa && row[108] == 0x6655aa
                && row[147] == 0x6655aa && row[148] != 0x6655aa)
            .ok_or("Worker block did not center at its maximum width")? as i32;
        let dc = CreateCompatibleDC(0);
        if dc == 0 { return Err(last_error("Worker CreateCompatibleDC")); }
        let info = bitmap_info(surface.width(), surface.height());
        let mut bits = ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        if bitmap == 0 {
            DeleteDC(dc);
            return Err(last_error("Worker CreateDIBSection"));
        }
        let old = SelectObject(dc, bitmap);
        if old == 0 || old == -1 {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return Err(last_error("Worker SelectObject"));
        }
        let copied = present(dc, 0, 0, surface);
        let glyph = GetPixel(dc, x, y);
        let accent = GetPixel(dc, accent_x, y);
        let flex_left = GetPixel(dc, 0, flex_row);
        let flex_right = GetPixel(dc, 16, flex_row);
        let centered = GetPixel(dc, 108, centered_row);
        let outside_center = GetPixel(dc, 107, centered_row);
        let image_opaque = GetPixel(dc, 2, 2);
        let image_blended = GetPixel(dc, 6, 2);
        let background = GetPixel(dc, 0, 0);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        if copied <= 0 || glyph != 0x000000ff || accent != 0x0000ff00 || background != 0x00ffff00
            || image_opaque != 0x00ff00ff || image_blended != 0x007f7f00
            || flex_left != 0x000080ed || flex_right != 0x00dd3377
            || centered != 0x00aa5566 || outside_center == 0x00aa5566 {
            return Err("Independent renderer Win32 pixel transfer mismatch".into());
        }
        println!("Nimbo independent renderer to Win32 DIB: passed");
        Ok(())
    }

    unsafe fn wait_for_worker_navigation(hwnd: Handle) -> Result<(), String> {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        while WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.pending_worker.is_some())) {
            if start.elapsed() >= Duration::from_secs(35) {
                return Err("Transport fixture did not finish during native smoke".into());
            }
            let mut message: Msg = std::mem::zeroed();
            if PeekMessageW(&mut message, hwnd, WM_TIMER, WM_TIMER, 1) != 0 {
                DispatchMessageW(&message);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        Ok(())
    }

    unsafe fn worker_scroll_smoke(hwnd: Handle) -> Result<(), String> {
        let location = |expected: Option<u32>| WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let view = &borrow.as_ref().and_then(|state| state.worker_surface.as_ref())
                .ok_or("Missing viewport during scroll smoke")?.viewport;
            let offset = expected.unwrap_or(view.max_scroll_y);
            if view.scroll_y != offset || view.max_scroll_y <= 24 {
                return Err("Unexpected scroll offset in Win32 viewport");
            }
            if expected.is_none() && view.surface.pixels().last() != Some(&0x117744) {
                return Err("Win32 viewport did not reach the fixture's bottom band");
            }
            Ok(())
        });
        let mut point = Point { x: 30, y: 300 };
        if ClientToScreen(hwnd, &mut point) == 0 { return Err(last_error("ClientToScreen")); }
        let wheel_point = i32::from(point.x as u16) | (i32::from(point.y as u16) << 16);
        let half_step = usize::from(-60_i16 as u16) << 16;
        SendMessageW(hwnd, WM_MOUSEWHEEL, half_step, wheel_point as isize);
        location(Some(0))?;
        SendMessageW(hwnd, WM_MOUSEWHEEL, half_step, wheel_point as isize);
        wait_for_worker_navigation(hwnd)?;
        location(Some(24))?;

        let page = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.page))
            .ok_or("Missing page control")?;
        let mut key = Msg { hwnd: page, message: 0x0100, wparam: 0x28, ..Msg::default() };
        if !dispatch_worker_key(hwnd, &key) { return Err("Native Down key did not scroll".into()); }
        key.wparam = 0x23;
        if !dispatch_worker_key(hwnd, &key) { return Err("Native End key did not scroll".into()); }
        wait_for_worker_navigation(hwnd)?;
        location(None)?;
        key.wparam = 0x24;
        if !dispatch_worker_key(hwnd, &key) { return Err("Native Home key did not scroll".into()); }
        wait_for_worker_navigation(hwnd)?;
        location(Some(0))?;
        println!("Nimbo Win32 wheel and keyboard fixture scroll: passed");
        Ok(())
    }

    unsafe fn smoke(hwnd: Handle) -> Result<(), String> {
        raster_smoke()?;
        // Exercise the real parent callback and actual native child controls.
        for id in [DOCS, NEW, ABOUT, BACK, FORWARD, CLOSE] {
            SendMessageW(hwnd, WM_COMMAND, id, 0);
        }
        WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let s = borrow.as_ref().ok_or("Missing native state")?;
            let count = SendMessageW(s.tab, TCM_GETITEMCOUNT, 0, 0);
            let mut text = [0u16; 128];
            let len = GetWindowTextW(s.address, text.as_mut_ptr(), text.len() as i32);
            if count != 1 || s.model.session().tabs().len() != 1 ||
                s.model.active_page().map(address) != Some("nimbo://documents") ||
                String::from_utf16_lossy(&text[..len.max(0) as usize]) != "nimbo://documents" {
                return Err("Native command smoke check failed".into());
            }
            let mut page_text = [0u16; 512];
            let len = GetWindowTextW(s.page, page_text.as_mut_ptr(), page_text.len() as i32);
            let marker = s.local_document.as_ref().and_then(|doc| doc.simple_text("status").ok())
                .unwrap_or("Synthetic local page.");
            if !String::from_utf16_lossy(&page_text[..len.max(0) as usize]).contains(marker) {
                return Err("Native document text projection failed".into());
            }
            println!("Nimbo DOM to native text: passed");
            Ok::<(), String>(())
        })?;
        SendMessageW(hwnd, WM_COMMAND, REOPEN, 0);
        WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let s = borrow.as_ref().ok_or("Missing native state")?;
            let count = SendMessageW(s.tab, TCM_GETITEMCOUNT, 0, 0);
            let mut text = [0u16; 128];
            let len = GetWindowTextW(s.address, text.as_mut_ptr(), text.len() as i32);
            if count != 2 || s.model.can_reopen_tab() ||
                String::from_utf16_lossy(&text[..len.max(0) as usize]) != "nimbo://about" {
                return Err("Native reopen command smoke check failed".into());
            }
            println!("Nimbo last closed tab restored: passed");
            Ok::<(), String>(())
        })?;
        let (field, button, active) = WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let state = borrow.as_ref().ok_or("Missing native state")?;
            Ok::<_, String>((state.address, state.go, state.model.session().active()))
        })?;
        let check_address = |expected: &str| WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let state = borrow.as_ref().ok_or("Missing native state")?;
            if state.model.session().active() != active ||
                state.model.session().tabs().len() != 2 ||
                state.model.active_page().map(address) != Some(expected) ||
                read_address(field).as_deref() != Some(expected) {
                return Err(format!("Native address smoke expected {expected}"));
            }
            Ok::<(), String>(())
        });
        let fixture_enabled = WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.worker_fixture.is_some()));
        if fixture_enabled {
            set_text(field, "nimbo://documents");
            SendMessageW(hwnd, WM_COMMAND, GO, button);
            if !WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.pending_worker.is_some())) {
                return Err("Transport fixture did not start from the address command".into());
            }
            SendMessageW(hwnd, WM_COMMAND, ABOUT, 0);
            wait_for_worker_navigation(hwnd)?;
            check_address("nimbo://about")?;
            if WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|state| state.worker_surface.is_some())) {
                return Err("Cancelled transport fixture applied pixels".into());
            }
            println!("Nimbo superseded Win32 fixture discarded its result: passed");
        }
        for _ in 0..2 {
            set_text(field, "nimbo://documents");
            SendMessageW(hwnd, WM_COMMAND, GO, button);
            wait_for_worker_navigation(hwnd)?;
            check_address("nimbo://documents")?;
        }
        if fixture_enabled {
            WINDOW.with(|slot| {
                let borrow = slot.borrow();
                let state = borrow.as_ref().ok_or("Missing native state")?;
                let surface = &state.worker_surface.as_ref().ok_or("Missing worker pixels")?.viewport.surface;
                if !surface.pixels().contains(&0xff0000) || state.local_document.is_some() {
                    return Err("Separate renderer pixel evidence missing".into());
                }
                worker_pixel_smoke(surface)
            })?;
            worker_scroll_smoke(hwnd)?;
            check_address("nimbo://documents")?;
        }
        let check_lab_marker = |visible: bool| WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let state = borrow.as_ref().ok_or("Missing native state")?;
            let marker = if state.worker_surface.is_some() { Some("Nimbo transport fixture (worker pixels)") }
                else { state.local_document.as_ref().map(|doc| doc.simple_text("status")).transpose().map_err(|e| format!("Fixture marker: {e:?}"))? };
            if let Some(marker) = marker {
                let mut text = [0u16; 512];
                let len = GetWindowTextW(state.page, text.as_mut_ptr(), text.len() as i32);
                if String::from_utf16_lossy(&text[..len.max(0) as usize]).contains(marker) != visible {
                    return Err("Native local HTTP page marker mismatch".into());
                }
            }
            Ok::<(), String>(())
        });
        check_lab_marker(true)?;
        let oversized = format!("nimbo://about{}", "x".repeat(ADDRESS_LIMIT));
        for rejected in ["https://example.invalid", "nimbo://about?x=1", &oversized] {
            set_text(field, rejected);
            SendMessageW(hwnd, WM_COMMAND, GO, button);
            check_address("nimbo://documents")?;
        }
        SendMessageW(hwnd, WM_COMMAND, BACK, 0);
        check_address("nimbo://about")?;
        check_lab_marker(false)?;
        set_text(field, "nimbo://documents");
        let mut key = Msg { hwnd: button, message: 0x0100, wparam: 0x0d, ..Msg::default() };
        if dispatch_address_key(hwnd, &key) {
            return Err("Enter was intercepted outside the address field".into());
        }
        key.hwnd = field;
        key.lparam = 1 << 30;
        if !dispatch_address_key(hwnd, &key) || read_address(field).as_deref() != Some("nimbo://documents") {
            return Err("Address Enter repeat was not consumed".into());
        }
        let after_repeat = WINDOW.with(|slot| {
            slot.borrow().as_ref().and_then(|s| s.model.active_page().map(address))
                == Some("nimbo://about")
        });
        if !after_repeat { return Err("Address Enter repeat changed navigation".into()); }
        key.lparam = 0;
        if !dispatch_address_key(hwnd, &key) {
            return Err("Address Enter was not routed".into());
        }
        check_address("nimbo://documents")?;
        set_text(field, "https://example.invalid");
        if !dispatch_address_key(hwnd, &key) {
            return Err("Invalid address Enter was not routed".into());
        }
        check_address("nimbo://documents")?;
        println!("Nimbo native address command: passed");
        let (toggle, documents) = WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let state = borrow.as_ref().ok_or("Missing native state")?;
            Ok::<_, String>((state.favorite_toggle, state.favorite_buttons[1]))
        })?;
        let has_documents = || WINDOW.with(|slot| slot.borrow().as_ref()
            .is_some_and(|s| is_favorite(&s.model, LocalDestination::Documents)));
        set_text(field, "nimbo://newtab");
        SendMessageW(hwnd, WM_COMMAND, TOGGLE_FAVORITE, toggle);
        if !has_documents() { return Err("Native favorite was not added".into()); }
        SendMessageW(hwnd, WM_COMMAND, ABOUT, 0);
        SendMessageW(hwnd, WM_COMMAND, 116, documents);
        check_address("nimbo://documents")?;
        SendMessageW(hwnd, WM_COMMAND, BACK, 0);
        check_address("nimbo://about")?;
        SendMessageW(hwnd, WM_COMMAND, 116, documents);
        SendMessageW(hwnd, WM_COMMAND, TOGGLE_FAVORITE, toggle);
        if has_documents() { return Err("Native favorite was not removed".into()); }
        SendMessageW(hwnd, WM_COMMAND, ABOUT, 0);
        SendMessageW(hwnd, WM_COMMAND, 116, documents);
        check_address("nimbo://about")?;
        println!("Nimbo native session favorites: passed");
        let (history, page) = WINDOW.with(|slot| {
            let borrow = slot.borrow();
            let state = borrow.as_ref().ok_or("Missing native state")?;
            Ok::<_, String>((state.history_button, state.page))
        })?;
        let native_page = || {
            let mut text = [0u16; 512];
            let len = GetWindowTextW(page, text.as_mut_ptr(), text.len() as i32);
            String::from_utf16_lossy(&text[..len.max(0) as usize])
        };
        SendMessageW(hwnd, WM_COMMAND, TOGGLE_HISTORY, history);
        if !native_page().contains("> nimbo://about") {
            return Err("Native history did not show current About".into());
        }
        SendMessageW(hwnd, WM_COMMAND, NEW, 0);
        if native_page() != "Tab history | 1/1\r\n> nimbo://newtab" {
            return Err("Native history did not switch to the new tab".into());
        }
        SendMessageW(hwnd, WM_COMMAND, CLOSE, 0);
        check_address("nimbo://about")?;
        if !native_page().contains("> nimbo://about") {
            return Err("Native history did not return to the previous tab".into());
        }
        SendMessageW(hwnd, WM_COMMAND, DOCS, 0);
        SendMessageW(hwnd, WM_COMMAND, BACK, 0);
        if !native_page().contains("> nimbo://about") || !native_page().contains("  nimbo://documents") {
            return Err("Missing native history fixture before clearing".into());
        }
        let clear = GetDlgItem(hwnd, CLEAR_HISTORY as i32);
        if clear == 0 || IsWindowEnabled(clear) == 0 {
            return Err("Native clear-history button missing or disabled".into());
        }
        let edit = WINDOW.with(|slot| slot.borrow().as_ref().map(|state| state.address))
            .ok_or("Missing address control")?;
        set_text(edit, "nimbo://documents");
        let before = native_page();
        SendMessageW(hwnd, WM_COMMAND, CLEAR_HISTORY, history);
        if native_page() != before {
            return Err("Wrong control cleared native history".into());
        }
        SendMessageW(hwnd, WM_COMMAND, CLEAR_HISTORY, clear);
        if native_page() != "Tab history | 1/1\r\n> nimbo://about" ||
            IsWindowEnabled(clear) != 0 {
            return Err("Native clear-history did not keep only the current page".into());
        }
        if read_address(edit).as_deref() != Some("nimbo://documents") {
            return Err("Native clear-history changed the unsubmitted address".into());
        }
        SendMessageW(hwnd, WM_COMMAND, TOGGLE_HISTORY, history);
        if !native_page().starts_with("About Nimbo") {
            return Err("Native history did not restore page text".into());
        }
        println!("Nimbo native history preview: passed");
        if fixture_enabled {
            SendMessageW(hwnd, WM_COMMAND, DOCS, 0);
            check_address("nimbo://documents")?;
            let end = Msg { hwnd: page, message: 0x0100, wparam: 0x23, ..Msg::default() };
            if !dispatch_worker_key(hwnd, &end) {
                return Err("Native link could not be reached by scrolling".into());
            }
            wait_for_worker_navigation(hwnd)?;
            let link = WINDOW.with(|slot| {
                let borrow = slot.borrow();
                let view = &borrow.as_ref()?.worker_surface.as_ref()?.viewport;
                (0..view.surface.height() as i32).find_map(|y| {
                    (0..view.surface.width() as i32).find_map(|x| {
                        matches!(view.local_link_at(x, y), Some(LocalDestination::About))
                            .then_some((((y + CONTENT_Y) << 16) | (x + CONTENT_X)) as isize)
                    })
                })
            }).ok_or("Missing link to About in the scrolled viewport")?;
            SendMessageW(hwnd, WM_LBUTTONDOWN, 0, link);
            check_address("nimbo://documents")?;
            SendMessageW(hwnd, WM_LBUTTONUP, 0, 0);
            check_address("nimbo://documents")?;
            SendMessageW(hwnd, WM_LBUTTONDOWN, 0, link);
            SendMessageW(hwnd, WM_LBUTTONUP, 0, link);
            check_address("nimbo://about")?;
            SendMessageW(hwnd, WM_COMMAND, BACK, 0);
            check_address("nimbo://documents")?;
            println!("Nimbo Win32 viewport local link and history: passed");

            let mut key = Msg { wparam: 0x24, ..end };
            SetFocus(page);
            if !dispatch_worker_key(hwnd, &key) { return Err("Native Home key did not reset the viewport".into()); }
            wait_for_worker_navigation(hwnd)?;
            key.wparam = 0x09;
            if !dispatch_worker_key(hwnd, &key) { return Err("Tab did not select the offscreen link".into()); }
            key.wparam = 0x0d;
            if !dispatch_worker_key(hwnd, &key) { return Err("Enter was not held for the pending focus".into()); }
            check_address("nimbo://documents")?;
            wait_for_worker_navigation(hwnd)?;
            let focused = WINDOW.with(|slot| {
                let borrow = slot.borrow();
                let state = borrow.as_ref()?;
                let index = state.focused_link?;
                let region = state.worker_surface.as_ref()?.viewport.focus_regions(index).next();
                region
            });
            if focused.is_none() { return Err("Keyboard focus did not become visible".into()); }
            key.wparam = 0x09;
            if dispatch_worker_key(hwnd, &key) {
                return Err("Tab at the last link did not return control to native traversal".into());
            }
            if !dispatch_worker_key(hwnd, &key) { return Err("Could not refocus the link".into()); }
            key.wparam = 0x0d;
            key.lparam = 1 << 30;
            dispatch_worker_key(hwnd, &key);
            check_address("nimbo://documents")?;
            key.lparam = 0;
            if !dispatch_worker_key(hwnd, &key) { return Err("Enter did not open the focused link".into()); }
            check_address("nimbo://about")?;
            println!("Nimbo Win32 keyboard link focus and activation: passed");
        }
        Ok(())
    }

    fn save_session(file: &mut SessionFile) -> Result<(), String> {
        WINDOW.with(|slot| {
            let state = slot.borrow();
            file.save(&state.as_ref().ok_or("Missing desktop state")?.model)
        })
    }

    fn take_session_dirty() -> bool {
        WINDOW.with(|slot| slot.borrow_mut().as_mut()
            .is_some_and(|state| std::mem::take(&mut state.session_dirty)))
    }

    unsafe fn checkpoint_session(file: &mut SessionFile) -> bool {
        match save_session(file) {
            Ok(()) => true,
            Err(error) => {
                with_state(|state| set_text(state.status, &format!("Session checkpoint: {error}")));
                false
            }
        }
    }

    unsafe fn prepare_session_smoke(hwnd: Handle, file: &SessionFile) -> Result<bool, String> {
        if file.has_snapshot() {
            WINDOW.with(|slot| {
                let state = slot.borrow();
                let state = state.as_ref().ok_or("Missing restored desktop state")?;
                let model = &state.model;
                if model.session().tabs().len() != 2 || model.selected_index() != Some(0)
                    || !model.can_go_back() || !model.can_go_forward()
                    || model.active_group() != Some("Pesquisa")
                    || read_address(state.group_name).as_deref() != Some("Pesquisa")
                    || model.favorites().next().map(LocalDestination::address) != Some("nimbo://documents")
                    || read_address(state.address).as_deref() != Some("nimbo://documents")
                {
                    return Err("Restored native session did not match saved state".into());
                }
                Ok::<(), String>(())
            })?;
            Ok(true)
        } else {
            SendMessageW(hwnd, WM_COMMAND, DOCS, 0);
            let favorite = WINDOW.with(|slot| {
                slot.borrow().as_ref().map(|state| state.favorite_toggle).ok_or("Missing favorite control")
            })?;
            SendMessageW(hwnd, WM_COMMAND, TOGGLE_FAVORITE, favorite);
            for command in [ABOUT, BACK, NEW] {
                SendMessageW(hwnd, WM_COMMAND, command, 0);
            }
            WINDOW.with(|slot| {
                let mut state = slot.borrow_mut();
                let state = state.as_mut().ok_or("Missing native state")?;
                state.apply(Command::Select(0)).map_err(|error| error.to_string())?;
                refresh(state)
            })?;
            let (group_name, set_group, clear_group) = WINDOW.with(|slot| {
                let state = slot.borrow();
                let state = state.as_ref().ok_or("Missing group controls")?;
                Ok::<_, String>((state.group_name, state.set_group, state.clear_group))
            })?;
            set_text(group_name, "Pesquisa");
            SendMessageW(hwnd, WM_COMMAND, SET_GROUP, set_group);
            SendMessageW(hwnd, WM_COMMAND, CLEAR_GROUP, clear_group);
            WINDOW.with(|slot| {
                let state = slot.borrow();
                if state.as_ref().and_then(|state| state.model.active_group()).is_some() {
                    Err("Native Ungroup control did not clear the active tab".to_owned())
                } else { Ok(()) }
            })?;
            set_text(group_name, "Pesquisa");
            SendMessageW(hwnd, WM_COMMAND, SET_GROUP, set_group);
            Ok(false)
        }
    }

    pub fn run(smoke_only: bool, local_page_lab: bool, transport_fixture: bool, isolated: bool,
        session_path: Option<&std::path::Path>, session_smoke: SessionSmoke, identity: WindowIdentity<'_>,
    ) -> Result<(), String> {
        let (mut session_file, model) = if let Some(path) = session_path {
            let (file, model) = SessionFile::open(path)?;
            (Some(file), model)
        } else {
            (None, DesktopModel::new().map_err(|error| error.to_string())?)
        };
        let local_document = if local_page_lab { Some(local_page::load()?) } else { None };
        let worker_fixture = transport_fixture.then_some(isolated);
        // All FFI is in this module. No external input or untrusted page content.
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            if instance == 0 { return Err(last_error("GetModuleHandleW")); }
            let init = InitControls { size: size_of::<InitControls>() as u32, classes: 8 };
            if InitCommonControlsEx(&init) == 0 { return Err(last_error("InitCommonControlsEx")); }
            let class_name = wide("NimboOfflineLaboratory");
            let class = WndClass {
                style: 0, proc: Some(window_proc), cls_extra: 0, wnd_extra: 0,
                instance, icon: 0, cursor: LoadCursorW(0, 32512usize as *const u16),
                background: 6, menu: ptr::null(), class: class_name.as_ptr(),
            };
            if RegisterClassW(&class) == 0 { return Err(last_error("RegisterClassW")); }
            let hwnd = CreateWindowExW(0, class_name.as_ptr(), wide(&identity.title()).as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, i32::MIN, i32::MIN, 900, 580,
                0, 0, instance, ptr::null_mut());
            if hwnd == 0 { return Err(last_error("CreateWindowExW")); }
            let state = match create_controls(hwnd, instance, model, local_document, worker_fixture) {
                Ok(s) => s,
                Err(e) => { DestroyWindow(hwnd); return Err(e); }
            };
            layout(hwnd, &state);
            if let Err(e) = refresh(&state) { DestroyWindow(hwnd); return Err(e); }
            WINDOW.with(|slot| *slot.borrow_mut() = Some(state));
            let session_smoke_result = if session_smoke != SessionSmoke::Disabled {
                let file = session_file.as_ref().ok_or("Missing session file")?;
                if session_smoke == SessionSmoke::Checkpoint && file.has_snapshot() {
                    DestroyWindow(hwnd);
                    return Err("Checkpoint smoke requires a new session file".into());
                }
                match prepare_session_smoke(hwnd, file) {
                    Ok(restored) => Some(restored),
                    Err(error) => { DestroyWindow(hwnd); return Err(error); }
                }
            } else { None };
            if smoke_only {
                let private = matches!(identity, WindowIdentity::Private);
                if private && (session_file.is_some()
                    || read_address(hwnd).as_deref() != Some("Nimbo - private window (offline)")
                    || !WINDOW.with(|slot| slot.borrow().as_ref().is_some_and(|state| {
                        state.model.session().tabs().len() == 1
                            && state.model.favorites().next().is_none()
                            && read_address(state.address).as_deref() == Some("nimbo://newtab")
                    })))
                {
                    DestroyWindow(hwnd);
                    return Err("Private window inherited session state".into());
                }
                if local_page_lab || transport_fixture {
                    ShowWindow(hwnd, 5);
                    UpdateWindow(hwnd);
                    if IsWindowVisible(hwnd) == 0 {
                        DestroyWindow(hwnd);
                        return Err("Local HTTP smoke requires a visible own window".into());
                    }
                }
                let result = smoke(hwnd);
                DestroyWindow(hwnd);
                if result.is_ok() {
                    println!("Nimbo native Windows smoke: passed");
                    if private { println!("Nimbo Win32 private window starts fresh: passed"); }
                    if local_page_lab { println!("Nimbo local HTTP page via Win32 address: passed"); }
                    if transport_fixture { println!("Nimbo transport fixture via Win32 address: passed");
                        println!("Nimbo separate renderer pixels in native state: passed");
                        if isolated { println!("Nimbo AppContainer renderer to Win32 DIB: passed"); }
                    }
                }
                return result;
            }
            let keys = [
                Accel { flags: CTRL_KEY, key: b'T' as u16, command: NEW as u16 },
                Accel { flags: CTRL_KEY, key: b'W' as u16, command: CLOSE as u16 },
                Accel { flags: CTRL_KEY | SHIFT_KEY, key: b'T' as u16, command: REOPEN as u16 },
                Accel { flags: CTRL_KEY | SHIFT_KEY, key: b'N' as u16, command: NEW_PRIVATE as u16 },
                Accel { flags: CTRL_KEY, key: 9, command: NEXT_TAB as u16 },
                Accel { flags: CTRL_KEY | SHIFT_KEY, key: 9, command: PREVIOUS_TAB as u16 },
            ];
            let shortcuts = CreateAcceleratorTableW(keys.as_ptr(), keys.len() as i32);
            if shortcuts == 0 {
                let error = last_error("CreateAcceleratorTableW");
                DestroyWindow(hwnd);
                return Err(error);
            }
            if session_smoke == SessionSmoke::Restart {
                SendMessageW(hwnd, WM_CLOSE, 0, 0);
            } else {
                ShowWindow(hwnd, 5);
                UpdateWindow(hwnd);
            }
            // Production windows arm on the first change. The checkpoint test
            // has already sent its synthetic native commands before the loop.
            let mut checkpoint_armed = false;
            if session_smoke == SessionSmoke::Checkpoint {
                checkpoint_armed = SetTimer(hwnd, SESSION_TIMER, SESSION_CHECKPOINT_MS, None) != 0;
                if !checkpoint_armed {
                    DestroyAcceleratorTable(shortcuts);
                    DestroyWindow(hwnd);
                    return Err(last_error("SetTimer session checkpoint"));
                }
            }
            let mut msg = Msg::default();
            let result = loop {
                match GetMessageW(&mut msg, 0, 0, 0) {
                    -1 => break Err(last_error("GetMessageW")),
                    0 => break Ok(()),
                    _ => {
                        if msg.message == WM_TIMER && msg.hwnd == hwnd && msg.wparam == SESSION_TIMER {
                            if checkpoint_armed {
                                KillTimer(hwnd, SESSION_TIMER);
                                checkpoint_armed = false;
                                take_session_dirty();
                                if let Some(file) = session_file.as_mut() {
                                    let saved = checkpoint_session(file);
                                    if session_smoke == SessionSmoke::Checkpoint {
                                        if !saved { break Err("Checkpoint smoke could not save the session".into()); }
                                        println!("Nimbo Win32 session checkpoint: passed");
                                    }
                                }
                            }
                            continue;
                        }
                        if !dispatch_address_key(hwnd, &msg) && !dispatch_worker_key(hwnd, &msg) &&
                            TranslateAcceleratorW(hwnd, shortcuts, &mut msg) == 0 &&
                            IsDialogMessageW(hwnd, &mut msg) == 0 {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                        if let Some(file) = session_file.as_mut() {
                            if !checkpoint_armed && take_session_dirty() {
                                checkpoint_armed = SetTimer(hwnd, SESSION_TIMER, SESSION_CHECKPOINT_MS, None) != 0;
                                if !checkpoint_armed { checkpoint_session(file); }
                            }
                        }
                    }
                }
            };
            DestroyAcceleratorTable(shortcuts);
            if result.is_err() { DestroyWindow(hwnd); }
            if result.is_ok() {
                if let Some(file) = session_file.as_mut() { save_session(file)?; }
                if let Some(restored) = session_smoke_result {
                    println!("Nimbo Win32 session {}: passed", if restored { "restored" } else { "saved" });
                }
            }
            result
        }
    }
}

#[cfg(test)]
mod address_key_tests {
    use super::address_enter;

    #[test]
    fn only_the_address_consumes_enter_and_only_first_press_submits() {
        assert_eq!(address_enter(11, 11, 0x0100, 0x0d, 0), Some(true));
        assert_eq!(address_enter(11, 11, 0x0100, 0x0d, 1 << 30), Some(false));
        assert_eq!(address_enter(11, 12, 0x0100, 0x0d, 0), None);
        assert_eq!(address_enter(0, 0, 0x0100, 0x0d, 0), None);
        assert_eq!(address_enter(11, 11, 0x0101, 0x0d, 0), None);
        assert_eq!(address_enter(11, 11, 0x0100, 0x09, 0), None);
    }
}

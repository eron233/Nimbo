//! Windows-only native laboratory. No WebView, renderer, network or external crates.
//! Unsafe code is confined to the Win32 adapter, not the command model.
#[cfg(not(windows))]
fn main() {
    println!("Nimbo desktop laboratory currently targets Windows.");
}

#[cfg(windows)]
fn main() -> Result<(), String> {
    win::run(std::env::args().skip(1).any(|arg| arg == "--smoke"))
}

#[cfg(windows)]
mod win {
    use nimbo_core::desktop::{address, body, title, Command, DesktopModel};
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
        fn UpdateWindow(hwnd: Handle) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> LResult;
        fn IsDialogMessageW(hwnd: Handle, msg: *mut Msg) -> i32;
        fn PostQuitMessage(code: i32);
        fn SendMessageW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> LResult;
        fn GetClientRect(hwnd: Handle, rect: *mut Rect) -> i32;
        fn MoveWindow(hwnd: Handle, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
        fn SetWindowTextW(hwnd: Handle, text: *const u16) -> i32;
        fn GetWindowTextW(hwnd: Handle, text: *mut u16, capacity: i32) -> i32;
        fn EnableWindow(hwnd: Handle, enabled: i32) -> i32;
    }

    const WM_DESTROY: u32 = 0x0002;
    const WM_SIZE: u32 = 0x0005;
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
    const ES_READONLY: u32 = 0x0800;
    const NEW: usize = 101;
    const CLOSE: usize = 102;
    const BACK: usize = 103;
    const FORWARD: usize = 104;
    const DOCS: usize = 105;
    const ABOUT: usize = 106;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn last_error(context: &str) -> String {
        format!("{context}: {}", std::io::Error::last_os_error())
    }

    struct Window {
        model: DesktopModel,
        tab: Handle,
        buttons: [Handle; 6],
        address: Handle,
        page: Handle,
        status: Handle,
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
            MoveWindow(*button, 8 + i as i32 * 88, 46, 82, 29, 1);
        }
        MoveWindow(state.address, 8, 83, (w - 16).max(0), 25, 1);
        MoveWindow(state.page, 20, 126, (w - 40).max(0), (h - 164).max(0), 1);
        MoveWindow(state.status, 8, (h - 27).max(0), (w - 16).max(0), 20, 1);
    }

    unsafe fn refresh(state: &Window) -> Result<(), String> {
        // The control copies text during synchronous TCM_INSERTITEMW.
        if SendMessageW(state.tab, TCM_DELETEALLITEMS, 0, 0) == 0 {
            return Err("Could not clear tab control".into());
        }
        for (i, tab) in state.model.session().tabs().iter().enumerate() {
            let mut label = wide(title(tab.page()));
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
            set_text(state.page, body(page));
        }
        EnableWindow(state.buttons[2], state.model.can_go_back() as i32);
        EnableWindow(state.buttons[3], state.model.can_go_forward() as i32);
        set_text(state.status, "OFFLINE LABORATORY - no web engine or Internet access");
        Ok(())
    }

    unsafe fn execute(state: &mut Window, command: Command) {
        if let Err(error) = state.model.execute(command) {
            set_text(state.status, &error.to_string());
        } else if let Err(error) = refresh(state) {
            set_text(state.status, &error);
        }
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
                info.min_track = Point { x: 580, y: 330 };
                0
            }
            WM_SIZE => { with_state(|state| layout(hwnd, state)); 0 }
            WM_COMMAND if (wp >> 16) & 0xffff == 0 => {
                let cmd = match wp & 0xffff {
                    NEW => Command::NewTab, CLOSE => Command::CloseTab,
                    BACK => Command::Back, FORWARD => Command::Forward,
                    DOCS => Command::Documents, ABOUT => Command::About,
                    _ => return DefWindowProcW(hwnd, msg, wp, lp),
                };
                with_state(|state| execute(state, cmd));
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
                0
            }
            WM_DESTROY => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe fn create_controls(hwnd: Handle, instance: Handle) -> Result<Window, String> {
        let model = DesktopModel::new().map_err(|e| e.to_string())?;
        let tab = child(hwnd, instance, "SysTabControl32", "", WS_TABSTOP, 100)?;
        let mut buttons = [0; 6];
        for (i, (id, label)) in [(NEW, "New +"), (CLOSE, "Close"), (BACK, "Back"),
                                  (FORWARD, "Forward"), (DOCS, "Documents"), (ABOUT, "About")]
            .into_iter().enumerate() {
            buttons[i] = child(hwnd, instance, "BUTTON", label, WS_TABSTOP, id)?;
        }
        let address = child(hwnd, instance, "EDIT", "", WS_BORDER | ES_READONLY | WS_TABSTOP, 110)?;
        let page = child(hwnd, instance, "STATIC", "", 0, 111)?;
        let status = child(hwnd, instance, "STATIC", "", 0, 112)?;
        Ok(Window { model, tab, buttons, address, page, status })
    }

    unsafe fn smoke(hwnd: Handle) -> Result<(), String> {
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
            Ok(())
        })
    }

    pub fn run(smoke_only: bool) -> Result<(), String> {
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
            let hwnd = CreateWindowExW(0, class_name.as_ptr(), wide("Nimbo - offline laboratory").as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, i32::MIN, i32::MIN, 900, 580,
                0, 0, instance, ptr::null_mut());
            if hwnd == 0 { return Err(last_error("CreateWindowExW")); }
            let state = match create_controls(hwnd, instance) {
                Ok(s) => s,
                Err(e) => { DestroyWindow(hwnd); return Err(e); }
            };
            layout(hwnd, &state);
            if let Err(e) = refresh(&state) { DestroyWindow(hwnd); return Err(e); }
            WINDOW.with(|slot| *slot.borrow_mut() = Some(state));
            if smoke_only {
                let result = smoke(hwnd);
                DestroyWindow(hwnd);
                if result.is_ok() { println!("Nimbo native Windows smoke: passed"); }
                return result;
            }
            ShowWindow(hwnd, 5);
            UpdateWindow(hwnd);
            let mut msg = Msg::default();
            loop {
                match GetMessageW(&mut msg, 0, 0, 0) {
                    -1 => return Err(last_error("GetMessageW")),
                    0 => break,
                    _ => {
                        if IsDialogMessageW(hwnd, &mut msg) == 0 {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

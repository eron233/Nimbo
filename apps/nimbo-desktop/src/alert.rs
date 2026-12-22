//! Tells the user why Nimbo could not run: release builds on Windows have no console.

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn show(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};

    let wide = |text: &str| text.encode_utf16().filter(|&unit| unit != 0).chain([0]).collect::<Vec<u16>>();
    let (message, title) = (wide(message), wide("Nimbo"));
    // SAFETY: both strings end in NUL and outlive the call; a null owner is allowed.
    unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
}

/// Other systems show the message in the terminal.
#[cfg(not(windows))]
pub fn show(_: &str) {}

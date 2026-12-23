//! The few operating system services that the libraries in use do not cover.
//! Windows is the only active target; elsewhere these do nothing.

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::ptr::{from_ref, null, null_mut};

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    use winit::dpi::PhysicalSize;
    use winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
    use winit::window::{Icon, WindowAttributes};

    /// The icon that `build.rs` stores as resource 1, for the title bar and the taskbar.
    pub fn with_icon(window: WindowAttributes) -> WindowAttributes {
        let icon = |side| Icon::from_resource(1, Some(PhysicalSize::new(side, side))).ok();
        window.with_window_icon(icon(16)).with_taskbar_icon(icon(32))
    }

    pub fn alert(message: &str) {
        let wide = |text: &str| text.encode_utf16().filter(|&unit| unit != 0).chain([0]).collect::<Vec<u16>>();
        let (message, title) = (wide(message), wide("Nimbo"));
        // SAFETY: both strings end in NUL and outlive the call; a null owner is allowed.
        unsafe { MessageBoxW(null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
    }

    pub fn end_pages_with_browser() -> bool {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        // SAFETY: `limits` is the structure that this information class expects, with its size.
        // The job handle is not inheritable and stays open on success: Windows closes it when
        // this process ends for any reason, and that ends every process left in the job.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            if job.is_null() {
                return false;
            }
            let ready = SetInformationJobObject(job, JobObjectExtendedLimitInformation, from_ref(&limits).cast(), size) != 0
                && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
            if !ready {
                CloseHandle(job);
            }
            ready
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn alert(_: &str) {}

    pub fn with_icon(window: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
        window
    }

    pub fn end_pages_with_browser() -> bool {
        true
    }
}

/// Shows why Nimbo could not run: release builds on Windows have no console.
pub use imp::alert;

/// Makes the page processes started from now on end with this one, even after a crash.
/// Otherwise they stay forever, each holding its page's memory. `false` when Windows refuses,
/// as Windows 7 does if Nimbo already runs inside another job.
pub use imp::end_pages_with_browser;

/// Gives the window the icon of Nimbo.
pub use imp::with_icon;

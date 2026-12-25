//! Deadline-bound writes to a pipe opened and connected wholly by the browser
//! before the sandboxed child exists. Only the read endpoint is inherited.
//!
//! No pipe name is sent to the child and no additional clients are accepted.
//! The single-instance, local-only endpoint is checked against the current
//! process before transferring the read end.
use std::fmt::Write as _;
use std::fs::File;
use std::io;
use std::mem::zeroed;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_OUTBOUND,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_READMODE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcessId};

const PIPE_CAPACITY: u32 = 4096;

pub(crate) struct ControlWriter(OwnedHandle);

impl ControlWriter {
    pub(crate) fn connected_pair() -> io::Result<(File, Self)> {
        let mut entropy = [0u8; 16];
        getrandom::fill(&mut entropy).map_err(io::Error::other)?;
        let mut name = String::from(r"\\.\pipe\Nimbo.Control.");
        for byte in entropy {
            write!(&mut name, "{byte:02x}").expect("writing to String cannot fail");
        }
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();

        // SAFETY: fresh non-inheritable local handles, bounded buffers, one
        // instance, and an unpredictable name never exposed to the child.
        unsafe {
            let server = CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1, PIPE_CAPACITY, 0, 0, null(),
            );
            if server == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let server = OwnedHandle::from_raw_handle(server);
            let reader = CreateFileW(wide.as_ptr(), GENERIC_READ, 0, null(), OPEN_EXISTING, 0, null_mut());
            if reader == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let reader = File::from_raw_handle(reader);
            let event = event()?;
            let mut operation: OVERLAPPED = zeroed();
            operation.hEvent = event.as_raw_handle();
            if ConnectNamedPipe(server.as_raw_handle(), &mut operation) == 0 {
                let error = io::Error::last_os_error();
                match error.raw_os_error() {
                    Some(code) if code == ERROR_PIPE_CONNECTED as i32 => {}
                    Some(code) if code == ERROR_IO_PENDING as i32 => {
                        // This should not happen because CreateFileW connected
                        // before ConnectNamedPipe. Never abandon pending I/O.
                        finish_pending(&server, &operation, Duration::from_secs(1))?;
                    }
                    _ => return Err(error),
                }
            }
            let mut client = 0;
            if GetNamedPipeClientProcessId(server.as_raw_handle(), &mut client) == 0 {
                return Err(io::Error::last_os_error());
            }
            if client != GetCurrentProcessId() {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unexpected control endpoint owner"));
            }
            Ok((reader, Self(server)))
        }
    }

    /// Each call submits at most one overlapped operation and keeps its buffer
    /// and event alive until Windows has completed it, including cancellation.
    /// On error the caller must revoke the connection; a partial frame cannot
    /// be retried safely.
    pub(crate) fn write(&mut self, bytes: &[u8], timeout: Duration) -> io::Result<()> {
        let count = u32::try_from(bytes.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        // SAFETY: event and operation have exclusive use until completion;
        // the borrowed bytes live until the pending operation is drained.
        unsafe {
            let event = event()?;
            let mut operation: OVERLAPPED = zeroed();
            operation.hEvent = event.as_raw_handle();
            let written = if WriteFile(self.0.as_raw_handle(), bytes.as_ptr(), count, null_mut(), &mut operation) != 0 {
                let mut written = 0;
                if GetOverlappedResult(self.0.as_raw_handle(), &operation, &mut written, 0) == 0 {
                    return Err(io::Error::last_os_error());
                }
                written
            } else {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                    return Err(error);
                }
                finish_pending(&self.0, &operation, timeout)?
            };
            if written != count {
                return Err(io::Error::new(io::ErrorKind::WriteZero, "partial control frame"));
            }
            Ok(())
        }
    }
}

unsafe fn event() -> io::Result<OwnedHandle> {
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    if raw.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
    }
}

/// SAFETY: operation was submitted on handle; its buffer/event remain valid
/// until completion. Cancellation is followed by joining the *same* operation.
unsafe fn finish_pending(handle: &OwnedHandle, operation: &OVERLAPPED, timeout: Duration) -> io::Result<u32> {
    let millis = timeout.as_millis().clamp(1, (u32::MAX - 1) as u128) as u32;
    let mut transferred = 0;
    if unsafe { GetOverlappedResultEx(handle.as_raw_handle(), operation, &mut transferred, millis, 0) } != 0 {
        return Ok(transferred);
    }
    let error = io::Error::last_os_error();
    // GetOverlappedResultEx returns WAIT_TIMEOUT when the operation is still
    // pending. CancelIoEx can lose a race with completion, so always drain.
    unsafe {
        CancelIoEx(handle.as_raw_handle(), operation);
        GetOverlappedResult(handle.as_raw_handle(), operation, &mut transferred, 1);
    }
    if error.raw_os_error() == Some(windows_sys::Win32::Foundation::WAIT_TIMEOUT as i32) {
        Err(io::Error::new(io::ErrorKind::TimedOut, "control write timed out"))
    } else {
        Err(error)
    }
}

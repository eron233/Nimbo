//! Explicit, standalone Windows HTTPS transport diagnostic. Not a browser backend.
//! Never accepts caller-controlled URLs, credentials, headers or page content.
//! WinHTTP is a Windows system dependency, not the final Rust transport decision.
use std::ffi::OsString;

const MAX_BODY: usize = 64 * 1024;

fn requested(args: impl IntoIterator<Item = OsString>) -> bool {
    let mut args = args.into_iter();
    args.next().is_some_and(|arg| arg == "--probe-example") && args.next().is_none()
}

fn checked_total(total: usize, chunk: usize) -> Result<usize, &'static str> {
    total.checked_add(chunk).filter(|n| *n <= MAX_BODY).ok_or("response exceeds laboratory limit")
}

fn successful_status(status: u32) -> bool {
    (200..300).contains(&status)
}

const FIXTURE_BODY: &[u8] = b"<div><p id='status'>Nimbo transport fixture</p></div>";

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--fixture-frame" {
        use std::io::Write;
        let mut output = std::io::stdout().lock();
        output.write_all(b"NHT1").and_then(|_| output.write_all(&(FIXTURE_BODY.len() as u32).to_le_bytes()))
            .and_then(|_| output.write_all(FIXTURE_BODY)).and_then(|_| output.flush())
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    if !requested(args) {
        return Err("Usage: nimbo-network-probe --probe-example (Windows, fixed public test only)".into());
    }
    #[cfg(windows)]
    {
        let (status, bytes) = windows::probe()?;
        println!("Nimbo HTTPS diagnostic: status={status}; bytes={bytes}; no rendering");
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("This diagnostic targets Windows only.".into())
    }
}

#[cfg(windows)]
mod windows {
    use super::{checked_total, successful_status};
    use std::{ffi::c_void, io, ptr, time::{Duration, Instant}};
    type Handle = *mut c_void;

    const NO_PROXY: u32 = 1;
    const SECURE: u32 = 0x0080_0000;
    const DISABLE_FEATURE: u32 = 63;
    const DISABLE_COOKIES: u32 = 1;
    const DISABLE_REDIRECTS: u32 = 2;
    const DISABLE_AUTHENTICATION: u32 = 4;
    const AUTOLOGON_POLICY: u32 = 77;
    const AUTOLOGON_HIGH: u32 = 2;
    const SECURE_PROTOCOLS: u32 = 84;
    const TLS12: u32 = 0x800;
    const TLS13: u32 = 0x2000;
    const QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;
    const MAX_RESPONSE_HEADER_SIZE: u32 = 91;
    const HOST: &str = "example.com";

    // References: Microsoft Learn WinHTTP functions and option flags.
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16,
            bypass: *const u16, flags: u32) -> Handle;
        fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(connection: Handle, verb: *const u16, path: *const u16,
            version: *const u16, referer: *const u16, types: *const *const u16, flags: u32) -> Handle;
        fn WinHttpSetTimeouts(handle: Handle, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
        fn WinHttpSetOption(handle: Handle, option: u32, buffer: *mut c_void, size: u32) -> i32;
        fn WinHttpSendRequest(handle: Handle, headers: *const u16, headers_len: u32,
            optional: *mut c_void, optional_len: u32, total_len: u32, context: usize) -> i32;
        fn WinHttpReceiveResponse(handle: Handle, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(handle: Handle, level: u32, name: *const u16,
            buffer: *mut c_void, size: *mut u32, index: *mut u32) -> i32;
        fn WinHttpReadData(handle: Handle, buffer: *mut c_void, count: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() }

    fn error(stage: &str) -> String {
        format!("{stage}: {}", io::Error::last_os_error())
    }

    fn check(value: i32, stage: &str) -> Result<(), String> {
        if value == 0 { Err(error(stage)) } else { Ok(()) }
    }

    struct Owned(Handle);
    impl Owned {
        fn new(handle: Handle, stage: &str) -> Result<Self, String> {
            if handle.is_null() { Err(error(stage)) } else { Ok(Self(handle)) }
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            // Unique synchronous handle, closed before its parent.
            unsafe { WinHttpCloseHandle(self.0); }
        }
    }

    fn option(h: &Owned, opt: u32, mut value: u32, stage: &str) -> Result<(), String> {
        // WinHTTP consumes a DWORD during this synchronous call.
        check(unsafe { WinHttpSetOption(h.0, opt, (&mut value as *mut u32).cast(), 4) }, stage)
    }

    pub fn probe() -> Result<(u32, usize), String> {
        let agent = wide("Nimbo-Lab/0.1");
        let host = wide(HOST);
        let verb = wide("GET");
        let path = wide("/");
        let start = Instant::now();

        // SAFETY: NUL-terminated UTF-16 strings live through each synchronous call;
        // all handles are checked and closed in reverse order. Null parameters
        // select the documented defaults; no certificate exceptions are set.
        unsafe {
            let session = Owned::new(WinHttpOpen(agent.as_ptr(), NO_PROXY, ptr::null(),
                ptr::null(), 0), "session")?;
            option(&session, SECURE_PROTOCOLS, TLS12 | TLS13, "TLS versions")?;
            check(WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000), "timeouts")?;
            let connection = Owned::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0), "connection")?;
            let request = Owned::new(WinHttpOpenRequest(connection.0, verb.as_ptr(), path.as_ptr(),
                ptr::null(), ptr::null(), ptr::null(), SECURE), "request")?;
            // AUTOLOGON_POLICY is valid only on request handles.
            option(&request, AUTOLOGON_POLICY, AUTOLOGON_HIGH, "autologon policy")?;
            option(&request, DISABLE_FEATURE, DISABLE_COOKIES | DISABLE_REDIRECTS |
                DISABLE_AUTHENTICATION, "request policy")?;
            option(&request, MAX_RESPONSE_HEADER_SIZE, 32 * 1024, "header limit")?;
            check(WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null_mut(), 0, 0, 0),
                "DNS/connect/TLS/send")?;
            check(WinHttpReceiveResponse(request.0, ptr::null_mut()), "receive headers")?;
            let mut status = 0u32;
            let mut size = 4u32;
            check(WinHttpQueryHeaders(request.0, QUERY_STATUS_CODE_NUMBER, ptr::null(),
                (&mut status as *mut u32).cast(), &mut size, ptr::null_mut()), "status")?;
            if size != 4 || !successful_status(status) {
                return Err(format!("Unexpected HTTP status: {status}"));
            }
            let mut total = 0usize;
            let mut buf = [0u8; 4096];
            loop {
                if start.elapsed() >= Duration::from_secs(20) {
                    return Err("laboratory elapsed-time limit".into());
                }
                let mut n = 0u32;
                check(WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n),
                    "read body")?;
                if n == 0 { break; }
                if n as usize > buf.len() { return Err("invalid byte count".into()); }
                total = checked_total(total, n as usize)?;
            }
            if total == 0 { return Err("empty response".into()); }
            // No content is printed, persisted, interpreted, or sent to the renderer.
            Ok((status, total))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_fixed_probe_only() {
        let parse = |args: &[&str]| requested(args.iter().copied().map(OsString::from));
        assert!(parse(&["--probe-example"]));
        assert!(!parse(&[]));
        assert!(!parse(&["https://example.com"]));
        assert!(!parse(&["--probe-example", "https://other.example"]));
    }
    #[test]
    fn response_size_is_bounded() {
        assert_eq!(checked_total(MAX_BODY - 1, 1), Ok(MAX_BODY));
        assert!(checked_total(MAX_BODY, 1).is_err());
        assert!(checked_total(usize::MAX, 1).is_err());
    }
    #[test]
    fn redirects_and_errors_are_not_success() {
        assert!(successful_status(200));
        for status in [199, 301, 302, 401, 404, 500] {
            assert!(!successful_status(status));
        }
    }
}

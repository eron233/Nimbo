//! Explicit, standalone Windows HTTPS transport diagnostic. Not a browser backend.
//! Never accepts caller-controlled URLs, credentials, headers or page content.
//! WinHTTP is a Windows system dependency, not the final Rust transport decision.
use std::ffi::OsString;

#[cfg(any(windows, test))]
#[path = "nimbo_network_policy/mod.rs"]
mod network_policy;

const MAX_BODY: usize = 64 * 1024;

fn requested(args: impl IntoIterator<Item = OsString>) -> bool {
    let mut args = args.into_iter();
    args.next().is_some_and(|arg| arg == "--probe-example") && args.next().is_none()
}

fn checked_total(total: usize, chunk: usize) -> Result<usize, &'static str> {
    total
        .checked_add(chunk)
        .filter(|n| *n <= MAX_BODY)
        .ok_or("response exceeds laboratory limit")
}

fn validate_response_headers(
    status: u32,
    content_type: Option<&str>,
    content_encoding: Option<&str>,
    content_length: Option<&str>,
    content_range: Option<&str>,
) -> Result<Option<usize>, &'static str> {
    if status != 200 || content_range.is_some() {
        return Err("expected a complete HTTP 200 response");
    }
    let content_type = content_type.ok_or("missing Content-Type")?;
    let mut parts = content_type.split(';');
    if !parts
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("text/html")
    {
        return Err("expected text/html");
    }
    if let Some(parameter) = parts.next() {
        let (name, value) = parameter
            .split_once('=')
            .ok_or("invalid Content-Type parameter")?;
        let value = value.trim();
        if !name.trim().eq_ignore_ascii_case("charset")
            || !(value.eq_ignore_ascii_case("utf-8") || value.eq_ignore_ascii_case("\"utf-8\""))
            || parts.next().is_some()
        {
            return Err("only a UTF-8 charset parameter is supported");
        }
    }
    if content_encoding.is_some_and(|value| !value.trim().eq_ignore_ascii_case("identity")) {
        return Err("only identity content encoding is supported");
    }
    content_length
        .map(|value| {
            let value = value.trim();
            if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("invalid Content-Length");
            }
            let length = value
                .parse::<usize>()
                .map_err(|_| "invalid Content-Length")?;
            if length == 0 || length > MAX_BODY {
                return Err("Content-Length outside laboratory limits");
            }
            Ok(length)
        })
        .transpose()
}

fn validate_body(bytes: &[u8], declared: Option<usize>) -> Result<(), &'static str> {
    checked_total(0, bytes.len())?;
    if bytes.is_empty() {
        return Err("empty response");
    }
    if declared.is_some_and(|length| length != bytes.len()) {
        return Err("response body does not match Content-Length");
    }
    std::str::from_utf8(bytes).map_err(|_| "response body is not UTF-8")?;
    Ok(())
}

const FIXTURE_BODY: &[u8] = nimbo_core::dom::TRANSPORT_FIXTURE.as_bytes();

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--fixture-frame" {
        use std::io::Write;
        let mut output = std::io::stdout().lock();
        output
            .write_all(b"NHT1")
            .and_then(|_| output.write_all(&(FIXTURE_BODY.len() as u32).to_le_bytes()))
            .and_then(|_| output.write_all(FIXTURE_BODY))
            .and_then(|_| output.flush())
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(windows)]
    if args.len() == 1 {
        if args[0] == "--internal-probe-example" {
            let request = network_policy::ApprovedDiagnostic::authorize(network_policy::PROBE_URL)?;
            let (status, body) = windows::probe(&request)?;
            return supervisor::write_frame(std::io::stdout().lock(), status, &body)
                .map_err(|error| error.to_string());
        }
        if args[0] == "--internal-probe-response-fixture" {
            return supervisor::write_frame(std::io::stdout().lock(), 200, FIXTURE_BODY)
                .map_err(|error| error.to_string());
        }
        if args[0] == "--probe-response-smoke" {
            let (status, html) = supervisor::run(
                "--internal-probe-response-fixture",
                std::time::Duration::from_secs(5),
            )
            .map_err(|error| format!("HTTPS response fixture worker: {error:?}"))?;
            if status != 200 || html.as_bytes() != FIXTURE_BODY {
                return Err("Unexpected HTTPS response fixture body".into());
            }
            println!("Nimbo HTTPS response IPC preserved the local HTML fixture: passed");
            return Ok(());
        }
        if args[0] == "--internal-probe-deadline-fixture" {
            std::thread::sleep(std::time::Duration::from_secs(10));
            return Err("Deadline fixture was not stopped".into());
        }
        if args[0] == "--probe-watchdog-smoke" {
            use nimbo_core::worker::WorkerError;
            match supervisor::run(
                "--internal-probe-deadline-fixture",
                std::time::Duration::from_millis(200),
            ) {
                Err(WorkerError::Timeout) => {
                    println!("Nimbo HTTPS watchdog terminated the local fixture: passed");
                    return Ok(());
                }
                result => return Err(format!("Unexpected deadline fixture result: {result:?}")),
            }
        }
    }
    if !requested(args) {
        return Err(
            "Usage: nimbo-network-probe --probe-example (Windows, fixed public test only)".into(),
        );
    }
    #[cfg(windows)]
    {
        let (status, html) = supervisor::run(
            "--internal-probe-example",
            std::time::Duration::from_secs(20),
        )
        .map_err(|error| format!("HTTPS diagnostic worker: {error:?}"))?;
        println!("Nimbo HTTPS diagnostic: status={status}; bytes={}; no rendering", html.len());
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("This diagnostic targets Windows only.".into())
    }
}

#[cfg(windows)]
mod supervisor {
    use nimbo_core::worker::{collect_bounded_stdout, WorkerError};
    use std::{
        io::{self, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    const HEADER_SIZE: usize = 12;

    pub(super) fn write_frame(mut output: impl Write, status: u32, body: &[u8]) -> io::Result<()> {
        output.write_all(b"NHP2")?;
        output.write_all(&status.to_le_bytes())?;
        output.write_all(&(body.len() as u32).to_le_bytes())?;
        output.write_all(body)?;
        output.flush()
    }

    fn decode(mut frame: Vec<u8>) -> Result<(u32, String), WorkerError> {
        if frame.len() < HEADER_SIZE || &frame[..4] != b"NHP2" {
            return Err(WorkerError::Protocol);
        }
        let status = u32::from_le_bytes(frame[4..8].try_into().map_err(|_| WorkerError::Protocol)?);
        let bytes = u32::from_le_bytes(frame[8..12].try_into().map_err(|_| WorkerError::Protocol)?)
            as usize;
        if status != 200 || !(1..=super::MAX_BODY).contains(&bytes) || frame.len() - HEADER_SIZE != bytes {
            return Err(WorkerError::Protocol);
        }
        frame.drain(..HEADER_SIZE);
        let html = String::from_utf8(frame).map_err(|_| WorkerError::Protocol)?;
        Ok((status, html))
    }

    pub(super) fn run(mode: &str, timeout: Duration) -> Result<(u32, String), WorkerError> {
        let executable = std::env::current_exe().map_err(|_| WorkerError::Spawn)?;
        let start = Instant::now();
        let child = Command::new(executable)
            .arg(mode)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| WorkerError::Spawn)?;
        let frame = collect_bounded_stdout(child, start, timeout, HEADER_SIZE + super::MAX_BODY)?;
        decode(frame)
    }

    #[test]
    fn accepts_only_complete_bounded_success_frames() {
        fn frame(status: u32, body: &[u8]) -> Vec<u8> {
            let mut bytes = Vec::new();
            write_frame(&mut bytes, status, body).unwrap();
            bytes
        }
        let html = "<p>Nimbo transmissão local</p>";
        let valid = frame(200, html.as_bytes());
        assert_eq!(decode(valid.clone()), Ok((200, html.into())));
        let mut trailing = valid.clone();
        trailing.push(0);
        let mut old_version = valid.clone();
        old_version[3] = b'1';
        for frame in [
            frame(302, b"<p>redirect</p>"),
            frame(200, b""),
            frame(200, &[0xff]),
            frame(200, &vec![b'x'; super::MAX_BODY + 1]),
            valid[..11].to_vec(),
            valid[..valid.len() - 1].to_vec(),
            trailing,
            old_version,
        ] {
            assert_eq!(decode(frame), Err(WorkerError::Protocol));
        }
        let largest = vec![b'x'; super::MAX_BODY];
        assert_eq!(decode(frame(200, &largest)).unwrap().1.len(), largest.len());
    }
}

#[cfg(windows)]
mod windows {
    use super::{checked_total, validate_body, validate_response_headers};
    use std::{
        ffi::c_void,
        io,
        mem::size_of,
        ptr,
        time::{Duration, Instant},
    };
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
    const QUERY_CUSTOM: u32 = 65535;
    const HEADER_NOT_FOUND: i32 = 12150;
    const QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000;
    const MAX_RESPONSE_HEADER_SIZE: u32 = 91;

    // References: Microsoft Learn WinHTTP functions and option flags.
    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(
            connection: Handle,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referer: *const u16,
            types: *const *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetTimeouts(
            handle: Handle,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        fn WinHttpSetOption(handle: Handle, option: u32, buffer: *mut c_void, size: u32) -> i32;
        fn WinHttpSendRequest(
            handle: Handle,
            headers: *const u16,
            headers_len: u32,
            optional: *mut c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(handle: Handle, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            handle: Handle,
            level: u32,
            name: *const u16,
            buffer: *mut c_void,
            size: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(handle: Handle, buffer: *mut c_void, count: u32, read: *mut u32) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    fn error(stage: &str) -> String {
        format!("{stage}: {}", io::Error::last_os_error())
    }

    fn check(value: i32, stage: &str) -> Result<(), String> {
        if value == 0 {
            Err(error(stage))
        } else {
            Ok(())
        }
    }

    struct Owned(Handle);
    impl Owned {
        fn new(handle: Handle, stage: &str) -> Result<Self, String> {
            if handle.is_null() {
                Err(error(stage))
            } else {
                Ok(Self(handle))
            }
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            // Unique synchronous handle, closed before its parent.
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }

    fn option(h: &Owned, opt: u32, mut value: u32, stage: &str) -> Result<(), String> {
        // WinHTTP consumes a DWORD during this synchronous call.
        check(
            unsafe { WinHttpSetOption(h.0, opt, (&mut value as *mut u32).cast(), 4) },
            stage,
        )
    }

    fn query_header(
        request: &Owned,
        name: &[u16],
        index: &mut u32,
    ) -> Result<Option<String>, String> {
        let mut buffer = [0u16; 256];
        let mut size = (buffer.len() * size_of::<u16>()) as u32;
        let ok = unsafe {
            WinHttpQueryHeaders(
                request.0,
                QUERY_CUSTOM,
                name.as_ptr(),
                buffer.as_mut_ptr().cast(),
                &mut size,
                index,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(HEADER_NOT_FOUND) {
                Ok(None)
            } else {
                Err(format!("query response header: {error}"))
            };
        }
        let size = size as usize;
        if size % size_of::<u16>() != 0 || size >= size_of::<[u16; 256]>() {
            return Err("invalid response header size".into());
        }
        let mut value = String::with_capacity(size / size_of::<u16>());
        for &character in &buffer[..size / size_of::<u16>()] {
            if character != 9 && !(32..=126).contains(&character) {
                return Err("invalid character in response header".into());
            }
            value.push(character as u8 as char);
        }
        Ok(Some(value))
    }

    fn unique_header(request: &Owned, name: &str) -> Result<Option<String>, String> {
        let wide_name = wide(name);
        let mut index = 0;
        let header = query_header(request, &wide_name, &mut index)?;
        if header.is_some() && query_header(request, &wide_name, &mut index)?.is_some() {
            return Err(format!("duplicate {name} header"));
        }
        Ok(header)
    }

    pub(super) fn probe(
        target: &super::network_policy::ApprovedDiagnostic,
    ) -> Result<(u32, Vec<u8>), String> {
        let agent = wide("Nimbo-Lab/0.1");
        let host = wide(target.host());
        let verb = wide("GET");
        let path = wide(target.request_target());
        let accept = wide("Accept: text/html\r\nAccept-Encoding: identity\r\n");
        let start = Instant::now();

        // SAFETY: NUL-terminated UTF-16 strings live through each synchronous call;
        // all handles are checked and closed in reverse order. Null parameters
        // select the documented defaults; no certificate exceptions are set.
        unsafe {
            let session = Owned::new(
                WinHttpOpen(agent.as_ptr(), NO_PROXY, ptr::null(), ptr::null(), 0),
                "session",
            )?;
            option(&session, SECURE_PROTOCOLS, TLS12 | TLS13, "TLS versions")?;
            check(
                WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 5000),
                "timeouts",
            )?;
            let connection = Owned::new(
                WinHttpConnect(session.0, host.as_ptr(), target.port(), 0),
                "connection",
            )?;
            let request = Owned::new(
                WinHttpOpenRequest(
                    connection.0,
                    verb.as_ptr(),
                    path.as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    SECURE,
                ),
                "request",
            )?;
            // AUTOLOGON_POLICY is valid only on request handles.
            option(
                &request,
                AUTOLOGON_POLICY,
                AUTOLOGON_HIGH,
                "autologon policy",
            )?;
            option(
                &request,
                DISABLE_FEATURE,
                DISABLE_COOKIES | DISABLE_REDIRECTS | DISABLE_AUTHENTICATION,
                "request policy",
            )?;
            option(
                &request,
                MAX_RESPONSE_HEADER_SIZE,
                32 * 1024,
                "header limit",
            )?;
            check(
                WinHttpSendRequest(
                    request.0,
                    accept.as_ptr(),
                    (accept.len() - 1) as u32,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                ),
                "DNS/connect/TLS/send",
            )?;
            check(
                WinHttpReceiveResponse(request.0, ptr::null_mut()),
                "receive headers",
            )?;
            let mut status = 0u32;
            let mut size = 4u32;
            check(
                WinHttpQueryHeaders(
                    request.0,
                    QUERY_STATUS_CODE_NUMBER,
                    ptr::null(),
                    (&mut status as *mut u32).cast(),
                    &mut size,
                    ptr::null_mut(),
                ),
                "status",
            )?;
            if size != size_of::<u32>() as u32 || status != 200 {
                return Err(format!("Unexpected HTTP status: {status}"));
            }
            let content_type = unique_header(&request, "Content-Type")?;
            let content_encoding = unique_header(&request, "Content-Encoding")?;
            let content_length = unique_header(&request, "Content-Length")?;
            let content_range = unique_header(&request, "Content-Range")?;
            let declared = validate_response_headers(
                status,
                content_type.as_deref(),
                content_encoding.as_deref(),
                content_length.as_deref(),
                content_range.as_deref(),
            )?;
            let mut body = Vec::with_capacity(declared.unwrap_or(4096));
            let mut buf = [0u8; 4096];
            loop {
                if start.elapsed() >= Duration::from_secs(20) {
                    return Err("laboratory elapsed-time limit".into());
                }
                let mut n = 0u32;
                check(
                    WinHttpReadData(request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n),
                    "read body",
                )?;
                if n == 0 {
                    break;
                }
                if n as usize > buf.len() {
                    return Err("invalid byte count".into());
                }
                let next = checked_total(body.len(), n as usize)?;
                if declared.is_some_and(|length| next > length) {
                    return Err("response exceeds Content-Length".into());
                }
                body.extend_from_slice(&buf[..n as usize]);
            }
            validate_body(&body, declared)?;
            Ok((status, body))
        }
    }
    #[test]
    fn winhttp_distinguishes_missing_single_duplicate_and_oversized_headers() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::{Ipv4Addr, TcpListener},
            thread,
        };

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let server = thread::spawn(move || {
            let start = Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error)
                        if error.kind() == io::ErrorKind::WouldBlock
                            && start.elapsed() < Duration::from_secs(3) =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept synthetic response connection: {error}"),
                }
            };
            socket.set_nonblocking(false).unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut request = BufReader::new((&mut socket).take(4096));
            let mut line = String::new();
            loop {
                line.clear();
                assert_ne!(request.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
            }
            let long = "a".repeat(300);
            write!(
                socket,
                concat!(
                    "HTTP/1.1 200 OK\r\n",
                    "Content-Type: text/html\r\n",
                    "X-Nimbo-Duplicate: one\r\n",
                    "X-Nimbo-Duplicate: two\r\n",
                    "X-Nimbo-Long: {}\r\n",
                    "Content-Length: 0\r\n",
                    "Connection: close\r\n\r\n"
                ),
                long
            )
            .unwrap();
        });

        let session = Owned::new(
            unsafe { WinHttpOpen(ptr::null(), NO_PROXY, ptr::null(), ptr::null(), 0) },
            "test session",
        )
        .unwrap();
        check(
            unsafe { WinHttpSetTimeouts(session.0, 3000, 3000, 3000, 3000) },
            "test timeouts",
        )
        .unwrap();
        let connection = Owned::new(
            unsafe { WinHttpConnect(session.0, wide("127.0.0.1").as_ptr(), port, 0) },
            "test connection",
        )
        .unwrap();
        let request = Owned::new(
            unsafe {
                WinHttpOpenRequest(
                    connection.0,
                    wide("GET").as_ptr(),
                    wide("/").as_ptr(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    0,
                )
            },
            "test request",
        )
        .unwrap();
        check(
            unsafe { WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null_mut(), 0, 0, 0) },
            "send synthetic request",
        )
        .unwrap();
        check(
            unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) },
            "receive synthetic headers",
        )
        .unwrap();
        server.join().unwrap();

        assert_eq!(
            unique_header(&request, "Content-Type").unwrap().as_deref(),
            Some("text/html")
        );
        assert_eq!(unique_header(&request, "Content-Encoding").unwrap(), None);
        assert_eq!(
            unique_header(&request, "X-Nimbo-Duplicate").unwrap_err(),
            "duplicate X-Nimbo-Duplicate header"
        );
        assert!(unique_header(&request, "X-Nimbo-Long").is_err());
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
    fn only_complete_utf8_html_is_accepted() {
        let check = |status, kind, encoding, length, range| {
            validate_response_headers(status, kind, encoding, length, range)
        };
        assert_eq!(check(200, Some("text/html"), None, None, None), Ok(None));
        assert_eq!(
            check(
                200,
                Some("Text/HTML ; Charset=\"UTF-8\""),
                Some("identity"),
                Some("12"),
                None
            ),
            Ok(Some(12))
        );
        for status in [199, 204, 206, 301, 302, 401, 404, 500] {
            assert!(check(status, Some("text/html"), None, None, None).is_err());
        }
        for kind in [
            None,
            Some("text/plain"),
            Some("text/html; charset=windows-1252"),
            Some("text/html, text/html"),
        ] {
            assert!(check(200, kind, None, None, None).is_err());
        }
        assert!(check(200, Some("text/html"), Some("gzip"), None, None).is_err());
        assert!(check(200, Some("text/html"), None, None, Some("bytes 0-2/3")).is_err());
        for length in ["", "0", "+20", "3, 3", "65537", "999999999999999999999999"] {
            assert!(check(200, Some("text/html"), None, Some(length), None).is_err());
        }
    }

    #[test]
    fn body_must_be_nonempty_utf8_and_match_declared_length() {
        assert!(validate_body(b"<p>x", Some(4)).is_ok());
        assert!(validate_body(b"<p>x", None).is_ok());
        assert!(validate_body(b"<p>x", Some(5)).is_err());
        assert!(validate_body(b"<p>x", Some(3)).is_err());
        assert!(validate_body(b"", None).is_err());
        assert!(validate_body(&[0xff], Some(1)).is_err());
    }
}

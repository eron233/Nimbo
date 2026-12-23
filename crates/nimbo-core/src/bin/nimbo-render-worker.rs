//! Offline renderer process prototype. Only a trusted, compiled-in fixture is accepted.
//! This executable is NOT an OS sandbox or a general-purpose HTML renderer.
#![deny(unsafe_code)]

// Reuse the laboratory's Windows token and job adapters.
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../../../experiments/js/src/windows_identity.rs"]
mod windows_identity;
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../../../experiments/js/src/windows_limits.rs"]
mod windows_limits;

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_mitigations {
    use std::{ffi::c_void, io, mem::size_of};

    const SYSTEM_CALL_DISABLE_POLICY: i32 = 4;
    const DISALLOW_WIN32K_SYSTEM_CALLS: u32 = 1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessMitigationPolicy(
            process: *mut c_void,
            policy: i32,
            buffer: *mut c_void,
            size: usize,
        ) -> i32;
    }

    pub fn require_win32k_lockdown() -> io::Result<()> {
        let mut flags = 0_u32;
        // SAFETY: the policy record is one DWORD and the pseudo-handle is valid
        // for querying the current process.
        if unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                SYSTEM_CALL_DISABLE_POLICY,
                (&mut flags as *mut u32).cast(),
                size_of::<u32>(),
            )
        } == 0 {
            return Err(io::Error::last_os_error());
        }
        if flags & DISALLOW_WIN32K_SYSTEM_CALLS == 0 {
            return Err(io::Error::other("Renderer Win32k lockdown was not confirmed"));
        }
        Ok(())
    }
}

use nimbo_core::{dom, raster};
use std::io::{self, Read, Write};

const FIXTURE: &[u8] = nimbo_core::dom::TRANSPORT_FIXTURE.as_bytes();
const WIDTH: u32 = raster::LAB_WIDTH;
const HEIGHT: u32 = raster::LAB_HEIGHT;
const INPUT_SIZE: usize = 8 + FIXTURE.len();

fn render(frame: &[u8], scroll_y: u32) -> Result<raster::Viewport, String> {
    if frame.len() != INPUT_SIZE || &frame[..4] != b"NHT1" ||
        frame[4..8] != (FIXTURE.len() as u32).to_le_bytes() ||
        &frame[8..] != FIXTURE {
        return Err("invalid offline fixture frame".into());
    }
    let html = std::str::from_utf8(&frame[8..]).map_err(|_| "invalid fixture encoding")?;
    let doc = dom::parse_styled_html5(html).map_err(|e| format!("Styled HTML: {e:?}"))?;
    raster::outline_document_viewport(&doc, &nimbo_core::style::Sheet::default(), WIDTH, HEIGHT, scroll_y)
        .map_err(|e| format!("Raster: {e:?}"))
}

fn write_pixels(viewport: &raster::Viewport, include_scroll: bool, mut out: impl Write) -> io::Result<()> {
    let surface = &viewport.surface;
    out.write_all(if include_scroll { b"NRV3" } else { b"NRP1" })?;
    out.write_all(&surface.width().to_le_bytes())?;
    out.write_all(&surface.height().to_le_bytes())?;
    if include_scroll {
        out.write_all(&viewport.scroll_y.to_le_bytes())?;
        out.write_all(&viewport.max_scroll_y.to_le_bytes())?;
    }
    // Fixed-size buffer, no full duplicate pixel allocation.
    let mut chunk = [0u8; 4096];
    for pixels in surface.pixels().chunks(chunk.len() / 4) {
        for (pixel, bytes) in pixels.iter().zip(chunk.chunks_exact_mut(4)) {
            bytes.copy_from_slice(&pixel.to_le_bytes());
        }
        out.write_all(&chunk[..pixels.len() * 4])?;
    }
    if include_scroll { viewport.write_lab_links(&mut out)?; }
    out.flush()
}

#[cfg(windows)]
fn prepare_isolated_renderer(expected_sid: &str) -> Result<windows_limits::ResourceJob, String> {
    windows_identity::require_capability_free_appcontainer(expected_sid)
        .map_err(|_| "AppContainer identity was not confirmed")?;
    windows_mitigations::require_win32k_lockdown().map_err(|e| e.to_string())?;
    windows_limits::install().map_err(|e| e.to_string())
}

#[cfg(windows)]
fn isolated_fixture(expected_sid: &str) -> Result<(), String> {
    let _job = prepare_isolated_renderer(expected_sid)?;
    let mut frame = b"NHT1".to_vec();
    frame.extend_from_slice(&(FIXTURE.len() as u32).to_le_bytes());
    frame.extend_from_slice(FIXTURE);
    let surface = render(&frame, 0)?.surface;
    if surface.pixels().first() != Some(&0x00ffff) || surface.width() != WIDTH || surface.height() != HEIGHT ||
        !surface.pixels().contains(&0xff0000) {
        return Err("Isolated renderer fixture did not produce expected pixels".into());
    }
    // Exit status is the only output: no inherited handles or external content.
    Ok(())
}

#[cfg(windows)]
fn verify_ipc_input_path_denied() -> Result<(), String> {
    use std::{fs::OpenOptions, path::Path};
    // The broker stages the executable inside launch/ and the input alongside
    // that directory. The AppContainer receives only a read handle to the file.
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let scratch = executable.parent().and_then(Path::parent)
        .ok_or("Isolated transport fixture directory is missing")?;
    let input = scratch.join("fixture-input");
    for (access, options) in [
        ("read", OpenOptions::new().read(true).clone()),
        ("write", OpenOptions::new().write(true).clone()),
    ] {
        match options.open(&input) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(format!("Fixture pathname {access} denial not established: {error}")),
            Ok(_) => return Err(format!("Fixture pathname unexpectedly permits {access}")),
        }
    }
    Ok(())
}

fn render_stdio_fixture(scroll_y: u32, include_scroll: bool) -> Result<(), String> {
    let mut frame = Vec::with_capacity(INPUT_SIZE + 1);
    io::stdin().lock().take((INPUT_SIZE + 1) as u64).read_to_end(&mut frame)
        .map_err(|e| e.to_string())?;
    let viewport = render(&frame, scroll_y)?;
    write_pixels(&viewport, include_scroll, io::stdout().lock()).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn loopback_probe_address(address: &str) -> Option<std::net::SocketAddr> {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    let address: SocketAddr = address.parse().ok()?;
    if address.port() == 0 { return None; }
    let allowed = match address {
        SocketAddr::V4(address) => *address.ip() == Ipv4Addr::LOCALHOST,
        SocketAddr::V6(address) => *address.ip() == Ipv6Addr::LOCALHOST
            && address.scope_id() == 0 && address.flowinfo() == 0,
    };
    allowed.then_some(address)
}

#[cfg(windows)]
fn run_loopback_probe(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u8, String> {
    use std::{net::TcpStream, time::Duration};

    let sid = args.next().ok_or("Missing expected identity")?;
    let address = args.next().and_then(|address| loopback_probe_address(address.to_str()?))
        .ok_or("Expected a numeric loopback socket address")?;
    if args.next().is_some() { return Err("Unexpected argument".into()); }

    let _job = prepare_isolated_renderer(sid.to_str().ok_or("Invalid identity encoding")?)?;

    let code = match TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
        Ok(_) => 15,
        Err(error) => match error.kind() {
            io::ErrorKind::PermissionDenied => 0,
            io::ErrorKind::TimedOut => 16,
            io::ErrorKind::ConnectionRefused => 17,
            _ => 18,
        },
    };
    Ok(code)
}

fn main() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        let mode = args.next();
        if mode.as_deref() == Some(std::ffi::OsStr::new("--isolated-loopback-probe")) {
            let code = run_loopback_probe(args)?;
            if code != 0 { std::process::exit(i32::from(code)); }
            return Ok(());
        }
        let viewport = mode.as_deref() == Some(std::ffi::OsStr::new("--isolated-viewport-ipc"));
        let ipc = viewport || mode.as_deref() == Some(std::ffi::OsStr::new("--isolated-fixture-ipc"));
        if ipc || mode.is_some_and(|arg| arg == "--isolated-fixture-smoke") {
            let sid = args.next().ok_or("Missing expected identity")?;
            let sid = sid.to_str().ok_or("Invalid identity encoding")?;
            if ipc {
                let scroll_y = read_scroll_offset(args)?;
                let _job = prepare_isolated_renderer(sid)?;
                verify_ipc_input_path_denied()?;
                return render_stdio_fixture(scroll_y, viewport);
            }
            if args.next().is_some() { return Err("Unexpected argument".into()); }
            return isolated_fixture(sid);
        }
    }
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    let viewport = match mode.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--offline-fixture") => false,
        Some("--offline-viewport") => true,
        _ => return Err("usage: nimbo-render-worker --offline-fixture|--offline-viewport [--scroll-y pixels]".into()),
    };
    render_stdio_fixture(read_scroll_offset(args)?, viewport)
}

fn read_scroll_offset(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<u32, String> {
    match args.next() {
        None => return Ok(0),
        Some(option) if option == "--scroll-y" => {}
        Some(_) => return Err("Unexpected renderer option".into()),
    }
    let offset = args.next()
        .and_then(|value| value.to_str()?.parse::<u32>().ok())
        .filter(|offset| *offset <= raster::MAX_SIDE)
        .ok_or("Invalid renderer scroll offset")?;
    if args.next().is_some() { return Err("Unexpected renderer option".into()); }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut frame = b"NHT1".to_vec();
        frame.extend_from_slice(&(FIXTURE.len() as u32).to_le_bytes());
        frame.extend_from_slice(FIXTURE);
        frame
    }

    #[cfg(windows)]
    #[test]
    fn network_diagnostic_accepts_only_the_exact_numeric_loopback_hosts() {
        for endpoint in ["127.0.0.1:12345", "[::1]:12345"] {
            assert!(loopback_probe_address(endpoint).is_some());
        }
        for endpoint in [
            "127.0.0.1:0", "127.0.0.2:12345", "[::ffff:127.0.0.1]:12345",
            "[::1%1]:12345", "192.0.2.1:12345", "localhost:12345",
        ] {
            assert!(loopback_probe_address(endpoint).is_none(), "{endpoint}");
        }
    }

    #[test]
    fn encodes_exact_geometry_and_pixel_count() {
        let viewport = render(&fixture(), 0).unwrap();
        let mut bytes = Vec::new();
        write_pixels(&viewport, false, &mut bytes).unwrap();
        assert_eq!(&bytes[..4], b"NRP1");
        assert_eq!(&bytes[12..16], &0x00ffffu32.to_le_bytes());
        assert_eq!(&bytes[4..8], &WIDTH.to_le_bytes());
        assert_eq!(&bytes[8..12], &HEIGHT.to_le_bytes());
        assert_eq!(bytes.len(), 12 + WIDTH as usize * HEIGHT as usize * 4);
        assert!(bytes[12..].chunks_exact(4).any(|p| p == 0xff0000u32.to_le_bytes()));
    }

    #[test]
    fn rejects_all_other_fixtures_and_invalid_framing() {
        let good = fixture();
        assert!(render(&good[..good.len()-1], 0).is_err());
        let mut extra = good.clone();
        extra.push(0);
        assert!(render(&extra, 0).is_err());
        let mut bad = good.clone();
        bad[4] ^= 1;
        assert!(render(&bad, 0).is_err());
        let mut changed = good;
        changed[8] = b'x';
        assert!(render(&changed, 0).is_err());
    }
}

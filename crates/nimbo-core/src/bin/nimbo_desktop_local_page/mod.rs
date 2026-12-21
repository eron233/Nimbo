// Opt-in offline laboratory fixture. No caller-supplied IP, port, route, or HTML.
use nimbo_core::{dom, raster, style::Sheet};
use std::{io::{Read, Write}, net::{Ipv4Addr, Shutdown, TcpListener, TcpStream}, time::Duration};

pub const MARKER: &str = "Nimbo HTTP local";
const HTML: &str = "<div class='card'><p id='status'>Nimbo HTTP local</p></div>";
const REQUEST: &[u8] = b"GET /fixture HTTP/1.0\r\n\r\n";
const LIMIT: Duration = Duration::from_secs(2);

fn exchange() -> std::io::Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let mut client = TcpStream::connect_timeout(&listener.local_addr()?, LIMIT)?;
    client.set_read_timeout(Some(LIMIT))?;
    client.set_write_timeout(Some(LIMIT))?;
    let (mut server, peer) = listener.accept()?;
    if peer != client.local_addr()? {
        return Err(std::io::Error::other("Unexpected laboratory socket peer"));
    }
    server.set_read_timeout(Some(LIMIT))?;
    server.set_write_timeout(Some(LIMIT))?;
    client.write_all(REQUEST)?;
    let mut received = [0; REQUEST.len()];
    server.read_exact(&mut received)?;
    if received.as_slice() != REQUEST {
        return Err(std::io::Error::other("Unexpected laboratory request"));
    }
    let response = format!("HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{HTML}", HTML.len());
    server.write_all(response.as_bytes())?;
    server.shutdown(Shutdown::Write)?;
    let mut readback = String::new();
    client.take(4097).read_to_string(&mut readback)?;
    if readback != response {
        return Err(std::io::Error::other("Unexpected laboratory response"));
    }
    let (_, body) = readback.split_once("\r\n\r\n").ok_or_else(|| std::io::Error::other("Missing laboratory body"))?;
    Ok(body.to_owned())
}

pub fn load() -> Result<dom::Document, String> {
    let body = exchange().map_err(|e| format!("Local HTTP laboratory: {e}"))?;
    dom::parse(&body).map_err(|e| format!("Local HTML laboratory: {e:?}"))
}

pub fn render(doc: &dom::Document, width: u32, height: u32) -> Result<raster::Surface, raster::RasterError> {
    let css = Sheet::parse(".card{margin:4px;padding:2px;background-color:#ffffff}p{color:#ff0000}")
        .map_err(|_| raster::RasterError::InvalidDocument)?;
    raster::document_scene(doc, &css, width, height)
}

 
// Explicit native smoke only. The sibling binary must come from the same trusted build.
// No public response, caller-supplied path, URL, or HTML is accepted here.
pub fn load_transport_fixture() -> Result<dom::Document, String> {
    use std::{process::{Command, Stdio}, sync::mpsc, thread, time::Instant};
    const FIXTURE: &str = "<div><p id='status'>Nimbo transport fixture</p></div>";
    const FRAME_LIMIT: usize = 4096 + 8;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?
        .with_file_name("nimbo-network-probe.exe");
    let start = Instant::now();
    let mut child = Command::new(exe).arg("--fixture-frame")
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|e| format!("Transport fixture spawn: {e}"))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill(); let _ = child.wait();
        return Err("Missing transport pipe".into());
    };
    let (tx, rx) = mpsc::sync_channel(1);
    if thread::Builder::new().spawn(move || {
        let mut frame = Vec::new();
        let result = stdout.take((FRAME_LIMIT + 1) as u64).read_to_end(&mut frame);
        let _ = tx.send(result.map(|_| frame));
    }).is_err() {
        let _ = child.kill(); let _ = child.wait();
        return Err("Transport fixture reader failed".into());
    }
    let frame = loop {
        if start.elapsed() >= LIMIT {
            let _ = child.kill(); let _ = child.wait();
            return Err("Transport fixture timed out".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                break rx.recv_timeout(LIMIT.saturating_sub(start.elapsed()))
                    .map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
            }
            Ok(Some(_)) => return Err("Transport fixture failed".into()),
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(e) => {
                let _ = child.kill(); let _ = child.wait();
                return Err(e.to_string());
            }
        }
    };
    if frame.len() != FIXTURE.len() + 8 || &frame[..4] != b"NHT1" ||
        frame[4..8] != (FIXTURE.len() as u32).to_le_bytes() ||
        &frame[8..] != FIXTURE.as_bytes() {
        return Err("Unexpected transport fixture frame".into());
    }
    dom::parse(FIXTURE).map_err(|e| format!("Transport fixture DOM: {e:?}"))
}

// Offline two-process path. The trusted sibling binaries accept only compiled-in fixtures.
// Input is smaller than a pipe buffer, output is read concurrently and capped.
pub fn load_worker_surface() -> Result<raster::Surface, String> {
    use std::process::{Command, Stdio};
    const FRAME: &[u8] = b"<div><p id='status'>Nimbo transport fixture</p></div>";
    const LIMIT_BYTES: usize = 12 + 256 * 64 * 4;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Reuse the existing bounded transport fixture loader's protocol by collecting
    // the exact synthetic transport frame, without parsing HTML in the desktop.
    let transport = Command::new(exe.with_file_name("nimbo-network-probe.exe"))
        .arg("--fixture-frame").stdin(Stdio::null()).stdout(Stdio::piped())
        .stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let frame = bounded_output(transport, 8 + FRAME.len())?;
    if frame.len() != 8 + FRAME.len() || &frame[..4] != b"NHT1" ||
        frame[4..8] != (FRAME.len() as u32).to_le_bytes() || &frame[8..] != FRAME {
        return Err("Unexpected transport fixture frame".into());
    }
    let mut renderer = Command::new(exe.with_file_name("nimbo-render-worker.exe"))
        .arg("--offline-fixture").stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let input = renderer.stdin.take().ok_or_else(|| std::io::Error::other("Missing renderer input"))
        .and_then(|mut stdin| stdin.write_all(&frame));
    if let Err(e) = input {
        let _ = renderer.kill(); let _ = renderer.wait();
        return Err(e.to_string());
    }
    let pixels = bounded_output(renderer, LIMIT_BYTES)?;
    raster::Surface::from_lab_renderer_frame(&pixels).map_err(|e| format!("Worker pixels: {e:?}"))
}

fn bounded_output(mut child: std::process::Child, maximum: usize) -> Result<Vec<u8>, String> {
    use std::{sync::mpsc, thread, time::Instant};
    let start = Instant::now();
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill(); let _ = child.wait();
        return Err("Missing worker output".into());
    };
    let (tx, rx) = mpsc::sync_channel(1);
    if thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.take((maximum + 1) as u64).read_to_end(&mut bytes);
        let _ = tx.send(result.map(|_| bytes));
    }).is_err() {
        let _ = child.kill(); let _ = child.wait();
        return Err("Worker output reader failed".into());
    }
    loop {
        if start.elapsed() >= LIMIT {
            let _ = child.kill(); let _ = child.wait();
            return Err("Worker output timeout".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                let bytes = rx.recv_timeout(LIMIT.saturating_sub(start.elapsed()))
                    .map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                if bytes.len() > maximum { return Err("Worker output limit exceeded".into()); }
                return Ok(bytes);
            }
            Ok(Some(_)) => return Err("Worker failed".into()),
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(e) => {
                let _ = child.kill(); let _ = child.wait();
                return Err(e.to_string());
            }
        }
    }
}

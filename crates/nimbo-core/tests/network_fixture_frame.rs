//! Offline integration test. Does not grant a renderer network access.
use nimbo_core::{dom, raster};
use std::process::{Command, Stdio};

const LIMIT: usize = 4096;
const FIXTURE: &str = dom::TRANSPORT_FIXTURE;

// This test-only protocol accepts exactly one known synthetic fixture.
// It is not an IPC authorization boundary or a public response parser.
fn fixture_body(frame: &[u8]) -> Result<&str, &'static str> {
    if frame.len() < 8 || &frame[..4] != b"NHT1" {
        return Err("bad frame header");
    }
    let len = u32::from_le_bytes(frame[4..8].try_into().map_err(|_| "bad length")?) as usize;
    if len > LIMIT || frame.len() - 8 != len {
        return Err("bad frame length");
    }
    let body = std::str::from_utf8(&frame[8..]).map_err(|_| "bad encoding")?;
    if body != FIXTURE {
        return Err("unexpected fixture");
    }
    Ok(body)
}

#[test]
fn separate_transport_process_to_dom_and_pixels() {
    let output = Command::new(env!("CARGO_BIN_EXE_nimbo-network-probe"))
        .arg("--fixture-frame")
        .stdin(Stdio::null())
        .output()
        .expect("start trusted local fixture executable");
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let html = fixture_body(&output.stdout).unwrap();
    let document = dom::parse_styled_html5(html).unwrap();
    assert_eq!(document.display_text(), "Nimbo transmissão local\r\nSobre");
    let pixels = raster::document_scene(&document, &nimbo_core::style::Sheet::default(), 256, 64).unwrap();
    assert_eq!(pixels.pixels()[0], 0x00ffff);
    assert!(pixels.pixels().contains(&0xff0000));
}

#[test]
fn rejects_truncated_oversized_and_unexpected_payloads() {
    let frame = |body: &[u8]| {
        let mut bytes = b"NHT1".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(body);
        bytes
    };
    let valid = frame(FIXTURE.as_bytes());
    assert_eq!(fixture_body(&valid), Ok(FIXTURE));
    assert!(fixture_body(&valid[..valid.len()-1]).is_err());
    let mut extra = valid.clone();
    extra.push(0);
    assert!(fixture_body(&extra).is_err());
    let mut wrong = valid.clone();
    wrong[0] = b'X';
    assert!(fixture_body(&wrong).is_err());
    assert!(fixture_body(&frame(&vec![b'x'; LIMIT+1])).is_err());
    assert!(fixture_body(&frame(b"<p>different</p>")).is_err());
    assert!(fixture_body(&frame(&[0xff])).is_err());
}

#[cfg(windows)]
#[test]
fn https_response_ipc_preserves_the_complete_local_body() {
    let output = Command::new(env!("CARGO_BIN_EXE_nimbo-network-probe"))
        .arg("--probe-response-smoke")
        .stdin(Stdio::null())
        .output()
        .expect("run synthetic response IPC test");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Nimbo HTTPS response IPC preserved the local HTML fixture: passed"
    );
}

#[cfg(windows)]
#[test]
fn https_watchdog_terminates_a_stalled_local_child() {
    let output = Command::new(env!("CARGO_BIN_EXE_nimbo-network-probe"))
        .arg("--probe-watchdog-smoke")
        .stdin(Stdio::null())
        .output()
        .expect("run synthetic deadline test");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Nimbo HTTPS watchdog terminated the local fixture: passed"
    );
}

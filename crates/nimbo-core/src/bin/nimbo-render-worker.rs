//! Offline renderer process prototype. Only a trusted, compiled-in fixture is accepted.
//! This executable is NOT an OS sandbox or a general-purpose HTML renderer.
#![deny(unsafe_code)]

// Reuse the laboratory's audited-in-CI Windows adapters; no new OS bindings here.
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../../../experiments/js/src/windows_identity.rs"]
mod windows_identity;
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../../../../experiments/js/src/windows_limits.rs"]
mod windows_limits;

use nimbo_core::{dom, raster, style::Sheet};
use std::io::{self, Read, Write};

const FIXTURE: &[u8] = b"<div><p id='status'>Nimbo transport fixture</p></div>";
const WIDTH: u32 = 256;
const HEIGHT: u32 = 64;
const INPUT_SIZE: usize = 8 + FIXTURE.len();

fn render(frame: &[u8]) -> Result<raster::Surface, String> {
    if frame.len() != INPUT_SIZE || &frame[..4] != b"NHT1" ||
        frame[4..8] != (FIXTURE.len() as u32).to_le_bytes() ||
        &frame[8..] != FIXTURE {
        return Err("invalid offline fixture frame".into());
    }
    let html = std::str::from_utf8(&frame[8..]).map_err(|_| "invalid fixture encoding")?;
    let doc = dom::parse(html).map_err(|e| format!("DOM: {e:?}"))?;
    let css = Sheet::parse("p{color:#ff0000}").map_err(|e| format!("CSS: {e:?}"))?;
    raster::document_scene(&doc, &css, WIDTH, HEIGHT).map_err(|e| format!("Raster: {e:?}"))
}

fn write_pixels(surface: &raster::Surface, mut out: impl Write) -> io::Result<()> {
    out.write_all(b"NRP1")?;
    out.write_all(&surface.width().to_le_bytes())?;
    out.write_all(&surface.height().to_le_bytes())?;
    // Fixed-size buffer, no full duplicate pixel allocation.
    let mut chunk = [0u8; 4096];
    for pixels in surface.pixels().chunks(chunk.len() / 4) {
        for (pixel, bytes) in pixels.iter().zip(chunk.chunks_exact_mut(4)) {
            bytes.copy_from_slice(&pixel.to_le_bytes());
        }
        out.write_all(&chunk[..pixels.len() * 4])?;
    }
    out.flush()
}

#[cfg(windows)]
fn isolated_fixture(expected_sid: &str) -> Result<(), String> {
    windows_identity::require_capability_free_appcontainer(expected_sid)
        .map_err(|_| "AppContainer identity was not confirmed")?;
    let _job = windows_limits::install().map_err(|e| e.to_string())?;
    let mut frame = b"NHT1".to_vec();
    frame.extend_from_slice(&(FIXTURE.len() as u32).to_le_bytes());
    frame.extend_from_slice(FIXTURE);
    let surface = render(&frame)?;
    if surface.width() != WIDTH || surface.height() != HEIGHT ||
        !surface.pixels().contains(&0xff0000) {
        return Err("Isolated renderer fixture did not produce expected pixels".into());
    }
    // Exit status is the only output: no inherited handles or external content.
    Ok(())
}

fn main() -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|arg| arg == "--isolated-fixture-smoke") {
            let sid = args.next().ok_or("Missing expected identity")?;
            if args.next().is_some() { return Err("Unexpected argument".into()); }
            return isolated_fixture(sid.to_str().ok_or("Invalid identity encoding")?);
        }
    }
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|a| a == "--offline-fixture") || args.next().is_some() {
        return Err("usage: nimbo-render-worker --offline-fixture".into());
    }
    let mut frame = Vec::with_capacity(INPUT_SIZE + 1);
    io::stdin().lock().take((INPUT_SIZE + 1) as u64).read_to_end(&mut frame)
        .map_err(|e| e.to_string())?;
    let surface = render(&frame)?;
    write_pixels(&surface, io::stdout().lock()).map_err(|e| e.to_string())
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

    #[test]
    fn encodes_exact_geometry_and_pixel_count() {
        let surface = render(&fixture()).unwrap();
        let mut bytes = Vec::new();
        write_pixels(&surface, &mut bytes).unwrap();
        assert_eq!(&bytes[..4], b"NRP1");
        assert_eq!(&bytes[4..8], &WIDTH.to_le_bytes());
        assert_eq!(&bytes[8..12], &HEIGHT.to_le_bytes());
        assert_eq!(bytes.len(), 12 + WIDTH as usize * HEIGHT as usize * 4);
        assert!(bytes[12..].chunks_exact(4).any(|p| p == 0xff0000u32.to_le_bytes()));
    }

    #[test]
    fn rejects_all_other_fixtures_and_invalid_framing() {
        let good = fixture();
        assert!(render(&good[..good.len()-1]).is_err());
        let mut extra = good.clone();
        extra.push(0);
        assert!(render(&extra).is_err());
        let mut bad = good.clone();
        bad[4] ^= 1;
        assert!(render(&bad).is_err());
        let mut changed = good;
        changed[8] = b'x';
        assert!(render(&changed).is_err());
    }
}

//! Test-only pipeline using two trusted executables from the same Cargo build.
//! No online requests; neither process has OS-enforced sandboxing in this test.
use std::{io::Write, process::{Command, Stdio}};
use nimbo_core::raster::Surface;

const WIDTH: usize = 256;
const HEIGHT: usize = 64;

#[test]
fn transport_to_renderer_returns_pixels_without_host_html_parsing() {
    let transport = Command::new(env!("CARGO_BIN_EXE_nimbo-network-probe"))
        .arg("--fixture-frame").stdin(Stdio::null()).output().unwrap();
    assert!(transport.status.success());
    assert!(transport.stdout.len() < 4096);
    let mut renderer = Command::new(env!("CARGO_BIN_EXE_nimbo-render-worker"))
        .arg("--offline-fixture")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    renderer.stdin.take().unwrap().write_all(&transport.stdout).unwrap();
    let output = renderer.wait_with_output().unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout.len(), 12 + WIDTH * HEIGHT * 4);
    assert_eq!(&output.stdout[..4], b"NRP1");
    assert_eq!(u32::from_le_bytes(output.stdout[4..8].try_into().unwrap()), WIDTH as u32);
    assert_eq!(u32::from_le_bytes(output.stdout[8..12].try_into().unwrap()), HEIGHT as u32);
    let surface = Surface::from_lab_renderer_frame(&output.stdout).unwrap();
    assert_eq!(surface.width(), WIDTH as u32);
    assert_eq!(surface.height(), HEIGHT as u32);
    assert!(surface.pixels().contains(&0xff0000));
}

#[test]
fn renderer_rejects_non_fixture_input_without_pixel_output() {
    let mut renderer = Command::new(env!("CARGO_BIN_EXE_nimbo-render-worker"))
        .arg("--offline-fixture").stdin(Stdio::piped()).stdout(Stdio::piped())
        .stderr(Stdio::piped()).spawn().unwrap();
    renderer.stdin.take().unwrap().write_all(b"not a fixture").unwrap();
    let output = renderer.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn desktop_decoder_rejects_invalid_pixel_frames() {
    let mut frame = b"NRP1".to_vec();
    frame.extend_from_slice(&(WIDTH as u32).to_le_bytes());
    frame.extend_from_slice(&(HEIGHT as u32).to_le_bytes());
    frame.resize(12 + WIDTH * HEIGHT * 4, 0);
    assert!(Surface::from_lab_renderer_frame(&frame).is_ok());
    assert!(Surface::from_lab_renderer_frame(&frame[..frame.len()-1]).is_err());
    let mut extra = frame.clone();
    extra.push(0);
    assert!(Surface::from_lab_renderer_frame(&extra).is_err());
    let mut magic = frame.clone();
    magic[0] = b'X';
    assert!(Surface::from_lab_renderer_frame(&magic).is_err());
    let mut geometry = frame.clone();
    geometry[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Surface::from_lab_renderer_frame(&geometry).is_err());
    frame[15] = 1;
    assert!(Surface::from_lab_renderer_frame(&frame).is_err());
}

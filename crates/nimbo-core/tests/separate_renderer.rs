//! Test-only pipeline using two trusted executables from the same Cargo build.
//! No online requests; neither process has OS-enforced sandboxing in this test.
use std::{io::Write, process::{Command, Stdio}};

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
    assert!(output.stdout[12..].chunks_exact(4).any(|p| p == 0xff0000u32.to_le_bytes()));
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

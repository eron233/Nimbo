//! Windows acceptance test: test-only HTTP loopback and production renderer.
#![cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod fixture { include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/loopback_page.rs")); }

#[test]
fn renders_a_static_page_received_over_local_http() {
    let surface = fixture::received_page_surface();
    assert_eq!(surface.pixel(0, 0), Some(0xf1f5f9));
    assert_eq!(surface.pixel(4, 4), Some(0xffffff));
    assert!(surface.pixels().contains(&0xff0000));
}

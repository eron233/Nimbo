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
    assert_eq!(surface.pixels()[0], 0x00ffff);
    assert_eq!(surface.pixel(2, 2), Some(0xff00ff));
    assert_eq!(surface.pixel(6, 2), Some(0x007f7f));
    assert!(surface.pixels().contains(&0xff0000));
    let without_accent = nimbo_core::dom::TRANSPORT_FIXTURE.replace('ã', "a");
    let plain = nimbo_core::dom::parse_styled_html5(&without_accent).unwrap();
    let plain = nimbo_core::raster::outline_document_scene(
        &plain, &nimbo_core::style::Sheet::default(), WIDTH as u32, HEIGHT as u32,
    ).unwrap();
    assert_ne!(surface.pixels(), plain.pixels(), "the IPC glyph must retain its accent");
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
fn renderer_clips_scrolled_frames_to_the_requested_viewport() {
    let transport = Command::new(env!("CARGO_BIN_EXE_nimbo-network-probe"))
        .arg("--fixture-frame").stdin(Stdio::null()).output().unwrap();
    assert!(transport.status.success());
    let render = |offset: &str| {
        let mut renderer = Command::new(env!("CARGO_BIN_EXE_nimbo-render-worker"))
            .args(["--offline-fixture", "--scroll-y", offset])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().unwrap();
        renderer.stdin.take().unwrap().write_all(&transport.stdout).unwrap();
        renderer.wait_with_output().unwrap()
    };
    let doc = nimbo_core::dom::parse_styled_html5(nimbo_core::dom::TRANSPORT_FIXTURE).unwrap();
    let full = nimbo_core::raster::outline_document_scene(
        &doc, &nimbo_core::style::Sheet::default(), WIDTH as u32, 256,
    ).unwrap();
    let output = render("4");
    assert!(output.status.success());
    let moved = Surface::from_lab_renderer_frame(&output.stdout).unwrap();
    assert_eq!(moved.pixels(), &full.pixels()[4 * WIDTH..(4 + HEIGHT) * WIDTH]);

    let output = render("4096");
    assert!(output.status.success());
    let bottom = Surface::from_lab_renderer_frame(&output.stdout).unwrap();
    assert_eq!(bottom.pixel(0, HEIGHT as u32 - 1), Some(0x117744));
    assert!(!bottom.pixels().contains(&0xff0000));

    let rejected = render("4097");
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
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

#[test]
fn viewport_decoder_checks_scroll_bounds_against_the_request() {
    use nimbo_core::raster::{Viewport, LAB_VIEWPORT_FRAME_SIZE, MAX_SIDE};
    let mut frame = b"NRV1".to_vec();
    frame.extend_from_slice(&(WIDTH as u32).to_le_bytes());
    frame.extend_from_slice(&(HEIGHT as u32).to_le_bytes());
    frame.extend_from_slice(&20_u32.to_le_bytes());
    frame.extend_from_slice(&20_u32.to_le_bytes());
    frame.resize(LAB_VIEWPORT_FRAME_SIZE, 0);
    assert_eq!(Viewport::from_lab_viewport_frame(&frame, 30).unwrap().scroll_y, 20);
    assert!(Viewport::from_lab_viewport_frame(&frame, 10).is_err());
    assert!(Viewport::from_lab_viewport_frame(&frame[..frame.len() - 1], 30).is_err());
    frame[16..20].copy_from_slice(&(MAX_SIDE + 1).to_le_bytes());
    assert!(Viewport::from_lab_viewport_frame(&frame, 20).is_err());
}

#[test]
fn viewport_decoder_rejects_unknown_link_actions_and_out_of_bounds_regions() {
    use nimbo_core::{desktop::LocalDestination, raster::{Viewport, LAB_VIEWPORT_FRAME_SIZE}};
    let mut frame = b"NRV2".to_vec();
    frame.extend_from_slice(&(WIDTH as u32).to_le_bytes());
    frame.extend_from_slice(&(HEIGHT as u32).to_le_bytes());
    frame.resize(LAB_VIEWPORT_FRAME_SIZE, 0);
    frame.extend_from_slice(&[1, 0, 2, 0, 3, 0, 10, 0, 8, 0, 3]);
    let viewport = Viewport::from_lab_viewport_frame(&frame, 0).unwrap();
    assert!(matches!(viewport.local_link_at(2, 3), Some(LocalDestination::About)));
    assert!(viewport.local_link_at(12, 3).is_none());
    let action = frame.len() - 1;
    frame[action] = 4;
    assert!(Viewport::from_lab_viewport_frame(&frame, 0).is_err());
    frame[action] = 3;
    frame[LAB_VIEWPORT_FRAME_SIZE + 6] = 255;
    assert!(Viewport::from_lab_viewport_frame(&frame, 0).is_err());
    frame.pop();
    assert!(Viewport::from_lab_viewport_frame(&frame, 0).is_err());
}

#[test]
fn only_visible_local_anchors_have_clickable_regions() {
    use nimbo_core::{desktop::LocalDestination, raster::outline_document_viewport, style::Sheet};
    let doc = nimbo_core::dom::parse_styled_html5(concat!(
        "<a href='https://example.invalid'>Network</a>",
        "<a href='javascript:ignored'>Script</a>",
        "<a href='nimbo://newtab' style='display:none'>Hidden</a>",
        "<a href='nimbo://about' style='display:block'><b>About</b></a>",
    )).unwrap();
    let view = outline_document_viewport(&doc, &Sheet::default(), 256, 64, 0).unwrap();
    assert!((0..256).all(|x| view.local_link_at(x, 0).is_none()));
    let destinations: Vec<_> = (1..64).flat_map(|y| (0..256).map(move |x| (x, y)))
        .filter_map(|(x, y)| view.local_link_at(x, y)).collect();
    assert!(!destinations.is_empty());
    assert!(destinations.into_iter().all(|destination| matches!(destination, LocalDestination::About)));
}

#[test]
fn keyboard_link_order_includes_anchors_below_the_viewport() {
    use nimbo_core::{desktop::LocalDestination, raster::outline_document_viewport, style::Sheet};
    let doc = nimbo_core::dom::parse_styled_html5(concat!(
        "<a href='nimbo://about'>First</a>",
        "<div style='min-height:80px'></div>",
        "<a href='nimbo://newtab'>Second</a><a href='nimbo://about'>Third</a>",
    )).unwrap();
    let sheet = Sheet::default();
    let viewport = outline_document_viewport(&doc, &sheet, 256, 64, 0).unwrap();
    let links = viewport.keyboard_links();
    assert_eq!(links.len(), 3);
    assert!(matches!(links[0].destination, LocalDestination::About));
    assert!(matches!(links[1].destination, LocalDestination::NewTab));
    assert!(matches!(links[2].destination, LocalDestination::About));
    assert!(viewport.focus_regions(0).next().is_some());
    assert!(viewport.focus_regions(1).next().is_none());
    let bottom = outline_document_viewport(&doc, &sheet, 256, 64, links[1].scroll_y).unwrap();
    assert!(bottom.focus_regions(1).next().is_some());
    assert!(bottom.focus_regions(2).next().is_some());
}

#[test]
fn viewport_decoder_rejects_forged_keyboard_link_indices_and_scroll_offsets() {
    use nimbo_core::raster::{Viewport, LAB_VIEWPORT_FRAME_SIZE};
    let mut frame = b"NRV3".to_vec();
    frame.extend_from_slice(&(WIDTH as u32).to_le_bytes());
    frame.extend_from_slice(&(HEIGHT as u32).to_le_bytes());
    frame.extend_from_slice(&4_u32.to_le_bytes());
    frame.extend_from_slice(&4_u32.to_le_bytes());
    frame.resize(LAB_VIEWPORT_FRAME_SIZE, 0);
    frame.extend_from_slice(&[1, 1, 4, 0, 0, 0, 3, 2, 0, 3, 0, 10, 0, 8, 0, 0]);
    let viewport = Viewport::from_lab_viewport_frame(&frame, 4).unwrap();
    assert_eq!(viewport.keyboard_links()[0].scroll_y, 4);
    assert_eq!(viewport.focus_regions(0).count(), 1);
    let index = frame.len() - 1;
    frame[index] = 1;
    assert!(Viewport::from_lab_viewport_frame(&frame, 4).is_err());
    frame[index] = 0;
    frame[LAB_VIEWPORT_FRAME_SIZE + 2] = 5;
    assert!(Viewport::from_lab_viewport_frame(&frame, 4).is_err());
}

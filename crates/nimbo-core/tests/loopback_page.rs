//! Windows acceptance test: test-only HTTP loopback transport, production parser and rasterizer.
#![cfg(all(target_os = "windows", target_arch = "x86_64"))]

use nimbo_core::{dom, raster, style::Sheet};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    time::Duration,
};

#[test]
fn renders_a_static_page_received_over_local_http() {
    const LIMIT: Duration = Duration::from_secs(5);
    const HTML: &str = "<div class='card'><p id='status'>Nimbo HTTP local</p></div>";
    const REQUEST: &[u8] = b"GET /fixture HTTP/1.0\r\n\r\n";

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = TcpStream::connect_timeout(&listener.local_addr().unwrap(), LIMIT).unwrap();
    client.set_read_timeout(Some(LIMIT)).unwrap();
    client.set_write_timeout(Some(LIMIT)).unwrap();
    let (mut server, peer) = listener.accept().unwrap();
    assert_eq!(peer.ip(), Ipv4Addr::LOCALHOST);
    server.set_read_timeout(Some(LIMIT)).unwrap();
    server.set_write_timeout(Some(LIMIT)).unwrap();

    client.write_all(REQUEST).unwrap();
    let mut received = [0; REQUEST.len()];
    server.read_exact(&mut received).unwrap();
    assert_eq!(received, REQUEST);
    write!(
        server,
        "HTTP/1.0 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{HTML}",
        HTML.len()
    ).unwrap();
    server.shutdown(Shutdown::Write).unwrap();

    let mut response = String::new();
    client.take(4097).read_to_string(&mut response).unwrap();
    assert!(response.len() <= 4096);
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.starts_with("HTTP/1.0 200 OK\r\n"));
    assert_eq!(body, HTML);

    let doc = dom::parse(body).unwrap();
    assert_eq!(doc.simple_text("status").unwrap(), "Nimbo HTTP local");
    let css = Sheet::parse(".card{margin:4px;padding:2px;background-color:#ffffff}p{color:#ff0000}").unwrap();
    let surface = raster::document_scene(&doc, &css, 128, 32).unwrap();
    assert_eq!(surface.pixel(0, 0), Some(0xf1f5f9));
    assert_eq!(surface.pixel(4, 4), Some(0xffffff));
    assert!(surface.pixels().contains(&0xff0000));
}

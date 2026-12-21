//! Opt-in offline laboratory fixture. No caller-supplied IP, port, route, or HTML.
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

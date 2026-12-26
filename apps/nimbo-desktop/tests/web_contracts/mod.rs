//! Controlled loopback compatibility contracts. These exercise the real
//! Servo WebView, not a mock browser. They are not WPT or public-web proof.
use super::{Bench, LIMIT};
use servo::{JSValue, LoadStatus};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use url::Url;

const HOME: &str = r#"<!doctype html><meta charset="utf-8"><title>web contract</title>
<form id="fixture" action="/submit" method="post">
<input name="fixture" value="nimbo local"><input name="amount" value="42">
</form>"#;
const JSON: &str = r#"{"answer":42}"#;
const POST_BODY: &str = "fixture=nimbo+local&amount=42";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
}

struct Fixture {
    base: String,
    seen: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let stop = stop.clone();
            let seen = seen.clone();
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => answer(stream, &seen),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(_) => break,
                    }
                }
            })
        };
        Self {
            base,
            seen,
            stop,
            worker: Some(worker),
        }
    }

    fn requested(&self, method: &str, path: &str, data: &[u8]) -> bool {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.method == method && r.path == path && r.body == data)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

// Small fixed fixtures, no document-root access or external requests.
fn answer(mut stream: TcpStream, seen: &Mutex<Vec<Request>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request = {
        let mut reader = BufReader::new((&mut stream).take(8192));
        let mut line = String::new();
        if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
            return;
        }
        let mut fields = line.split_whitespace();
        let (Some(method), Some(path)) = (fields.next(), fields.next()) else {
            return;
        };
        let (method, path) = (method.to_owned(), path.to_owned());
        let mut length = 0usize;
        let mut header_done = false;
        for _ in 0..64 {
            line.clear();
            if reader.read_line(&mut line).ok().unwrap_or(0) == 0 {
                return;
            }
            if line.trim_end().is_empty() {
                header_done = true;
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    let Ok(n) = value.trim().parse::<usize>() else {
                        return;
                    };
                    if n > 1024 {
                        return;
                    }
                    length = n;
                }
            }
        }
        if !header_done {
            return;
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        Request { method, path, body }
    };
    {
        let mut log = seen.lock().unwrap();
        if log.len() < 128 {
            log.push(request.clone());
        }
    }
    let (status, mime, headers, body) = match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => ("200 OK", "text/html", "", HOME),
        ("GET", "/json") | ("GET", "/denied") => ("200 OK", "application/json", "", JSON),
        ("GET", "/allowed") => (
            "200 OK",
            "application/json",
            "Access-Control-Allow-Origin: *\r\n",
            JSON,
        ),
        ("POST", "/submit") if request.body == POST_BODY.as_bytes() => (
            "200 OK",
            "text/html",
            "",
            "<!doctype html><title>form POST verified</title>",
        ),
        ("POST", "/submit") => (
            "400 Bad Request",
            "text/html",
            "",
            "<title>unexpected form data</title>",
        ),
        _ => ("404 Not Found", "text/plain", "", ""),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\n{headers}Cache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

pub(super) fn exercise(bench: &Bench) {
    let local = Fixture::start();
    let cross = Fixture::start();
    let view = bench
        .host
        .open(&bench.servo, Url::parse(&local.base).unwrap());
    bench.spin("controlled web fixture loaded", |_| {
        view.load_status() == LoadStatus::Complete
            && view.page_title().as_deref() == Some("web contract")
    });
    let cross_js = serde_json::to_string(&cross.base).unwrap();
    let script = format!(
        r#"
        window.compat = "pending";
        (async () => {{
            const same = await fetch('/json').then(r => r.json());
            let refused = false;
            try {{ await fetch({cross_js} + '/denied').then(r => r.json()); }}
            catch (_) {{ refused = true; }}
            const allowed = await fetch({cross_js} + '/allowed').then(r => r.json());
            window.compat = [same.answer, refused, allowed.answer].join(':');
        }})().catch(() => window.compat = 'error');
        0
    "#
    );
    bench.script(&view, &script);
    let start = Instant::now();
    loop {
        let result = bench.script(&view, "window.compat");
        if result == JSValue::String("42:true:42".into()) {
            break;
        }
        assert_eq!(
            result,
            JSValue::String("pending".into()),
            "Fetch/JSON/CORS contract failed"
        );
        assert!(start.elapsed() < LIMIT, "Fetch/JSON/CORS timed out");
    }
    assert!(local.requested("GET", "/json", b""));
    assert!(cross.requested("GET", "/denied", b""));
    assert!(cross.requested("GET", "/allowed", b""));
    println!("ok: same-origin Fetch JSON and explicit cross-origin CORS enforcement");

    // Small original WebAssembly module exports f() -> i32 constant 42.
    bench.script(
        &view,
        r#"
        window.wasmContract = 'pending';
        WebAssembly.instantiate(new Uint8Array([
            0,97,115,109,1,0,0,0,1,5,1,96,0,1,127,
            3,2,1,0,7,5,1,1,102,0,0,10,6,1,4,0,65,42,11
        ])).then(x => window.wasmContract = String(x.instance.exports.f()),
                  () => window.wasmContract = 'error');
        0
    "#,
    );
    let start = Instant::now();
    loop {
        let result = bench.script(&view, "window.wasmContract");
        if result == JSValue::String("42".into()) {
            break;
        }
        assert_eq!(
            result,
            JSValue::String("pending".into()),
            "WebAssembly execution failed"
        );
        assert!(start.elapsed() < LIMIT, "WebAssembly execution timed out");
    }
    println!("ok: actual WebAssembly module runs in the WebView");

    // Native form submission, not only JS constructing a synthetic response.
    bench.script(
        &view,
        "setTimeout(() => document.getElementById('fixture').submit(), 0); 0",
    );
    bench.spin("form POST rendered its response", |_| {
        view.load_status() == LoadStatus::Complete
            && view.page_title().as_deref() == Some("form POST verified")
    });
    assert!(local.requested("POST", "/submit", POST_BODY.as_bytes()));
    println!("ok: HTML form submitted expected URL-encoded body through Servo");
}

//! Test-only TLS contract through a real Servo WebView. The disposable root
//! is provided to this test process only, never to the OS or product profile.
use nimbo::engine::{Event, Host, ShieldRules};
use nimbo::shield::Shield;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use servo::{
    EventLoopWaker, JSValue, LoadStatus, Opts, Preferences, RenderingContext, Servo, ServoBuilder,
    SoftwareRenderingContext, WebView,
};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use url::Url;
use winit::dpi::PhysicalSize;

const LIMIT: Duration = Duration::from_secs(30);
const HTML: &str =
    "<!doctype html><title>Nimbo TLS fixture</title><p id='proof'>verified HTTPS</p>";

#[derive(Clone)]
struct Waker;
impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {}
}

struct Fixture {
    port: u16,
    accepted: Arc<AtomicUsize>,
    paths: Arc<Mutex<Vec<String>>>,
    trace: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let cert = CertificateDer::from(include_bytes!("loopback-leaf.der").to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            include_bytes!("loopback-key.pk8").to_vec(),
        ));
        let config = Arc::new(
            ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::aws_lc_rs::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
        );
        let accepted = Arc::new(AtomicUsize::new(0));
        let paths = Arc::new(Mutex::new(Vec::new()));
        let trace = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let accepted = accepted.clone();
            let paths = paths.clone();
            let stop = stop.clone();
            let trace = trace.clone();
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let id = accepted.fetch_add(1, Ordering::AcqRel) + 1;
                            record(&trace, format!("connection {id} accepted"));
                            answer(stream, config.clone(), &paths, &trace, id);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(error) => {
                            record(&trace, format!("listener error: {:?}", error.kind()));
                            break;
                        }
                    }
                }
            })
        };
        Self {
            port,
            accepted,
            paths,
            trace,
            stop,
            worker: Some(worker),
        }
    }
    fn diagnostics(&self) {
        eprintln!(
            "TLS fixture accepted={}; trace={:?}",
            self.accepted.load(Ordering::Acquire),
            self.trace.lock().unwrap()
        );
    }
    fn requested(&self, path: &str) -> bool {
        self.paths.lock().unwrap().iter().any(|p| p == path)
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

fn record(trace: &Mutex<Vec<String>>, event: String) {
    let mut trace = trace.lock().unwrap();
    if trace.len() < 64 {
        trace.push(event);
    }
}

fn answer(
    stream: TcpStream,
    config: Arc<ServerConfig>,
    paths: &Mutex<Vec<String>>,
    trace: &Mutex<Vec<String>>,
    id: usize,
) {
    // An accepted WinSock socket may inherit its listener's nonblocking
    // mode; timeouts do not change that mode.
    if let Err(error) = stream
        .set_nonblocking(false)
        .and_then(|_| stream.set_read_timeout(Some(Duration::from_secs(2))))
        .and_then(|_| stream.set_write_timeout(Some(Duration::from_secs(2))))
    {
        record(trace, format!("connection {id} socket setup: {error}"));
        return;
    }
    let conn = match ServerConnection::new(config) {
        Ok(conn) => conn,
        Err(error) => {
            record(trace, format!("connection {id} TLS setup: {error}"));
            return;
        }
    };
    let mut tls = StreamOwned::new(conn, stream);
    // Complete TLS first, so a failed certificate handshake is distinguishable
    // from an authenticated connection whose HTTP request never arrived.
    let handshake_started = Instant::now();
    while tls.conn.is_handshaking() {
        if handshake_started.elapsed() >= Duration::from_secs(5) {
            record(trace, format!("connection {id} TLS handshake deadline"));
            return;
        }
        match tls.conn.complete_io(&mut tls.sock) {
            Ok((0, 0)) if tls.conn.is_handshaking() => {
                record(trace, format!("connection {id} TLS handshake no progress"));
                return;
            }
            Ok(_) => {}
            Err(error) => {
                record(
                    trace,
                    format!(
                        "connection {id} handshake error {:?}: {error}",
                        error.kind()
                    ),
                );
                return;
            }
        }
    }
    record(
        trace,
        format!(
            "connection {id} TLS handshake complete: {:?}",
            tls.conn.protocol_version()
        ),
    );
    let path = {
        // A failed TLS handshake has no HTTP request. Accept only tiny
        // synthetic headers and fixed responses, with no arbitrary disk access.
        let mut reader = BufReader::new((&mut tls).take(8192));
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(n) if n != 0 => {}
            result => {
                record(
                    trace,
                    format!(
                        "connection {id} HTTP first line: {:?}",
                        result.map_err(|e| e.kind())
                    ),
                );
                return;
            }
        }
        let mut parts = line.split_whitespace();
        if parts.next() != Some("GET") {
            record(trace, format!("connection {id} non-GET request"));
            return;
        }
        let Some(path) = parts.next().map(str::to_owned) else {
            record(trace, format!("connection {id} missing request target"));
            return;
        };
        let mut end = false;
        for _ in 0..64 {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(n) if n != 0 => {}
                result => {
                    record(
                        trace,
                        format!(
                            "connection {id} HTTP header read: {:?}",
                            result.map_err(|e| e.kind())
                        ),
                    );
                    return;
                }
            }
            if line.trim_end().is_empty() {
                end = true;
                break;
            }
        }
        if !end {
            record(trace, format!("connection {id} HTTP header limit"));
            return;
        }
        path
    };
    {
        let mut log = paths.lock().unwrap();
        if log.len() < 64 {
            log.push(path.clone());
        }
    }
    let body = match path.as_str() {
        "/trusted" => HTML,
        "/wrong-host" => "unsafe if accepted",
        _ => "",
    };
    let known_path = match path.as_str() {
        "/trusted" => "/trusted",
        "/wrong-host" => "/wrong-host",
        _ => "other",
    };
    record(trace, format!("connection {id} HTTP GET {known_path}"));
    let write_result = write!(
        tls,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let flush_result = write_result.and_then(|_| tls.flush());
    record(
        trace,
        format!(
            "connection {id} HTTP response: {:?}",
            flush_result.map_err(|e| e.kind())
        ),
    );
    tls.conn.send_close_notify();
    let _ = tls.flush();
}

fn spin(
    servo: &Servo,
    host: &Rc<Host>,
    what: &str,
    done: impl Fn() -> bool,
    on_timeout: impl FnOnce(),
) {
    let start = Instant::now();
    let mut event_trace = Vec::new();
    while !done() {
        if start.elapsed() >= LIMIT {
            eprintln!("TLS Host events: {event_trace:?}");
            on_timeout();
            panic!("TLS fixture timed out: {what}");
        }
        servo.spin_event_loop();
        for event in host.take_events() {
            let entry = match event {
                Event::Frame(view) => {
                    view.paint();
                    None
                }
                Event::Load(_, status) => Some(format!("load={status:?}")),
                Event::Title(_, title) => Some(format!(
                    "title_matches_fixture={}",
                    title == "Nimbo TLS fixture"
                )),
                Event::Url(_, url) => Some(format!(
                    "url_scheme={};host={:?};path={}",
                    url.scheme(),
                    url.host_str(),
                    url.path()
                )),
                Event::Locked(url) => Some(format!(
                    "locked_scheme={};host={:?}",
                    url.scheme(),
                    url.host_str()
                )),
                Event::Crashed(_) => Some("view_crashed".into()),
                Event::Control(_, _) => Some("embedder_control".into()),
                _ => None,
            };
            if event_trace.len() < 64 {
                if let Some(entry) = entry {
                    event_trace.push(entry);
                }
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
}
fn script(servo: &Servo, host: &Rc<Host>, view: &WebView, code: &str) -> JSValue {
    let result = Rc::new(RefCell::new(None));
    let slot = result.clone();
    view.evaluate_javascript(code, move |r| *slot.borrow_mut() = Some(r));
    spin(
        servo,
        host,
        "JavaScript result",
        || result.borrow().is_some(),
        || {
            eprintln!(
                "TLS JS: load={:?}, title_matches_fixture={}",
                view.load_status(),
                view.page_title().as_deref() == Some("Nimbo TLS fixture")
            )
        },
    );
    result.take().unwrap().unwrap()
}

pub(super) fn exercise() {
    assert!(
        !nimbo::gate::public_web(),
        "TLS fixture must never run with public browsing enabled"
    );
    let fixture = Fixture::start();
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(320, 240)).unwrap());
    context.make_current().unwrap();
    let host = Host::new(
        context,
        Shield::new(std::iter::empty::<String>()),
        ShieldRules::default(),
        false,
    );
    // The synthetic CA is explicitly installed in the test-only Servo
    // constructor, NOT in the Windows certificate store. Normal production
    // options are not changed and certificate validation is never disabled.
    let ca =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tls_contract/qa-root.pem");
    let opts = Opts {
        hard_fail: false,
        multiprocess: true,
        sandbox: false,
        temporary_storage: true,
        certificate_path: Some(ca.to_str().expect("fixture path is UTF-8").to_owned()),
        ignore_certificate_errors: false,
        ..Opts::default()
    };
    let mut prefs = Preferences::default();
    prefs.network_http_proxy_uri = "http://127.0.0.1:0".into();
    prefs.network_https_proxy_uri = "http://127.0.0.1:0".into();
    prefs.network_http_no_proxy = "localhost,127.0.0.0/8,::1".into();
    let servo = ServoBuilder::default()
        .opts(opts)
        .preferences(prefs)
        .event_loop_waker(Box::new(Waker))
        .build();
    let url = Url::parse(&format!("https://127.0.0.1:{}/trusted", fixture.port)).unwrap();
    assert_eq!(host.verdict(&url), nimbo::gate::Verdict::Allow);
    eprintln!(
        "TLS fixture root file exists={}, clock={:?}, endpoint port={}",
        ca.is_file(),
        std::time::SystemTime::now(),
        fixture.port
    );
    let view = host.open(&servo, url);
    spin(
        &servo,
        &host,
        "trusted loopback page",
        || {
            view.load_status() == LoadStatus::Complete
                && view.page_title().as_deref() == Some("Nimbo TLS fixture")
        },
        || {
            eprintln!(
                "TLS positive: load={:?}, title_matches_fixture={}",
                view.load_status(),
                view.page_title().as_deref() == Some("Nimbo TLS fixture")
            );
            fixture.diagnostics();
        },
    );
    fixture.diagnostics();
    assert!(fixture.requested("/trusted"));
    assert_eq!(
        script(
            &servo,
            &host,
            &view,
            "document.getElementById('proof').textContent"
        ),
        JSValue::String("verified HTTPS".into())
    );
    println!("ok: actual Servo WebView rendered HTTPS authenticated by a disposable local CA");

    // Same port and same server, but its certificate contains only an IP SAN,
    // not the hostname localhost. Require an actual connection attempt and no
    // HTTP request, so unrelated DNS/connection failures cannot pass the test.
    let old_accepted = fixture.accepted.load(Ordering::Acquire);
    let wrong =
        serde_json::to_string(&format!("https://localhost:{}/wrong-host", fixture.port)).unwrap();
    let js = format!(
        "window.tlsProof='pending'; fetch({wrong}).then(()=>window.tlsProof='unexpected',()=>window.tlsProof='denied'); 0"
    );
    script(&servo, &host, &view, &js);
    let start = Instant::now();
    loop {
        let result = script(&servo, &host, &view, "window.tlsProof");
        if result == JSValue::String("denied".into()) {
            break;
        }
        assert_eq!(
            result,
            JSValue::String("pending".into()),
            "wrong TLS hostname was accepted"
        );
        assert!(
            start.elapsed() < LIMIT,
            "invalid hostname request did not resolve"
        );
    }
    assert!(
        fixture.accepted.load(Ordering::Acquire) > old_accepted,
        "fixture was never contacted"
    );
    assert!(
        !fixture.requested("/wrong-host"),
        "HTTP request passed an invalid certificate hostname"
    );
    fixture.diagnostics();
    println!("ok: real TLS wrong-hostname request rejected before HTTP");
}

//! End-to-end proof with the real engine, against a server on this machine only.
//! Runs without the test harness: Servo needs the main thread and re-executes this binary
//! for its content processes.
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nimbo::engine::{self, EngineOptions, Event, Host, ShieldRules};
use nimbo::shield::Shield;
use euclid::{Box2D, Point2D};
use servo::{EventLoopWaker, JSValue, LoadStatus, RenderingContext, Servo, SoftwareRenderingContext, WebView};
use url::Url;
use winit::dpi::PhysicalSize;

mod servo_contracts;
mod download_contract;
mod web_contracts;
mod tls_contract;
mod render_contract;

const LIMIT: Duration = Duration::from_secs(30);

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>Olá</title>
<style>body{margin:0;background:rgb(200,30,40)}#box{width:100px;height:100px;background:rgb(0,0,255)}</style>
<div id=box></div><script src="/ads/tracker.js"></script><script src="/app.js"></script>
<img src="http://198.51.100.1/pixel.png">"#;

/// "pão de" is split by an element, hidden, split by a block, and far below the window.
const TEXT: &str = r#"<!doctype html><meta charset=utf-8><title>texto</title><p>PÃO <b>de</b> queijo</p>
<p hidden>pão de forma</p><p>pão</p><p>de</p><script>"pão de"</script><p style="margin-top:3000px">Pão de mel</p><pre id=long></pre><script>long.textContent = "linha\n".repeat(400) + "fim"</script>"#;

/// An address of this machine that the gate must treat as public. Sends no packets.
fn outside_ip() -> std::net::IpAddr {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    socket.connect("198.51.100.1:9").expect("the test needs a network interface");
    socket.local_addr().unwrap().ip()
}

/// Records every path it is asked for.
fn serve(ip: std::net::IpAddr) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind((ip, 0)).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || answer(stream, &log));
        }
    });
    (base, seen)
}

fn answer(mut stream: TcpStream, log: &Mutex<Vec<String>>) {
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
    let Some(path) = lines.next().and_then(|l| l.split(' ').nth(1).map(str::to_owned)) else { return };
    lines.take_while(|l| !l.is_empty()).for_each(drop);
    log.lock().unwrap().push(path.clone());
    // Redirect to an ad script without exposing its destination in the initial URL.
    if path == "/ad-redirect" {
        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: /ads/redirected.js\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    // `/to?ADDRESS` redirects there.
    if let Some(target) = path.strip_prefix("/to?") {
        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let (status, kind, body) = match path.as_str() {
        "/" => ("200 OK", "text/html", PAGE),
        "/app.js" => ("200 OK", "text/javascript", "window.app = [1,2,3].map(x => x * 2).join();"),
        "/ads/tracker.js" => ("200 OK", "text/javascript", "window.tracked = true;"),
        "/one" => ("200 OK", "text/html", "<title>one</title>"),
        "/two" => ("200 OK", "text/html", "<title>two</title>"),
        "/three" => ("200 OK", "text/html", "<title>three</title>"),
        "/verified-target" => ("200 OK", "text/html", "<title>redirect destination</title>"),
        "/alias-target" => ("200 OK", "text/html", "<title>loopback alias destination</title>"),
        "/text" => ("200 OK", "text/html", TEXT),
        "/contract-cache" => ("200 OK", "text/html", "<!doctype html><title>contract</title>"),
        "/popup" => ("200 OK", "text/html", "<title>p</title><script>window.open('/')</script>"),
        _ => ("404 Not Found", "text/plain", ""),
    };
    let cache = match path.as_str() {
        "/contract-cache" => "Cache-Control: max-age=3600\r\n",
        "/favicon.ico" => "Cache-Control: no-store\r\n",
        _ => "",
    };
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{cache}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

#[derive(Clone)]
struct NoWaker;
impl EventLoopWaker for NoWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {}
}

struct Bench {
    servo: Servo,
    host: Rc<Host>,
    blocked: Cell<u32>,
    popups: Cell<u32>,
    found: Cell<Option<(usize, usize)>>,
    opened: RefCell<Vec<WebView>>,
    locked: RefCell<Vec<String>>,
    complete: Cell<bool>,
}

impl Bench {
    fn spin(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < LIMIT, "timed out waiting for {what}");
            self.servo.spin_event_loop();
            for event in self.host.take_events() {
                match event {
                    Event::AdBlocked(_) => self.blocked.set(self.blocked.get() + 1),
                    Event::PopupBlocked => self.popups.set(self.popups.get() + 1),
                    Event::Found(_, current, total) => self.found.set(Some((current, total))),
                    Event::Opened(view) => self.opened.borrow_mut().push(view),
                    Event::Locked(url) => self.locked.borrow_mut().push(url.to_string()),
                    Event::Load(_, LoadStatus::Complete) => self.complete.set(true),
                    Event::Frame(view) => view.paint(),
                    _ => {},
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn load(&self, view: &WebView, url: &str) {
        self.complete.set(false);
        view.load(Url::parse(url).unwrap());
        self.spin(url, |b| b.complete.get());
    }

    fn script(&self, view: &WebView, code: &str) -> JSValue {
        let result = Rc::new(RefCell::new(None));
        let slot = result.clone();
        view.evaluate_javascript(code, move |r| *slot.borrow_mut() = Some(r));
        self.spin(code, |_| result.borrow().is_some());
        result.take().unwrap().unwrap()
    }

    /// Waits until the page area shows these colours, as the window would.
    fn shows(&self, view: &WebView, context: &dyn RenderingContext, expected: &[(u32, u32, [u8; 3])]) {
        let area = Box2D::from_origin_and_size(Point2D::zero(), context.size2d().to_i32());
        let started = Instant::now();
        let next_log = Cell::new(Duration::ZERO);
        self.spin("the expected pixels", |_| {
            view.paint();
            let Some(image) = context.read_to_image(area) else { return false };
            let matches = expected.iter().all(|&(x, y, color)| image.get_pixel(x, y).0[..3] == color);
            if !matches && started.elapsed() >= next_log.get() {
                let samples: Vec<_> = expected
                    .iter()
                    .map(|&(x, y, color)| (x, y, color, image.get_pixel(x, y).0))
                    .collect();
                eprintln!("pixel contract mismatch (x,y,expected RGB,actual RGBA): {samples:?}");
                next_log.set(started.elapsed() + Duration::from_secs(5));
            }
            matches
        });
    }
}

fn main() {
    rustls::crypto::aws_lc_rs::default_provider().install_default().unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, token] = args.as_slice()
        && flag == "--content-process"
    {
        return servo::run_content_process(token.clone());
    }

    if args.as_slice() == ["--tls-contract"] {
        return tls_contract::exercise();
    }
    if args.as_slice() == ["--render-contract"] {
        return render_contract::all();
    }
    if let [flag] = args.as_slice()
        && let Some(case) = flag.strip_prefix("--render-contract-")
    {
        return render_contract::exercise(case);
    }

    let (base, seen) = serve(std::net::Ipv4Addr::LOCALHOST.into());
    let (outside, leaked) = serve(outside_ip());
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(320, 240)).unwrap());
    context.make_current().unwrap();
    let rules = ShieldRules { enabled: true, exceptions: BTreeSet::new() };
    let host = Host::new(context.clone(), Shield::new(["/ads/*$script".to_owned()]), rules, false);
    let servo = engine::start(EngineOptions { data: None, multiprocess: true }, Box::new(NoWaker), &host);
    let bench = Bench {
        servo,
        host,
        blocked: Cell::default(),
        popups: Cell::default(),
        found: Cell::default(),
        opened: RefCell::default(),
        locked: RefCell::default(),
        complete: Cell::default(),
    };

    let view = bench.host.open(&bench.servo, Url::parse(&base).unwrap());
    bench.spin("first page", |b| b.complete.get());
    assert_eq!(view.page_title().as_deref(), Some("Olá"));
    println!("ok: page loads and reports its title");

    // A blue box over the page background.
    bench.shows(&view, &*context, &[(50, 50, [0, 0, 255]), (200, 200, [200, 30, 40])]);
    println!("ok: HTML and CSS produce the expected pixels");

    assert_eq!(bench.script(&view, "window.app"), JSValue::String("2,4,6".into()));
    println!("ok: page JavaScript runs");

    assert_eq!(bench.script(&view, "String(window.tracked)"), JSValue::String("undefined".into()));
    assert!(bench.blocked.get() >= 1);
    assert!(!seen.lock().unwrap().iter().any(|p| p.starts_with("/ads/")), "blocked request reached the server");
    println!("ok: blocked script never leaves the browser");

    bench.host.rules.borrow_mut().exceptions.insert("127.0.0.1".into());
    bench.load(&view, &base);
    assert_eq!(bench.script(&view, "window.tracked"), JSValue::Boolean(true));
    println!("ok: per-site exception disables blocking");

    // Pages further back than the engine keeps alive must still be reachable.
    for page in ["one", "two", "three"] {
        bench.load(&view, &format!("{base}/{page}"));
    }
    view.go_back(2);
    bench.spin("discarded page after going back", |_| view.page_title().as_deref() == Some("one"));
    assert_eq!(seen.lock().unwrap().iter().filter(|p| *p == "/one").count(), 2, "the page was kept in memory");
    view.go_forward(1);
    bench.spin("page after going forward", |_| view.page_title().as_deref() == Some("two"));
    println!("ok: going back reaches pages that left memory");

    bench.load(&view, &format!("{base}/text"));
    let find = |text: &str, step| {
        bench.found.set(None);
        bench.host.find(&view, text, step);
        bench.spin("search result", |b| b.found.get().is_some());
        let selected = bench.script(&view, "getSelection().toString()");
        (bench.found.get().unwrap(), selected)
    };
    let selected = |text: &str| JSValue::String(text.into());
    assert_eq!(find("p", 0), ((1, 3), selected("P")));
    assert_eq!(find("pão de", 0), ((1, 2), selected("PÃO de")));
    assert_eq!(find("pão de", 1), ((2, 2), selected("Pão de")));
    assert_eq!(bench.script(&view, "scrollY > 2000"), JSValue::Boolean(true), "the match is out of sight");
    assert_eq!(find("pão de", 1), ((1, 2), selected("PÃO de")));
    assert_eq!(find("pão de", -1), ((2, 2), selected("Pão de")));
    assert_eq!(find("fim", 0), ((1, 1), selected("fim")));
    let bottom = "scrollY > document.documentElement.scrollHeight - 2 * innerHeight";
    assert_eq!(bench.script(&view, bottom), JSValue::Boolean(true), "the end of a long text is out of sight");
    assert_eq!(find("\"); window.x = 1; (\"", 0), ((0, 0), selected("")));
    assert_eq!(bench.script(&view, "typeof window.x"), selected("undefined"));
    println!("ok: search in page finds, counts and scrolls to text");

    servo_contracts::exercise(&bench, &base);
    download_contract::exercise(&bench);
    web_contracts::exercise(&bench);

    let direct = format!("{outside}/direct");
    bench.complete.set(false);
    view.load(Url::parse(&direct).unwrap());
    bench.spin("refusal of a public site", |b| b.locked.borrow().contains(&direct) && b.complete.get());
    println!("ok: public navigation is refused");

    // The vendored Servo adapter reports actual redirect targets. The gate
    // rejects external ones; the connection layer remains closed as defense in depth.
    bench.load(&view, &base);
    let attempts = format!(
        "window.left = 0; const done = () => window.left++;
        fetch('{outside}/fetch', {{mode: 'no-cors'}}).then(done, done);
        fetch('{base}/to?{outside}/redirect', {{mode: 'no-cors'}}).then(done, done);
        const image = new Image(); image.onload = image.onerror = done; image.src = '{base}/to?{outside}/image';
        const socket = new WebSocket('{}/socket'); socket.onopen = socket.onerror = done; 0",
        outside.replace("http", "ws")
    );
    bench.script(&view, &attempts);
    let start = Instant::now();
    while bench.script(&view, "window.left") != JSValue::Number(4.0) {
        assert!(start.elapsed() < LIMIT, "public requests did not finish");
    }
    bench.load(&view, &format!("{base}/to?{outside}/navigation"));
    assert_eq!(*leaked.lock().unwrap(), Vec::<String>::new(), "requests left the machine's loopback");
    assert!(
        bench.locked.borrow().contains(&format!("{outside}/navigation")),
        "external redirect target did not pass through the request gate"
    );
    println!("ok: redirects, fetch, images and WebSocket cannot reach public addresses");

    // Normal local redirects remain functional: both the initial request and
    // the actual destination must be seen and the latter must be rendered.
    let local_redirect = format!("/to?{base}/verified-target");
    bench.load(&view, &format!("{base}{local_redirect}"));
    {
        let requests = seen.lock().unwrap();
        assert!(requests.contains(&local_redirect), "redirect origin was not requested");
        assert!(requests.iter().any(|p| p == "/verified-target"), "allowed redirect target was not contacted");
    }
    assert_eq!(view.page_title().as_deref(), Some("redirect destination"));
    println!("ok: loopback redirect reaches its verified target");

    // Existing local file fixture must be unavailable to the page while the
    // in-memory Blob APIs (no OS paths) continue to work.
    let known_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("vendor/servo-net/tests/test.css")
        .canonicalize().unwrap();
    let known_file = Url::from_file_path(known_file).unwrap();
    assert_eq!(bench.host.verdict(&known_file), nimbo::gate::Verdict::Forbidden);
    let known_file_js = serde_json::to_string(known_file.as_str()).unwrap();
    let file_attempt = format!(
        "window.fileResult = null; fetch({known_file_js}, {{mode:'no-cors'}}).then(() => window.fileResult = 'allowed', () => window.fileResult = 'denied'); 0"
    );
    bench.script(&view, &file_attempt);
    let start = Instant::now();
    loop {
        let result = bench.script(&view, "window.fileResult");
        if result == JSValue::String("denied".into()) { break; }
        assert_ne!(result, JSValue::String("allowed".into()), "renderer file fetch was permitted");
        assert!(start.elapsed() < LIMIT, "file fetch did not resolve");
    }
    bench.script(&view, "window.blobResult = null; const object = URL.createObjectURL(new Blob(['synthetic memory blob'])); fetch(object).then(r => r.text()).then(text => { window.blobResult = text; URL.revokeObjectURL(object); }, () => window.blobResult = 'error'); 0");
    let start = Instant::now();
    loop {
        let result = bench.script(&view, "window.blobResult");
        if result == JSValue::String("synthetic memory blob".into()) { break; }
        assert_ne!(result, JSValue::String("error".into()), "memory Blob regression");
        assert!(start.elapsed() < LIMIT, "memory Blob fetch did not resolve");
    }
    println!("ok: local file URLs are denied; in-memory Blob still works");

    // Localhost aliases must work without reliance on system DNS/hosts files.
    // Both HTTP and WebSocket use the same numeric loopback transport guard.
    let local_port = Url::parse(&base).unwrap().port().unwrap();
    let alias = format!("nimbo-lab.localhost:{local_port}");
    bench.load(&view, &format!("http://{alias}/alias-target"));
    assert_eq!(view.page_title().as_deref(), Some("loopback alias destination"));
    assert!(seen.lock().unwrap().iter().any(|p| p == "/alias-target"), "loopback alias HTTP request never reached the local listener");
    let socket = format!(
        "window.aliasSocketDone = false; const ws = new WebSocket('ws://{alias}/socket-alias'); ws.onerror = ws.onopen = () => window.aliasSocketDone=true; 0"
    );
    bench.script(&view, &socket);
    let start = Instant::now();
    while bench.script(&view, "window.aliasSocketDone") != JSValue::Boolean(true) {
        assert!(start.elapsed() < LIMIT, "loopback alias WebSocket attempt did not finish");
    }
    assert!(seen.lock().unwrap().iter().any(|p| p == "/socket-alias"), "allowed loopback alias WebSocket never reached the local listener");
    println!("ok: HTTP and WebSocket localhost aliases reach the local listener");

    // The ad blocker must evaluate the destination of a redirect too, not
    // merely its initial URL. Remove the earlier per-site exception.
    bench.host.rules.borrow_mut().exceptions.remove("127.0.0.1");
    bench.load(&view, &base);
    let blocked_before = bench.blocked.get();
    let script = format!(
        "window.redirectedDone = false; const s = document.createElement('script'); s.onload=s.onerror=()=>window.redirectedDone = true; s.src='{base}/ad-redirect'; document.head.append(s); 0"
    );
    bench.script(&view, &script);
    let start = Instant::now();
    while bench.script(&view, "window.redirectedDone") != JSValue::Boolean(true) {
        assert!(start.elapsed() < LIMIT, "redirected script did not complete");
    }
    assert!(bench.blocked.get() > blocked_before);
    {
        let requests = seen.lock().unwrap();
        assert!(requests.iter().any(|p| p == "/ad-redirect"), "initial script request was not received");
        assert!(!requests.iter().any(|p| p == "/ads/redirected.js"), "redirect bypassed the Shield");
    }
    println!("ok: redirected ad script is blocked before retrieval");

    bench.load(&view, &format!("{base}/popup"));
    bench.spin("popup refusal", |b| b.popups.get() == 1);
    assert!(bench.opened.borrow().is_empty());
    bench.host.user_acted();
    bench.load(&view, &format!("{base}/popup"));
    bench.spin("popup after a click", |b| b.opened.borrow().len() == 1);
    println!("ok: popups need a user action");
}

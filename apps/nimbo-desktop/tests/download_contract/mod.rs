//! Exercises the actual Servo multiprocess HTTP response with a local origin,
//! not a second HTTP client or synthetic file-transfer calls.
use super::Bench;
use nimbo::download_response::{DownloadInbox, PendingDownload};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use url::Url;

const PAYLOAD: &[u8] = b"<title>must never render</title>\nattachment contents";

fn serve() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || answer(stream, &log));
        }
    });
    (base, seen)
}

fn answer(mut stream: TcpStream, seen: &Mutex<Vec<String>>) {
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
    let Some(path) = lines.next().and_then(|line| line.split(' ').nth(1).map(str::to_owned)) else {
        return;
    };
    lines.take_while(|line| !line.is_empty()).for_each(drop);
    seen.lock().unwrap().push(path.clone());
    if path == "/favicon.ico" {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    let length = if path == "/truncated" { PAYLOAD.len()+10 } else { PAYLOAD.len() };
    let disposition = if matches!(path.as_str(), "/unicode" | "/unicode-existing") {
        "attachment; filename=legacy.txt; filename*=UTF-8''relat%C3%B3rio%20final.txt"
    } else {
        "attachment; filename=\"local-fixture.txt\""
    };
    let _ = write!(stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Disposition: {disposition}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    if matches!(path.as_str(), "/slow" | "/closed") {
        let _ = stream.write_all(&PAYLOAD[..5]);
        std::thread::sleep(std::time::Duration::from_secs(3));
        let _ = stream.write_all(&PAYLOAD[5..]);
    } else {
        let _ = stream.write_all(PAYLOAD);
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("nimbo-servo-download-{}-{now}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn offer(bench: &Bench, inbox: &DownloadInbox) -> PendingDownload {
    let slot = std::cell::RefCell::new(None);
    bench.spin("original download response headers", |_| {
        if let Some(offer) = inbox.poll() {
            *slot.borrow_mut() = Some(offer);
            true
        } else {
            false
        }
    });
    slot.into_inner().unwrap()
}

fn wait_idle(bench: &Bench, inbox: &DownloadInbox) {
    bench.spin("network cancellation drained", |_| !inbox.is_busy());
}

pub(super) fn exercise(bench: &Bench) {
    let fixture = Fixture::new();
    let (base, seen) = serve();
    let inbox = DownloadInbox::subscribe().unwrap();

    let url = format!("{base}/accepted");
    let view = bench.host.open(&bench.servo, Url::parse(&url).unwrap());
    let request = offer(bench, &inbox);
    assert_eq!(request.source_url(), url);
    assert_eq!(request.source_webview(), view.id());
    assert_eq!(request.suggestion(), "local-fixture.txt");
    assert_eq!(request.expected(), Some(PAYLOAD.len() as u64));
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0, "before explicit approval");

    let target = fixture.0.join("consented.txt");
    let result = request.approve(&target, 1024).unwrap();
    let saved = std::cell::RefCell::new(None);
    bench.spin("download completion", |_| {
        if let Some(result) = result.poll() {
            *saved.borrow_mut() = Some(result.unwrap());
            true
        } else {
            false
        }
    });
    assert_eq!(saved.into_inner().unwrap().bytes, PAYLOAD.len() as u64);
    assert_eq!(std::fs::read(&target).unwrap(), PAYLOAD);
    assert_eq!(seen.lock().unwrap().iter().filter(|path| *path == "/accepted").count(), 1);
    wait_idle(bench, &inbox);
    assert_ne!(view.page_title().as_deref(), Some("must never render"));
    std::fs::remove_file(&target).unwrap();

    // RFC 6266 UTF-8 header offered by the original local response, not a
    // filename supplied by another HTTP client or by the renderer.
    let _unicode = bench.host.open(&bench.servo, Url::parse(&format!("{base}/unicode")).unwrap());
    let request = offer(bench, &inbox);
    assert_eq!(request.suggestion(), "relatório final.txt");
    let unicode_target = fixture.0.join(request.suggestion());
    let completion = request.approve(&unicode_target, 1024).unwrap();
    bench.spin("UTF-8 filename download completion", |_| match completion.poll() {
        Some(result) => { assert_eq!(result.unwrap().bytes, PAYLOAD.len() as u64); true }
        None => false,
    });
    wait_idle(bench, &inbox);
    assert_eq!(std::fs::read(&unicode_target).unwrap(), PAYLOAD);
    std::fs::write(&unicode_target, b"preexisting fixture").unwrap();
    let _existing = bench.host.open(&bench.servo, Url::parse(&format!("{base}/unicode-existing")).unwrap());
    let request = offer(bench, &inbox);
    assert_eq!(request.suggestion(), "relatório final.txt");
    assert!(request.approve(&unicode_target, 1024).is_err(), "Unicode destinations still cannot be overwritten");
    wait_idle(bench, &inbox);
    assert_eq!(std::fs::read(&unicode_target).unwrap(), b"preexisting fixture");
    assert_eq!(seen.lock().unwrap().iter().filter(|path| *path == "/unicode").count(), 1);
    assert_eq!(seen.lock().unwrap().iter().filter(|path| *path == "/unicode-existing").count(), 1);
    std::fs::remove_file(&unicode_target).unwrap();

    let _rejected = bench.host.open(&bench.servo, Url::parse(&format!("{base}/rejected")).unwrap());
    offer(bench, &inbox).reject();
    wait_idle(bench, &inbox);
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0);
    assert_eq!(seen.lock().unwrap().iter().filter(|path| *path == "/rejected").count(), 1);

    let _truncated = bench.host.open(&bench.servo, Url::parse(&format!("{base}/truncated")).unwrap());
    let request = offer(bench, &inbox);
    let result = request.approve(&target, 1024).unwrap();
    bench.spin("truncated body rejection", |_| match result.poll() {
        Some(result) => {
            assert!(result.is_err());
            true
        }
        None => false,
    });
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0, "incomplete stage must be removed");
    wait_idle(bench, &inbox);

    let _over_limit = bench.host.open(&bench.servo, Url::parse(&format!("{base}/over-limit")).unwrap());
    let request = offer(bench, &inbox);
    assert!(request.approve(&target, 1).is_err());
    wait_idle(bench, &inbox);
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0);
    let _slow = bench.host.open(&bench.servo, Url::parse(&format!("{base}/slow")).unwrap());
    let request = offer(bench, &inbox);
    let completion = request.approve(&target, 1024).unwrap();
    bench.spin("staged download before cancellation", |_| {
        std::fs::read_dir(&fixture.0).unwrap().count() > 0
    });
    completion.cancel();
    bench.spin("explicit download cancellation", |_| match completion.poll() {
        Some(result) => { assert!(result.is_err()); true },
        None => false,
    });
    assert!(!target.exists());
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0, "cancelled stage must be removed");
    wait_idle(bench, &inbox);
    // Browser/window destruction drops its only completion handle instead
    // of polling a result. The broker must still cancel and clean the stage.
    let _closing = bench.host.open(&bench.servo, Url::parse(&format!("{base}/closed")).unwrap());
    let completion = offer(bench, &inbox).approve(&target, 1024).unwrap();
    bench.spin("staged download before chrome close", |_| std::fs::read_dir(&fixture.0).unwrap().count() > 0);
    drop(completion);
    wait_idle(bench, &inbox);
    assert!(!target.exists(), "closing the chrome before EOF must not publish");
    assert_eq!(std::fs::read_dir(&fixture.0).unwrap().count(), 0, "dropped completion must clean its stage");
    assert_eq!(seen.lock().unwrap().iter().filter(|path| *path == "/closed").count(), 1);
    println!("ok: original Servo attachment requires consent, streams once, rejects incomplete/oversized transfers and cancels active streams");
}

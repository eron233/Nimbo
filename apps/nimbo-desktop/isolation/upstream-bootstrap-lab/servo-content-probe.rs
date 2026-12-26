//! Full-engine bootstrap probe, copied into the desktop test target by
//! prepare-servo-probe.ps1 in a disposable checkout. No network, no page
//! script, no old child-to-browser IPC. The actual Servo entry point runs.
use nimbo::engine::{self, EngineOptions, Event, Host, ShieldRules};
use nimbo::shield::Shield;
use nimbo_ipc_upstream_bootstrap_lab::{offer_content, receive_content, offer_namespace, request_namespace, offer_broken_icon, request_broken_icon, offer_loopback_document, request_loopback_document, LOOPBACK_DOCUMENT_BODY, ProbeScopedPage};
use nimbo_isolation::{ControlledPage, IpcPageBridge, IpcChildClient, IpcResourceBroker, IpcOobLimits, TransferBroker};
use servo::{EventLoopWaker, JSValue, LoadStatus, RenderingContext, Servo, SoftwareRenderingContext, UnprivilegedContent, WindowsProbeProcess, WindowsProbeNamespaceId};
use euclid::{Box2D, Point2D};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU8, Ordering}};
use std::time::{Duration, Instant};
use winit::dpi::PhysicalSize;

const TOKEN: &str = "nimbo-brokered-bootstrap-probe-v1";
const DEADLINE: Duration = Duration::from_secs(30);
static STATUS: AtomicU8 = AtomicU8::new(0);
static OWNER_RELEASED: AtomicBool = AtomicBool::new(false);
static FETCHED_DOCUMENT: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static RENDER_STAGE: AtomicU8 = AtomicU8::new(0);

#[derive(Clone)]
struct NoWaker;
impl EventLoopWaker for NoWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) {}
}

// Independent digest of the baked-in rippy.png in locked servo-default-resources 0.9.0.
// Use the already-linked TLS provider; no new dependency or child reader fallback.
fn verify_icon(bytes: &[u8]) -> io::Result<()> {
    const EXPECTED: [u8; 32] = [
        0xaf, 0x1a, 0x90, 0x2c, 0x40, 0x27, 0x5c, 0xae,
        0x0a, 0x08, 0xde, 0xd0, 0x86, 0xb7, 0x99, 0x04,
        0x44, 0xee, 0xf5, 0xdc, 0xdd, 0x11, 0xe5, 0xb2,
        0x7a, 0xba, 0x20, 0x12, 0x5c, 0x1c, 0x8d, 0x0f,
    ];
    let rustls::SupportedCipherSuite::Tls13(suite) = rustls::crypto::aws_lc_rs::cipher_suite::TLS13_AES_128_GCM_SHA256 else {
        return Err(io::Error::other("expected SHA-256 provider"));
    };
    if bytes.len() != 144 || suite.common.hash_provider.hash(bytes).as_ref() != EXPECTED {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bundled icon differs from locked resource"));
    }
    Ok(())
}

fn receive() -> io::Result<(UnprivilegedContent, WindowsProbeNamespaceId)> {
    // SAFETY: only the trusted launcher supplies these dedicated handles,
    // and the process runs the probe before any page content can execute.
    let mut bridge = unsafe { IpcChildClient::from_inherited_control(std::io::stdin().lock(), std::io::stdout().lock()) };
    let mut content: UnprivilegedContent = receive_content(&mut bridge)?;
    if !matches!(&content, UnprivilegedContent::ScriptEventLoop(_)) || !content.opts().multiprocess {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected real multiprocess ScriptEventLoop initialization"));
    }
    let UnprivilegedContent::ScriptEventLoop(info) = &mut content else { return Err(io::Error::other("expected script event loop")); };
    if !info.broken_image_icon_data.as_ref().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "icon was not withheld from bootstrap"));
    }
    let namespace = WindowsProbeNamespaceId(request_namespace(&mut bridge, DEADLINE)?);
    let icon = request_broken_icon(&mut bridge, DEADLINE)?;
    verify_icon(&icon)?;
    // Restore the actual resource field consumed by Servo's image cache in
    // normal operation. No local file or resource reader is used in the child.
    info.broken_image_icon_data = servo::resources::ResourceBytes::from_vec(icon);
    verify_icon(info.broken_image_icon_data.as_ref())?;
    let document = request_loopback_document(&mut bridge, DEADLINE)?;
    assert_eq!(document, LOOPBACK_DOCUMENT_BODY);
    Ok((content, namespace))
}

fn spawn(content: UnprivilegedContent, allocate: &mut dyn FnMut() -> io::Result<WindowsProbeNamespaceId>) -> io::Result<WindowsProbeProcess> {
    // Only the first actual constellation creation attempt is the proof.
    if STATUS.compare_exchange(0, 3, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err(io::Error::other("no additional page process permitted in probe"));
    }
    let result = spawn_inner(content, allocate);
    match &result {
        Ok(_) => {},
        Err(error) => { eprintln!("real Servo bootstrap probe failed: {error}"); STATUS.store(2, Ordering::SeqCst); }
    }
    result
}

struct Cleanup(PathBuf);
impl Drop for Cleanup { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

// The closure handed to ProcessManager owns both the real control bridge
// and temporary files. Field order releases the job before directory cleanup.
struct Released;
impl Drop for Released { fn drop(&mut self) { OWNER_RELEASED.store(true, Ordering::SeqCst); } }
struct ProbeOwner { _bridge: ProbeScopedPage, _cleanup: Cleanup, _released: Released }
fn completed(result: io::Result<()>) {
    match result {
        Ok(()) => {
            assert!(OWNER_RELEASED.load(Ordering::SeqCst), "manager reported success before dropping the owner");
            println!("ok: actual Servo::run_content_process decoded and initialized UnprivilegedContent from the real constellation via AppContainer broker; restricted JavaScript engine init/shutdown completed; ProcessManager retained and reaped the isolated child through the actual constellation selector asynchronously; one namespace request mediated by the real allocator; bundled icon delivered separately from bootstrap; real browser resource thread fetched and delivered one loopback document");
            STATUS.store(1, Ordering::SeqCst);
        },
        Err(error) => { eprintln!("real Servo process manager probe failed: {error}"); STATUS.store(2, Ordering::SeqCst); },
    }
}

// Only the trusted browser starts this single ephemeral IPv4 loopback server.
// It serves one fixed HTML body, never a redirect or file, and terminates.
fn start_fixture() -> io::Result<(SocketAddrV4, std::thread::JoinHandle<io::Result<()>>)> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let SocketAddr::V4(address) = listener.local_addr()? else { return Err(io::Error::other("expected IPv4 fixture")); };
    listener.set_nonblocking(true)?;
    let worker = std::thread::Builder::new().name("nimbo-fixed-fixture".into()).spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let remaining = || deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "fixture deadline"));
        let mut stream = loop {
            remaining()?;
            match listener.accept() {
                Ok((stream, peer)) if peer.ip().is_loopback() => break stream,
                Ok(_) => return Err(io::Error::other("non-loopback fixture peer")),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => return Err(e),
            }
        };
        stream.set_nonblocking(false)?;
        let mut header = Vec::new();
        let mut buffer = [0u8; 512];
        while !header.windows(4).any(|w| w == b"\r\n\r\n") {
            stream.set_read_timeout(Some(remaining()?))?;
            let count = stream.read(&mut buffer)?;
            if count == 0 || count > 4096usize.saturating_sub(header.len()) {
                return Err(io::Error::other("invalid fixture HTTP header"));
            }
            header.extend_from_slice(&buffer[..count]);
        }
        let text = std::str::from_utf8(&header).map_err(|_| io::Error::other("invalid fixture header text"))?;
        let mut lines = text.split("\r\n");
        if lines.next() != Some("GET /nimbo-fixture HTTP/1.1") || lines.any(|line| {
            line.split_once(':').is_some_and(|(name, _)| {
                name.eq_ignore_ascii_case("cookie") || name.eq_ignore_ascii_case("authorization")
                || name.eq_ignore_ascii_case("referer") || name.eq_ignore_ascii_case("proxy-authorization")
            })
        }) { return Err(io::Error::other("unexpected fixture request")); }
        stream.set_write_timeout(Some(remaining()?))?;
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", LOOPBACK_DOCUMENT_BODY.len())?;
        stream.set_write_timeout(Some(remaining()?))?;
        stream.write_all(LOOPBACK_DOCUMENT_BODY)?;
        Ok(())
    })?;
    Ok((address, worker))
}

fn spawn_inner(mut content: UnprivilegedContent, allocate: &mut dyn FnMut() -> io::Result<WindowsProbeNamespaceId>) -> io::Result<WindowsProbeProcess> {
    let UnprivilegedContent::ScriptEventLoop(info) = &mut content else {
        return Err(io::Error::other("unexpected service-worker bootstrap"));
    };
    // Withdraw the exact bytes from the real constellation's packet, so the
    // child can only obtain them via the typed, one-use broker operation.
    let resources = info.initial_script_state.resource_threads.clone();
    let icon = std::mem::replace(&mut info.broken_image_icon_data,
        servo::resources::ResourceBytes::from_vec(Vec::new())).into_vec();
    verify_icon(&icon)?;
    let root = std::env::temp_dir().join(format!("nimbo-servo-content-probe-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let cleanup = Cleanup(root.clone());
    let program = root.join("child.exe");
    std::fs::copy(std::env::current_exe()?, &program)?;
    let angle = PathBuf::from(std::env::var_os("NIMBO_TEST_ANGLE_DIR").ok_or_else(|| io::Error::other("ANGLE build directory not provided"))?);
    for name in ["libEGL.dll", "libGLESv2.dll"] { std::fs::copy(angle.join(name), root.join(name))?; }
    if !Command::new("icacls").arg(&root).args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"]).status()?.success() {
        return Err(io::Error::other("temporary AppContainer executable ACL failed"));
    }
    let raw = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(64, 64, DEADLINE)?));
    let typed = Arc::new(Mutex::new(IpcResourceBroker::<OwnedHandle>::new(64, 64, DEADLINE,
        IpcOobLimits::new(8 * 1024 * 1024, 8 * 1024 * 1024, 0)?)?));
    let page = ControlledPage::start(&format!("Nimbo.ServoProbe.{}", std::process::id()), &program, &["--content-process", TOKEN], raw)?;
    let pid = page.process_id();
    let observer = page.exit_observer()?;
    let mut bridge = IpcPageBridge::new(page, typed)?;
    offer_content(&mut bridge, content, DEADLINE)?;
    let bridge = offer_namespace(bridge, || allocate().map(|id| id.0), DEADLINE)?;
    let bridge = offer_broken_icon(bridge, icon, DEADLINE)?;
    let bridge = offer_loopback_document(bridge, || {
        let (address, fixture) = start_fixture()?;
        let fetched = servo::windows_probe_fetch_loopback_document(&resources, address);
        // The one local server has finite I/O/accept deadlines. No network
        // response is returned from this callback unless its exact GET ran.
        let served = fixture.join().map_err(|_| io::Error::other("loopback fixture thread failed"))?;
        served?;
        let fetched = fetched?;
        if fetched.as_slice() != LOOPBACK_DOCUMENT_BODY { return Err(io::Error::other("unexpected fetched fixture")); }
        let mut slot = FETCHED_DOCUMENT.lock().map_err(|_| io::Error::other("document slot poisoned"))?;
        if slot.is_some() { return Err(io::Error::other("unexpected second fetched document")); }
        *slot = Some(fetched.clone());
        Ok(fetched)
    }, DEADLINE)?;
    let owner = ProbeOwner { _bridge: bridge, _cleanup: cleanup, _released: Released };
    Ok(WindowsProbeProcess::new(pid, owner, move || {
        let exit = observer.wait(30_000);
        // Release the observer before the manager receives completion.
        drop(observer);
        if exit? != Some(0) {
            return Err(io::Error::other("Servo isolated content entry point did not exit successfully"));
        }
        Ok(())
    }, completed))
}

// A second fresh AppContainer owns its complete standalone engine. It gets
// ONLY the verified fixed document, never UnprivilegedContent or parent
// resource/paint/storage/namespace capabilities. This is not public browsing.
fn render_received_document() -> io::Result<()> {
    RENDER_STAGE.store(1, Ordering::SeqCst);
    let document: Vec<u8> = {
        // SAFETY: inherited control pipes are bound by ControlledPage, and
        // the trusted parent offers only the actual fixed fixture bytes.
        let mut bridge = unsafe { IpcChildClient::from_inherited_control(std::io::stdin().lock(), std::io::stdout().lock()) };
        receive_content(&mut bridge)?
    };
    if document.as_slice() != LOOPBACK_DOCUMENT_BODY || nimbo::gate::PUBLIC_WEB {
        return Err(io::Error::other("unexpected standalone render fixture or configuration"));
    }
    rustls::crypto::aws_lc_rs::default_provider().install_default()
        .map_err(|_| io::Error::other("crypto provider already installed"))?;
    let encoded: String = document.iter().map(|b| format!("%{b:02X}")).collect();
    let data_url = url::Url::parse(&format!("data:text/html;charset=utf-8,{encoded}"))
        .map_err(io::Error::other)?;
    RENDER_STAGE.store(2, Ordering::SeqCst);
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(320, 240))
        .map_err(|_| io::Error::other("isolated graphics context failed"))?);
    context.make_current().map_err(|_| io::Error::other("isolated graphics context could not activate"))?;
    RENDER_STAGE.store(3, Ordering::SeqCst);
    let host = Host::new(context.clone(), Shield::new(Vec::<String>::new()),
        ShieldRules { enabled: true, exceptions: BTreeSet::new() }, false);
    RENDER_STAGE.store(4, Ordering::SeqCst);
    let servo = engine::start(EngineOptions { data: None, multiprocess: false }, Box::new(NoWaker), &host);
    RENDER_STAGE.store(5, Ordering::SeqCst);
    let view = host.open(&servo, data_url);
    let deadline = Instant::now() + Duration::from_secs(30);
    let complete = Cell::new(false);
    RENDER_STAGE.store(6, Ordering::SeqCst);
    spin_render(&servo, &host, deadline, || {
        Ok(complete.get() && view.page_title().as_deref() == Some("Nimbo isolated fetch"))
    }, &mut |event| {
        if matches!(event, Event::Load(_, LoadStatus::Complete)) { complete.set(true); }
    })?;
    let area = Box2D::from_origin_and_size(Point2D::zero(), context.size2d().to_i32());
    let pix = |inside: [u8; 3]| -> io::Result<bool> {
        view.paint();
        let Some(image) = context.read_to_image(area) else { return Ok(false); };
        Ok(image.get_pixel(20,20).0[..3] == inside && image.get_pixel(60,60).0[..3] == [12,24,36])
    };
    RENDER_STAGE.store(7, Ordering::SeqCst);
    spin_render(&servo, &host, deadline, || pix([200,20,40]), &mut |_| {})?;
    RENDER_STAGE.store(8, Ordering::SeqCst);
    let result = Rc::new(RefCell::new(None));
    let slot = result.clone();
    view.evaluate_javascript(r#"(() => { const box=document.getElementById('box'), p=document.querySelector('p'); const r=box.getBoundingClientRect(); if (document.title!=='Nimbo isolated fetch' || p.textContent!=='Browser-owned loopback fixture.' || r.x!==10 || r.y!==10 || r.width!==40 || r.height!==30) return false; document.getElementById('act').click(); return getComputedStyle(box).backgroundColor==='rgb(20, 180, 60)'; })()"#,
        move |value| *slot.borrow_mut() = Some(value));
    spin_render(&servo, &host, deadline, || Ok(result.borrow().is_some()), &mut |_| {})?;
    if !matches!(result.take(), Some(Ok(JSValue::Boolean(true)))) {
        return Err(io::Error::other("isolated DOM/CSS/JavaScript interaction contract failed"));
    }
    RENDER_STAGE.store(9, Ordering::SeqCst);
    spin_render(&servo, &host, deadline, || pix([20,180,60]), &mut |_| {})?;
    RENDER_STAGE.store(10, Ordering::SeqCst);
    // Host events can own WebView clones; release them before dropping the
    // last view handle so Servo issues its normal CloseWebView request.
    drop(host.take_events());
    drop(view);
    // Give normal close messages a bounded drain window before engine exit.
    // No rendering/callback is replayed after the last owned view is dropped.
    let close_deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < close_deadline {
        servo.spin_event_loop();
        drop(host.take_events());
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(host.take_events());
    drop(host);
    RENDER_STAGE.store(11, Ordering::SeqCst);
    drop(servo);
    RENDER_STAGE.store(12, Ordering::SeqCst);
    if !matches!(servo::windows_shutdown_router_outcome(), 1 | 2) {
        return Err(io::Error::other("standalone router shutdown outcome not confirmed"));
    }
    drop(context);
    RENDER_STAGE.store(13, Ordering::SeqCst);
    Ok(())
}

fn spin_render(servo: &Servo, host: &Rc<Host>, deadline: Instant,
    mut done: impl FnMut() -> io::Result<bool>, handle: &mut impl FnMut(Event)) -> io::Result<()> {
    while !done()? {
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "isolated standalone render deadline"));
        }
        servo.spin_event_loop();
        for event in host.take_events() {
            match event {
                Event::Frame(view) => view.paint(),
                Event::Crashed(_) | Event::Locked(_) => return Err(io::Error::other("isolated fixed page crashed or was blocked")),
                other => handle(other),
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}

fn probe_standalone_render(document: Vec<u8>) -> io::Result<()> {
    let root = std::env::temp_dir().join(format!("nimbo-servo-render-probe-{}", std::process::id()));
    std::fs::create_dir(&root)?;
    let _cleanup = Cleanup(root.clone());
    let program = root.join("child.exe");
    std::fs::copy(std::env::current_exe()?, &program)?;
    let angle = PathBuf::from(std::env::var_os("NIMBO_TEST_ANGLE_DIR").ok_or_else(|| io::Error::other("ANGLE build directory not provided"))?);
    for name in ["libEGL.dll", "libGLESv2.dll"] { std::fs::copy(angle.join(name), root.join(name))?; }
    if !Command::new("icacls").arg(&root).args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"]).status()?.success() {
        return Err(io::Error::other("temporary AppContainer render executable ACL failed"));
    }
    let raw = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(4, 4, DEADLINE)?));
    let typed = Arc::new(Mutex::new(IpcResourceBroker::<OwnedHandle>::new(4, 4, DEADLINE,
        IpcOobLimits::new(4096, 4096, 0)?)?));
    let page = ControlledPage::start(&format!("Nimbo.ServoRenderProbe.{}", std::process::id()),
        &program, &["--isolated-document-render"], raw)?;
    let mut bridge = IpcPageBridge::new(page, typed)?;
    offer_content(&mut bridge, document, DEADLINE)?;
    let exit = bridge.wait(45_000)?;
    if exit != Some(0) {
        return Err(io::Error::other(format!("standalone AppContainer page rendering failed: exit {exit:?}; stage = exit-10 on regular failure, exit-40 on watchdog; exit>=100 encodes constellation=(exit-100)/8 and embedder=(exit-100)%8; 1=receive, 2=context, 3=host, 4=engine start, 5=open view, 6=load, 7=pixels, 8=interaction, 9=updated pixels, 10=drop view, 11=drop engine, 12=drop graphics, 13=return")));
    }
    println!("ok: separate AppContainer engine rendered fetched HTML and verified CSS pixels plus JavaScript interaction");
    Ok(())
}

fn main() {
    // Matches ordinary desktop content-process routing, but installs the
    // experimental receiver hook before invoking the real upstream entry.
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() == 1 && args[0] == "--isolated-document-render" {
        // Diagnostic only: a blocked engine or destructor must not hide the last
        // reached stage. This is a failure exit, never a successful proof.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(36));
            let stage = RENDER_STAGE.load(Ordering::SeqCst);
            if stage == 11 {
                // Separate atomics avoid racing a constellation mark with an
                // embedder mark, and encode both in the Windows exit status.
                std::process::exit(100 + 8*i32::from(servo::windows_shutdown_probe_stage())
                    + i32::from(servo::windows_embedder_shutdown_probe_stage()));
            }
            std::process::exit(40 + i32::from(stage));
        });
        if let Err(error) = render_received_document() {
            eprintln!("isolated standalone page contract failed: {error}");
            std::process::exit(10 + i32::from(RENDER_STAGE.load(Ordering::SeqCst)));
        }
        return;
    }
    if let [flag, token] = args.as_slice() && flag == "--content-process" {
        assert_eq!(token, TOKEN);
        servo::install_windows_content_receive_probe(receive).unwrap();
        assert!(!servo::windows_content_js_probe_completed());
        servo::run_content_process(token.clone());
        assert!(servo::windows_content_js_probe_completed(), "restricted JavaScript engine init/shutdown was not completed");
        return;
    }
    assert!(args.is_empty());
    rustls::crypto::aws_lc_rs::default_provider().install_default().unwrap();
    servo::install_windows_content_spawn_probe(spawn).unwrap();
    let context = Rc::new(SoftwareRenderingContext::new(PhysicalSize::new(64, 64)).unwrap());
    context.make_current().unwrap();
    let host = Host::new(context.clone(), Shield::new(Vec::<String>::new()), ShieldRules { enabled: true, exceptions: BTreeSet::new() }, false);
    let servo = engine::start(EngineOptions { data: None, multiprocess: true }, Box::new(NoWaker), &host);
    let _view = host.open(&servo, url::Url::parse("about:blank").unwrap());
    let start = Instant::now();
    loop {
        match STATUS.load(Ordering::SeqCst) {
            1 => break,
            2 => panic!("isolated Servo content bootstrap failed"),
            _ => {}
        }
        assert!(start.elapsed() < Duration::from_secs(90), "actual constellation content spawn was not observed");
        servo.spin_event_loop();
        std::thread::sleep(Duration::from_millis(2));
    }
    let document = FETCHED_DOCUMENT.lock().expect("document slot").take().expect("verified fetched document");
    probe_standalone_render(document).expect("isolated standalone render proof failed");
    // Probe hook rejects continuation of the page. Exit process rather than
    // entering the ordinary shutdown path of a deliberately aborted script.
    std::process::exit(0);
}

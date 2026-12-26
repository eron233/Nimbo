//! Full-engine bootstrap probe, copied into the desktop test target by
//! prepare-servo-probe.ps1 in a disposable checkout. No network, no page
//! script, no old child-to-browser IPC. The actual Servo entry point runs.
use nimbo::engine::{self, EngineOptions, Host, ShieldRules};
use nimbo::shield::Shield;
use nimbo_ipc_upstream_bootstrap_lab::{offer_content, receive_content, offer_namespace, request_namespace, NamespaceScopedPage};
use nimbo_isolation::{ControlledPage, IpcPageBridge, IpcChildClient, IpcResourceBroker, IpcOobLimits, TransferBroker};
use servo::{EventLoopWaker, RenderingContext, SoftwareRenderingContext, UnprivilegedContent, WindowsProbeProcess, WindowsProbeNamespaceId};
use std::collections::BTreeSet;
use std::io;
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

#[derive(Clone)]
struct NoWaker;
impl EventLoopWaker for NoWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> { Box::new(self.clone()) }
    fn wake(&self) {}
}

fn receive() -> io::Result<(UnprivilegedContent, WindowsProbeNamespaceId)> {
    // SAFETY: only the trusted launcher supplies these dedicated handles,
    // and the process runs the probe before any page content can execute.
    let mut bridge = unsafe { IpcChildClient::from_inherited_control(std::io::stdin().lock(), std::io::stdout().lock()) };
    let content: UnprivilegedContent = receive_content(&mut bridge)?;
    if !matches!(&content, UnprivilegedContent::ScriptEventLoop(_)) || !content.opts().multiprocess {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected real multiprocess ScriptEventLoop initialization"));
    }
    let namespace = WindowsProbeNamespaceId(request_namespace(&mut bridge, DEADLINE)?);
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
struct ProbeOwner { _bridge: NamespaceScopedPage, _cleanup: Cleanup, _released: Released }
fn completed(result: io::Result<()>) {
    match result {
        Ok(()) => {
            assert!(OWNER_RELEASED.load(Ordering::SeqCst), "manager reported success before dropping the owner");
            println!("ok: actual Servo::run_content_process decoded and initialized UnprivilegedContent from the real constellation via AppContainer broker; restricted JavaScript engine init/shutdown completed; ProcessManager retained and reaped the isolated child through the actual constellation selector asynchronously; one namespace request mediated by the real allocator");
            STATUS.store(1, Ordering::SeqCst);
        },
        Err(error) => { eprintln!("real Servo process manager probe failed: {error}"); STATUS.store(2, Ordering::SeqCst); },
    }
}

fn spawn_inner(content: UnprivilegedContent, allocate: &mut dyn FnMut() -> io::Result<WindowsProbeNamespaceId>) -> io::Result<WindowsProbeProcess> {
    if !matches!(&content, UnprivilegedContent::ScriptEventLoop(_)) {
        return Err(io::Error::other("unexpected service-worker bootstrap"));
    }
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

fn main() {
    // Matches ordinary desktop content-process routing, but installs the
    // experimental receiver hook before invoking the real upstream entry.
    let args: Vec<_> = std::env::args().skip(1).collect();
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
    // Probe hook rejects continuation of the page. Exit process rather than
    // entering the ordinary shutdown path of a deliberately aborted script.
    std::process::exit(0);
}

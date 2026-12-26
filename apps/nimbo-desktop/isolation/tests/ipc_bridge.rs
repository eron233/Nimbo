//! End-to-end Windows control-channel bootstrap with real pipe endpoints.
//! The child never opens the browser process, and never supplies a PID or raw handle.
#[cfg(not(windows))]
fn main() { println!("skipped: Windows IPC bridge"); }

#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--ipc-child") {
        windows::isolated_body();
    } else {
        windows::appcontainer_bootstrap_receives_actual_duplex_channel_endpoints();
    }
}

#[cfg(windows)]
mod windows {
use nimbo_isolation::{
    ControlledPage, IpcChannel, IpcChannelRole, IpcChildClient, IpcOobBatch,
    IpcOobLimits, IpcPageBridge, IpcResourceBroker, ScopedRuntimePage, TransferBroker,
};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::OwnedHandle;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);
const MESSAGE: &[u8] = b"nimbo ipc bootstrap";
const RESPONSE: &[u8] = b"isolated reply";

pub fn appcontainer_bootstrap_receives_actual_duplex_channel_endpoints() {
    let fixture = Fixture::new();
    let raw = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(16, 8, LIMIT).unwrap()));
    let typed = Arc::new(Mutex::new(IpcResourceBroker::<OwnedHandle>::new(
        16, 8, LIMIT, IpcOobLimits::new(1024, 2048, 4096).unwrap(),
    ).unwrap()));
    let page = ControlledPage::start(
        &format!("Nimbo.IpcBridge.{}.page", std::process::id()),
        &fixture.program,
        &["--ipc-child"],
        raw.clone(),
    ).unwrap();
    let mut bridge = IpcPageBridge::new(page, typed.clone()).unwrap();
    let (child_reader, mut parent_writer) = std::io::pipe().unwrap();
    let (mut parent_reader, child_writer) = std::io::pipe().unwrap();
    let wire = bridge.issue_oob(IpcOobBatch {
        channels: vec![
            IpcChannel { handle: child_reader.into(), role: IpcChannelRole::Receiver },
            IpcChannel { handle: child_writer.into(), role: IpcChannelRole::Sender },
        ],
        ..IpcOobBatch::default()
    }).unwrap();

    // Present the first page's legitimate capabilities to another real
    // isolated child. It can submit the exact frame but cannot redeem it.
    let impostor_page = ControlledPage::start(
        &format!("Nimbo.IpcBridge.{}.impostor", std::process::id()),
        &fixture.program,
        &["--ipc-child"],
        raw,
    ).unwrap();
    let bridge_for_impostor = IpcPageBridge::new(impostor_page, typed).unwrap();
    let mut impostor = ScopedRuntimePage::new(bridge_for_impostor, 1).unwrap();
    struct Tracked(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for Tracked {
        fn drop(&mut self) { self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
    }
    let drops = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let receiver = impostor.register(Tracked(drops.clone()), "synthetic-scope").unwrap();
    impostor.announce(&wire, LIMIT).unwrap();
    let error = impostor.serve_one(LIMIT).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(impostor.is_closed(), "invalid peer's process and capabilities were not revoked");
    assert_eq!(drops.load(std::sync::atomic::Ordering::Relaxed), 1, "runtime registry retained endpoint after control closure");
    let closed = impostor.read(receiver, |_| -> std::io::Result<()> { panic!("closed runtime invoked") }).unwrap_err();
    assert_eq!(closed.kind(), std::io::ErrorKind::BrokenPipe);
    println!("ok: runtime receiver ownership released on control bridge failure");

    // The wrong peer did not consume any capability from the correct bundle.
    bridge.announce(&wire, LIMIT).unwrap();
    bridge.serve_one(LIMIT).unwrap();
    parent_writer.write_all(MESSAGE).unwrap();
    assert_eq!(bridge.wait(10_000).unwrap(), Some(0), "isolated child failed to use the granted endpoints");
    let mut reply = [0; RESPONSE.len()];
    parent_reader.read_exact(&mut reply).unwrap();
    assert_eq!(&reply, RESPONSE);
    println!("ok: wrong AppContainer denied; intended child received two pipe endpoints; duplex data verified");
}

pub fn isolated_body() {
    // SAFETY: these endpoints were inherited exclusively from ControlledPage,
    // which binds the response to this process's retained OS handle.
    let mut client = unsafe { IpcChildClient::from_inherited_control(std::io::stdin().lock(), std::io::stdout().lock()) };
    let wire = client.read_announced().unwrap();
    let received = client.redeem(&wire).unwrap();
    assert_eq!(received.channels.len(), 2);
    let mut channels = received.channels.into_iter();
    let reader = channels.next().unwrap();
    let writer = channels.next().unwrap();
    assert_eq!(reader.role, IpcChannelRole::Receiver);
    assert_eq!(writer.role, IpcChannelRole::Sender);
    let mut reader = File::from(reader.handle);
    let mut writer = File::from(writer.handle);
    let mut message = [0; MESSAGE.len()];
    reader.read_exact(&mut message).unwrap();
    assert_eq!(&message, MESSAGE);
    writer.write_all(RESPONSE).unwrap();
}

struct Fixture {
    root: PathBuf,
    program: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nimbo-ipc-bridge-test-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let program = root.join("child.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        assert!(Command::new("icacls").arg(&root)
            .args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"])
            .status().unwrap().success());
        Self { root, program }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
}

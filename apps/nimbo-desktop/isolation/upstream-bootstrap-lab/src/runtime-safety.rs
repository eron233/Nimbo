//! Proves the actual upstream MessageReader rejects legacy OOB before any
//! PID/handle recovery or mapping allocation, using a genuine AppContainer
//! child that writes both well-formed data and adversarial wire bytes.
#![cfg(windows)]
use ipc_channel::platform::{windows_restricted_runtime_channel, WindowsRestrictedRuntimeSender, WindowsRestrictedRuntimeReceiver, WINDOWS_RESTRICTED_RUNTIME_MAX};
use nimbo_isolation::*;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::io::OwnedHandle;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);
const SHORT: Duration = Duration::from_millis(100);
const CHANNELS: usize = 7;

fn header(data: u32, oob: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&data.to_le_bytes());
    bytes[4..].copy_from_slice(&oob.to_le_bytes());
    bytes
}

fn child() {
    // SAFETY: dedicated inherited control endpoints supplied by the broker.
    let mut client = unsafe { IpcChildClient::from_inherited_control(std::io::stdin().lock(), std::io::stdout().lock()) };
    let wire = client.read_announced().unwrap();
    let batch = client.redeem(&wire).unwrap();
    assert_eq!(batch.channels.len(), CHANNELS);
    assert!(batch.shared_memory.is_empty() && batch.big_data.is_none());
    let mut endpoints = batch.channels.into_iter().map(|endpoint| {
        assert_eq!(endpoint.role, IpcChannelRole::Sender);
        endpoint.handle
    });
    // First endpoint: use the restricted upstream sender API as intended.
    let mut tx = unsafe { WindowsRestrictedRuntimeSender::from_owned_handle(endpoints.next().unwrap()) };
    tx.send(b"first valid frame").unwrap();
    tx.send(&[]).unwrap();
    tx.send(&vec![0xa5; WINDOWS_RESTRICTED_RUNTIME_MAX]).unwrap();
    assert_eq!(tx.send(&vec![0; WINDOWS_RESTRICTED_RUNTIME_MAX + 1]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    tx.send(b"last valid frame").unwrap();
    let mut second = unsafe { WindowsRestrictedRuntimeSender::from_owned_handle(endpoints.next().unwrap()) };
    second.send(b"other valid frame").unwrap();

    // The remaining sender handles are deliberately used raw: a compromised
    // content process need not obey the client wrapper or its framing rules.
    let mut malicious: Vec<_> = endpoints.map(File::from).collect();
    // Exact upstream postcard shape: PID, channel handles, mapping handles
    // and claimed sizes, optional large-data receiver. None of these values
    // are opened/used by the test; they are rejected solely from OOB length.
    let raw_oob = postcard::to_stdvec(&(std::process::id(), vec![0x4141isize], vec![(0x4242isize, u64::MAX)], Some((0x4343isize, u64::MAX)))).unwrap();
    let mut forged = header(4, raw_oob.len() as u32).to_vec();
    forged.extend_from_slice(b"evil");
    forged.extend_from_slice(&raw_oob);
    malicious[0].write_all(&forged).unwrap();
    // Huge OOB and data fields with no bodies must be rejected on header alone.
    malicious[1].write_all(&header(0, u32::MAX)).unwrap();
    malicious[2].write_all(&header(WINDOWS_RESTRICTED_RUNTIME_MAX as u32 + 1, 0)).unwrap();
    // Partial header and partial payload must time out; keep endpoints alive
    // rather than allowing a pipe disconnect to masquerade as a timeout.
    malicious[3].write_all(&[4, 0]).unwrap();
    malicious[4].write_all(&header(4, 0)).unwrap();
    malicious[4].write_all(&[1, 2]).unwrap();
    std::thread::sleep(Duration::from_secs(2));
}

fn reject(receiver: &mut WindowsRestrictedRuntimeReceiver, kind: io::ErrorKind, timeout: Duration) {
    let started = Instant::now();
    let error = receiver.recv(timeout).unwrap_err();
    assert_eq!(error.kind(), kind, "{error}");
    assert!(started.elapsed() < Duration::from_secs(2), "unbounded hostile receive");
    assert!(receiver.is_closed());
    assert_eq!(receiver.recv(LIMIT).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--restricted-runtime-child") { child(); return; }
    let root = std::env::temp_dir().join(format!("nimbo-runtime-safety-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let _cleanup = Cleanup(root.clone());
    let program = root.join("child.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    assert!(Command::new("icacls").arg(&root).args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"]).status().unwrap().success());
    let raw = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(16, 16, LIMIT).unwrap()));
    let typed = Arc::new(Mutex::new(IpcResourceBroker::<OwnedHandle>::new(16, 16, LIMIT, IpcOobLimits::new(0, 0, 0).unwrap()).unwrap()));
    let page = ControlledPage::start(&format!("Nimbo.RuntimeSafety.{}", std::process::id()), &program, &["--restricted-runtime-child"], raw).unwrap();
    let bridge = IpcPageBridge::new(page, typed).unwrap();
    let mut scoped = ScopedRuntimePage::new(bridge, 2).unwrap();
    let mut receivers = Vec::new();
    let mut channels = Vec::new();
    for _ in 0..CHANNELS {
        let (tx, rx) = windows_restricted_runtime_channel().unwrap();
        channels.push(IpcChannel { role: IpcChannelRole::Sender, handle: tx.into_owned_handle().unwrap() });
        receivers.push(rx);
    }
    // Register the positive receivers before granting the corresponding child
    // endpoints. The wrapper owns the bridge and the receiver table together.
    // These scopes are synthetic and are never serialized to the page.
    let alpha = scoped.register(receivers.remove(0), ("laboratory-alpha", 1u64)).unwrap();
    let beta = scoped.register(receivers.remove(0), ("laboratory-beta", 1u64)).unwrap();
    let wire = scoped.issue_oob(IpcOobBatch { channels, ..IpcOobBatch::default() }).unwrap();
    scoped.announce(&wire, LIMIT).unwrap();
    scoped.serve_one(LIMIT).unwrap();
    assert_ne!(alpha, beta);
    for expected in [b"first valid frame".to_vec(), Vec::new(), vec![0xa5; WINDOWS_RESTRICTED_RUNTIME_MAX], b"last valid frame".to_vec()] {
        let (data, scope) = scoped.read(alpha, |rx| rx.recv(LIMIT)).unwrap();
        assert_eq!(data, expected);
        assert_eq!(*scope, ("laboratory-alpha", 1));
    }
    let (data, scope) = scoped.read(beta, |rx| rx.recv(LIMIT)).unwrap();
    assert_eq!(data, b"other valid frame");
    assert_eq!(*scope, ("laboratory-beta", 1));
    scoped.revoke(alpha);
    assert_eq!(scoped.read(alpha, |rx| rx.recv(LIMIT)).unwrap_err().kind(), io::ErrorKind::NotFound);
    // Keep beta registered until natural process exit so the test exercises
    // the connection-level teardown rather than a manual revocation.
    println!("ok: restricted runtime accepts repeated bounded data-only frames on real AppContainer IPC");
    println!("ok: broker-owned runtime receivers retain independent scopes and revoke on closure");
    reject(&mut receivers[0], io::ErrorKind::InvalidData, LIMIT);
    reject(&mut receivers[1], io::ErrorKind::InvalidData, LIMIT);
    reject(&mut receivers[2], io::ErrorKind::InvalidData, LIMIT);
    println!("ok: forged PID/channel/section/large-data handles and huge OOB/data headers rejected before legacy parser");
    reject(&mut receivers[3], io::ErrorKind::TimedOut, SHORT);
    reject(&mut receivers[4], io::ErrorKind::TimedOut, SHORT);
    println!("ok: partial header/payload deadlines revoke receiver, no fallback or retry");
    assert_eq!(scoped.wait(10_000).unwrap(), Some(0));
    assert!(scoped.is_closed());
    assert_eq!(scoped.read(beta, |_| -> io::Result<()> { panic!("closed runtime invoked") }).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    let (_tx, replacement) = windows_restricted_runtime_channel().unwrap();
    assert_eq!(scoped.register(replacement, ("laboratory-new", 2)).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    println!("ok: natural page exit irreversibly closes all remaining scoped runtime receivers");
}

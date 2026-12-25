//! Windows-only proof: use the actual ipc-channel 0.23.2 kernel channel
//! endpoints across two different processes, through the Nimbo broker.
//! Neither child-side endpoint opens a browser process or pipe by name.
//! The experimental protocol is one-shot and handle-free; not a Servo
//! runtime replacement. No public web access is enabled.
#[cfg(not(windows))]
compile_error!("This lab validates Windows isolation only");

#[cfg(windows)]
fn main() {
    use ipc_channel::platform::{
        windows_bootstrap_channel, WindowsBootstrapReceiver, WindowsBootstrapSender,
    };
    use nimbo_isolation::*;
    use std::fs::File;
    use std::io::Write;
    use std::os::windows::io::OwnedHandle;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const LIMIT: Duration = Duration::from_secs(10);
    const REQUEST: &[u8] = b"real upstream IPC bootstrap";
    const RESPONSE: &[u8] = b"AppContainer used actual ipc-channel endpoints";

    if std::env::args().nth(1).as_deref() == Some("--isolated-ipc-child") {
        // SAFETY: these stdin/stdout endpoints are passed exclusively by
        // ControlledPage; the broker alone writes the typed grants.
        let mut client = unsafe {
            IpcChildClient::from_inherited_control(
                std::io::stdin().lock(),
                std::io::stdout().lock(),
            )
        };
        let wire = client.read_announced().unwrap();
        let batch = client.redeem(&wire).unwrap();
        assert_eq!(batch.channels.len(), 2);
        assert!(batch.shared_memory.is_empty());
        assert!(batch.big_data.is_none());
        let mut channels = batch.channels.into_iter();
        let reader = channels.next().unwrap();
        let writer = channels.next().unwrap();
        assert_eq!(reader.role, IpcChannelRole::Receiver);
        assert_eq!(writer.role, IpcChannelRole::Sender);
        // SAFETY: trusted parent created the actual fresh endpoints below.
        let receiver = unsafe { WindowsBootstrapReceiver::from_owned_handle(reader.handle) };
        let sender = unsafe { WindowsBootstrapSender::from_owned_handle(writer.handle) };
        assert_eq!(receiver.recv_once(LIMIT).unwrap(), REQUEST);
        sender.send_once(RESPONSE).unwrap();
        return;
    }

    let root = std::env::temp_dir().join(format!("nimbo-upstream-bootstrap-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }
    let _cleanup = Cleanup(root.clone());
    let program = root.join("child.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    assert!(Command::new("icacls").arg(&root)
        .args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"])
        .status().unwrap().success());

    let raw = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(16, 8, LIMIT).unwrap()));
    let typed = Arc::new(Mutex::new(IpcResourceBroker::<OwnedHandle>::new(
        16, 8, LIMIT, IpcOobLimits::new(1024, 2048, 4096).unwrap(),
    ).unwrap()));
    let page = ControlledPage::start(
        &format!("Nimbo.Upstream.{}", std::process::id()), &program,
        &["--isolated-ipc-child"], raw,
    ).unwrap();
    let mut bridge = IpcPageBridge::new(page, typed).unwrap();

    // Both pairs originate through ipc-channel's actual Windows channel()
    // factory in the browser; no std::io::pipe stand-ins for these endpoints.
    let (parent_sender, child_receiver) = windows_bootstrap_channel().unwrap();
    let (child_sender, parent_receiver) = windows_bootstrap_channel().unwrap();
    let wire = bridge.issue_oob(IpcOobBatch {
        channels: vec![
            IpcChannel { handle: child_receiver.into_owned_handle().unwrap(), role: IpcChannelRole::Receiver },
            IpcChannel { handle: child_sender.into_owned_handle(), role: IpcChannelRole::Sender },
        ],
        ..IpcOobBatch::default()
    }).unwrap();
    bridge.announce(&wire, LIMIT).unwrap();
    bridge.serve_one(LIMIT).unwrap();
    parent_sender.send_once(REQUEST).unwrap();
    assert_eq!(parent_receiver.recv_once(LIMIT).unwrap(), RESPONSE);
    assert_eq!(bridge.wait(10_000).unwrap(), Some(0));

    // The strict bootstrap decoder rejects absurd sizes before allocating.
    let (malformed_sender, strict_receiver) = windows_bootstrap_channel().unwrap();
    let mut raw = File::from(malformed_sender.into_owned_handle());
    raw.write_all(&u32::MAX.to_le_bytes()).unwrap();
    assert_eq!(
        strict_receiver.recv_once(LIMIT).unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    // A silent writer cannot hold this receive operation beyond its deadline.
    let (_silent_sender, strict_receiver) = windows_bootstrap_channel().unwrap();
    let started = std::time::Instant::now();
    assert_eq!(
        strict_receiver.recv_once(Duration::from_millis(30)).unwrap_err().kind(),
        std::io::ErrorKind::TimedOut
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    println!("ok: actual ipc-channel 0.23.2 Windows endpoints used across AppContainer; strict frame rejects oversized input and times out");
}

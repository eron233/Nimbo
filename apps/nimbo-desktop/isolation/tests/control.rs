//! Proves a read-only synthetic resource reaches only the intended isolated process
//! through a single-use permit. No real files, credentials or browsing are involved.
#[cfg(not(windows))]
fn main() {
    println!("skipped: inherited control channel requires Windows");
}

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(windows)]
mod windows {
    use nimbo_isolation::{ControlledPage, TransferBroker, TransferToken};
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const CONTENT: &[u8] = b"synthetic Nimbo broker fixture";
    const LIMIT: Duration = Duration::from_secs(10);

    pub fn main() {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args.len() == 2 && args[0] == "--control-child" {
            child(Path::new(&args[1]));
            return;
        }

        if args == ["--lifecycle-child"] {
            std::io::stdout().write_all(&[1]).unwrap();
            std::io::stdout().flush().unwrap();
            let mut stop = [0; 1];
            std::io::stdin().read_exact(&mut stop).unwrap();
            assert_eq!(stop, [2]);
            return;
        }

        if args == ["--stall-child"] {
            // Deliberately retain the input pipe without ever reading it.
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        if args == ["--partial-child"] {
            std::io::stdout().write_all(&[0x42]).unwrap();
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        if args == ["--noisy-child"] {
            // A page can generate diagnostics even when the broker is idle.
            std::io::stderr().write_all(&[b'x'; 64 * 1024]).unwrap();
            std::io::stderr().flush().unwrap();
            std::io::stdout().write_all(&[1]).unwrap();
            std::io::stdout().flush().unwrap();
            return;
        }

        let fixture = Fixture::new();
        let broker = Arc::new(Mutex::new(TransferBroker::<OwnedHandle>::new(8, 4, LIMIT).unwrap()));
        let args = ["--control-child", fixture.secret.to_str().unwrap()];
        let mut page = ControlledPage::start(&format!("Nimbo.Control.{}.a", std::process::id()), &fixture.program, &args, broker.clone()).unwrap();
        let other = ControlledPage::start(&format!("Nimbo.Control.{}.b", std::process::id()), &fixture.program, &args, broker.clone()).unwrap();

        // A waiting child cannot hang the broker, and invalid sizes never reach it.
        assert_eq!(page.read_control(&mut [0; 1], Duration::from_millis(30)).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(page.write_control(&[0; 65]).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
        let token = page.offer(File::open(&fixture.secret).unwrap().into()).unwrap();
        assert!(other.redeem(token).unwrap().is_none(), "another page redeemed the permit");
        let mut forged = token.to_bytes();
        forged[0] ^= 1;
        assert!(page.redeem(TransferToken::from_bytes(forged)).unwrap().is_none(), "forged token accepted");

        page.write_control(&token.to_bytes()).unwrap();
        let mut request = [0; 16];
        page.read_control(&mut request, LIMIT).unwrap();
        assert_eq!(request, token.to_bytes(), "dedicated channel corrupted the token");
        let remote = page.redeem(TransferToken::from_bytes(request)).unwrap().expect("trusted permit denied");
        // The raw numeric value is valid only in the target process.
        page.write_control(&remote.to_le_bytes()).unwrap();
        let mut result = [0; 1];
        page.read_control(&mut result, LIMIT).unwrap();
        assert_eq!(result, [1], "isolated child could not read only the granted file");
        assert!(page.redeem(token).unwrap().is_none(), "permit reused");
        assert_eq!(page.wait(10_000).unwrap(), Some(0));

        let revoked = other.offer(File::open(&fixture.secret).unwrap().into()).unwrap();
        drop(other);
        assert!(page.redeem(revoked).unwrap().is_none(), "disconnected page permit survived");
        drop(page);
        println!("ok: dedicated inherited pipes; read-only resource delivered; forged, cross-page and repeated permits denied");

        let mut stalled = ControlledPage::start(&format!("Nimbo.Control.{}.stall", std::process::id()), &fixture.program, &["--stall-child"], broker.clone()).unwrap();
        let pending = stalled.offer(File::open(&fixture.secret).unwrap().into()).unwrap();
        let started = Instant::now();
        let mut timed_out = false;
        for _ in 0..4096 {
            match stalled.write_control_timeout(&[0xA5; 64], Duration::from_millis(40)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                    timed_out = true;
                    break;
                }
                Err(error) => panic!("unexpected stalled writer error: {error}"),
            }
        }
        assert!(timed_out, "a non-reading child never triggered the bounded write");
        assert!(started.elapsed() < Duration::from_secs(8), "stalled child held the broker");
        assert!(stalled.wait(5_000).unwrap().is_some(), "stalled page was not terminated");
        assert!(stalled.redeem(pending).unwrap().is_none(), "a stalled page retained a permit");
        assert!(stalled.offer(File::open(&fixture.secret).unwrap().into()).is_err(), "a failed page accepted a new resource");
        drop(stalled);
        println!("ok: full control pipe times out, cancels and revokes the page");

        let mut partial = ControlledPage::start(&format!("Nimbo.Control.{}.partial", std::process::id()), &fixture.program, &["--partial-child"], broker.clone()).unwrap();
        let mut partial_frame = [0; 2];
        let while_started = Instant::now();
        let error = loop {
            assert!(while_started.elapsed() < Duration::from_secs(5), "partial child never produced its initial byte");
            match partial.read_control(&mut partial_frame, Duration::from_millis(200)) {
                Err(error) if partial_frame[0] == 0x42 => break error,
                Err(error) if error.kind() == std::io::ErrorKind::TimedOut => continue,
                other => panic!("unexpected partial frame result: {other:?}"),
            }
        };
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(partial.wait(5_000).unwrap().is_some(), "incomplete frame did not revoke the page");
        drop(partial);
        println!("ok: incomplete control frame revokes the desynchronized channel");

        let mut noisy = ControlledPage::start(&format!("Nimbo.Control.{}.noisy", std::process::id()), &fixture.program, &["--noisy-child"], broker.clone()).unwrap();
        noisy.read_control(&mut result, LIMIT).unwrap();
        assert_eq!(result, [1]);
        assert_eq!(noisy.wait(10_000).unwrap(), Some(0));
        println!("ok: excessive page diagnostics cannot block the broker channel");

        // A normal child stays alive until explicitly asked to stop. Repeat
        // with the same synthetic name after dropping its owner to confirm
        // that the previous AppContainer registration no longer blocks it.
        drop(noisy);
        let lifecycle_name = format!("Nimbo.Control.{}.lifecycle", std::process::id());
        for _ in 0..2 {
            let mut child = ControlledPage::start(&lifecycle_name, &fixture.program, &["--lifecycle-child"], broker.clone()).unwrap();
            child.read_control(&mut result, LIMIT).unwrap();
            assert_eq!(result, [1]);
            assert_eq!(child.wait(0).unwrap(), None);
            let observer = child.exit_observer().unwrap();
            assert_eq!(observer.wait(0).unwrap(), None);
            let waiter = std::thread::spawn(move || {
                assert_eq!(observer.wait(10_000).unwrap(), Some(0));
                observer
            });
            child.write_control(&[2]).unwrap();
            assert_eq!(child.wait(10_000).unwrap(), Some(0));
            let observer = waiter.join().unwrap();
            drop(child);
            assert_eq!(observer.wait(0).unwrap(), Some(0));
            drop(observer);
        }
        println!("ok: controlled child cooperative exit and container reuse; independent bounded observer verified");

    }

    fn child(secret: &Path) {
        assert!(File::open(secret).is_err(), "isolated child could open private fixture directly");
        let mut token = [0; 16];
        std::io::stdin().read_exact(&mut token).unwrap();
        std::io::stdout().write_all(&token).unwrap();
        std::io::stdout().flush().unwrap();

        let mut bytes = [0; 8];
        std::io::stdin().read_exact(&mut bytes).unwrap();
        let raw = u64::from_le_bytes(bytes);
        assert_ne!(raw, 0);
        let mut file = unsafe { File::from_raw_handle(raw as usize as _) };
        let mut text = Vec::new();
        file.read_to_end(&mut text).unwrap();
        assert_eq!(text, CONTENT);
        assert!(file.write_all(b"not allowed").is_err(), "granted resource was writable");
        std::io::stdout().write_all(&[1]).unwrap();
        std::io::stdout().flush().unwrap();
    }

    struct Fixture {
        root: PathBuf,
        secret: PathBuf,
        program: PathBuf,
    }
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("nimbo-control-test-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let secret = root.join("private.txt");
            std::fs::write(&secret, CONTENT).unwrap();
            let program_folder = root.join("program");
            std::fs::create_dir(&program_folder).unwrap();
            let program = program_folder.join("page.exe");
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
            // Only the synthetic executable folder, not the private file.
            assert!(Command::new("icacls").arg(&program_folder).args(["/grant", "*S-1-15-2-1:(OI)(CI)(RX)", "/T", "/Q"]).status().unwrap().success());
            Self { root, secret, program }
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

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
    use std::time::Duration;

    const CONTENT: &[u8] = b"synthetic Nimbo broker fixture";
    const LIMIT: Duration = Duration::from_secs(10);

    pub fn main() {
        let args: Vec<_> = std::env::args().skip(1).collect();
        if args.len() == 2 && args[0] == "--control-child" {
            child(Path::new(&args[1]));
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

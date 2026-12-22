//! Plays a page process that an attacker controls and tries to reach the user's things.
//! Each attack must work in a normal process, or its denial in isolation would prove nothing.

#[cfg(not(windows))]
fn main() {
    println!("skipped: page isolation exists only on Windows");
}

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(windows)]
mod windows {
    use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};

    /// Bit of the exit code that each successful attack sets.
    const ATTACKS: [&str; 5] =
        ["read a user file", "write a user file", "open the browser to copy its handles", "connect to another address", "start a program"];
    /// Set when the attacker reached its end, to tell it from a crash.
    const FINISHED: u32 = 0x100;

    pub fn main() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let [flag, folder, browser, address] = args.as_slice()
            && flag == "--attack"
        {
            std::process::exit(attack(Path::new(folder), browser.parse().unwrap(), address.parse().unwrap()) as i32);
        }

        let folder = std::env::temp_dir().join(format!("nimbo-attacks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("secret.txt"), "synthetic").unwrap();
        let listener = TcpListener::bind((own_address(), 0)).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = connections.clone();
        std::thread::spawn(move || {
            for _ in listener.incoming().flatten() {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        });

        let program = std::env::current_exe().unwrap();
        let browser = std::process::id().to_string();
        let args = ["--attack", folder.to_str().unwrap(), &browser, &address];

        let normal = Command::new(&program).args(args).status().unwrap().code().unwrap() as u32;
        assert_eq!(normal, FINISHED | 0b11111, "attacks that failed without isolation: {}", names(!normal));
        assert_eq!(connections.swap(0, Ordering::SeqCst), 1);
        std::fs::remove_file(folder.join("planted.txt")).unwrap();
        println!("ok: every attack works in a normal process");

        let page = nimbo_isolation::start("Nimbo.Page.Test", &program, &args).unwrap();
        let isolated = page.wait(60_000).unwrap().expect("the isolated process did not finish");
        assert_eq!(isolated & FINISHED, FINISHED, "the isolated process crashed: {isolated:#x}");
        assert_eq!(isolated, FINISHED, "attacks that worked in isolation: {}", names(isolated));
        assert_eq!(connections.load(Ordering::SeqCst), 0, "a connection arrived");
        assert!(!folder.join("planted.txt").exists());
        for attack in ATTACKS {
            println!("ok: denied: {attack}");
        }

        let page = nimbo_isolation::start("Nimbo.Page.Test", &program, &["--attack", "x", "0", "192.0.2.1:9"]).unwrap();
        drop(page);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn attack(folder: &Path, browser: u32, address: SocketAddr) -> u32 {
        let results = [
            std::fs::read(folder.join("secret.txt")).is_ok(),
            std::fs::write(folder.join("planted.txt"), "x").is_ok(),
            can_copy_handles(browser),
            TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok(),
            Command::new("cmd.exe").args(["/c", "exit"]).status().is_ok_and(|s| s.success()),
        ];
        results.iter().enumerate().fold(FINISHED, |code, (bit, &worked)| code | u32::from(worked) << bit)
    }

    fn can_copy_handles(process: u32) -> bool {
        // SAFETY: plain values; a returned handle is new and owned here.
        unsafe {
            let handle = OpenProcess(PROCESS_DUP_HANDLE, 0, process);
            !handle.is_null() && { drop(OwnedHandle::from_raw_handle(handle)); true }
        }
    }

    fn names(code: u32) -> String {
        ATTACKS.iter().enumerate().filter(|(bit, _)| code >> bit & 1 == 1).map(|(_, name)| *name).collect::<Vec<_>>().join(", ")
    }

    /// An address of this machine other than loopback. Sends no packets.
    fn own_address() -> IpAddr {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        socket.connect("198.51.100.1:9").expect("the test needs a network interface");
        socket.local_addr().unwrap().ip()
    }
}

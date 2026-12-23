//! Exercise native persistence across separate Windows processes.
#![cfg(windows)]
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

struct SessionFixture {
    directory: PathBuf,
}

impl SessionFixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "nimbo-win32-session-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        Self { directory }
    }

    fn path(&self) -> PathBuf {
        self.directory.join("offline.nms")
    }

    fn command(&self, mode: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nimbo-desktop"));
        command.args([mode, "--session-file"]).arg(self.path());
        command
    }
}

impl Drop for SessionFixture {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.path());
        let _ = fs::remove_file(self.directory.join("offline.nms.lock"));
        let _ = fs::remove_dir(&self.directory);
    }
}

fn assert_marker(output: &Output, marker: &str) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(marker));
}

#[test]
fn native_session_survives_restart() {
    let fixture = SessionFixture::new();
    let first = fixture.command("--session-smoke").output().unwrap();
    assert_marker(&first, "Nimbo Win32 session saved: passed");
    let saved = fs::read(fixture.path()).unwrap();
    let second = fixture.command("--session-smoke").output().unwrap();
    assert_marker(&second, "Nimbo Win32 session restored: passed");
    assert_eq!(saved, fs::read(fixture.path()).unwrap());
}

#[test]
fn native_session_restores_after_the_writer_is_terminated() {
    let fixture = SessionFixture::new();
    let mut child = fixture
        .command("--session-checkpoint-smoke")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let reader = BufReader::new(child.stdout.take().unwrap());
    let (report, wait) = mpsc::sync_channel(1);
    let receive = thread::spawn(move || {
        let found = reader
            .lines()
            .map_while(Result::ok)
            .any(|line| line == "Nimbo Win32 session checkpoint: passed");
        let _ = report.send(found);
    });

    // Always stop the owned process, including if no checkpoint arrives.
    let checkpoint = wait.recv_timeout(Duration::from_secs(10));
    let terminated = child.kill();
    let status = child.wait().unwrap();
    receive.join().unwrap();

    assert_eq!(checkpoint, Ok(true));
    terminated.expect("checkpoint writer was still running");
    assert!(!status.success());
    let saved = fs::read(fixture.path()).unwrap();
    let reopened = fixture.command("--session-smoke").output().unwrap();
    assert_marker(&reopened, "Nimbo Win32 session restored: passed");
    assert_eq!(saved, fs::read(fixture.path()).unwrap());
}

#[test]
fn named_profiles_and_private_windows_keep_separate_state() {
    let fixture = SessionFixture::new();
    let profile_root = fixture.directory.join("Nimbo").join("Profiles");
    let profile = |name: &str| {
        Command::new(env!("CARGO_BIN_EXE_nimbo-desktop"))
            .args(["--session-smoke", "--profile", name])
            .env("LOCALAPPDATA", &fixture.directory)
            .output()
            .unwrap()
    };
    let path = |name: &str| {
        profile_root
            .join(format!("profile-{name}"))
            .join("session.nms")
    };

    let first = profile("Research");
    assert_marker(&first, "Nimbo Win32 session saved: passed");
    let research = fs::read(path("research")).unwrap();
    assert!(!path("personal").exists());

    let private = Command::new(env!("CARGO_BIN_EXE_nimbo-desktop"))
        .args(["--private", "--smoke"])
        .env("LOCALAPPDATA", &fixture.directory)
        .output()
        .unwrap();
    assert_marker(&private, "Nimbo Win32 private window starts fresh: passed");
    assert_eq!(fs::read(path("research")).unwrap(), research);
    assert_eq!(fs::read_dir(&profile_root).unwrap().count(), 1);

    let refused = Command::new(env!("CARGO_BIN_EXE_nimbo-desktop"))
        .args(["--private", "--smoke", "--profile", "NeverCreate"])
        .env("LOCALAPPDATA", &fixture.directory)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(!path("nevercreate").parent().unwrap().exists());

    let second = profile("personal");
    assert_marker(&second, "Nimbo Win32 session saved: passed");
    let reopened = profile("RESEARCH");
    assert_marker(&reopened, "Nimbo Win32 session restored: passed");
    assert_eq!(fs::read(path("research")).unwrap(), research);

    for name in ["research", "personal"] {
        let directory = profile_root.join(format!("profile-{name}"));
        fs::remove_file(directory.join("session.nms")).unwrap();
        fs::remove_file(directory.join("session.nms.lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
    fs::remove_dir(&profile_root).unwrap();
    fs::remove_dir(fixture.directory.join("Nimbo")).unwrap();
}

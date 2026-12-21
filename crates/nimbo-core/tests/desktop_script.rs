use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(script: &[u8]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_nimbo-lab"))
        .arg("--desktop-script")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process.stdin.take().unwrap().write_all(script).unwrap();
    process.wait_with_output().unwrap()
}

#[test]
fn actual_binary_drives_offline_desktop_model() {
    let output = run(b"documents\r\nnew\nabout\nprev\nprev\nclose\nreopen\nback\nforward\n");
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().lines().collect::<Vec<_>>(),
        [
            "tabs=1 selected=1 id=1 address=nimbo://newtab",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=2 selected=2 id=2 address=nimbo://newtab",
            "tabs=2 selected=2 id=2 address=nimbo://about",
            "tabs=2 selected=1 id=1 address=nimbo://documents",
            "tabs=2 selected=2 id=2 address=nimbo://about",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=2 selected=2 id=3 address=nimbo://about",
            "tabs=2 selected=2 id=3 address=nimbo://newtab",
            "tabs=2 selected=2 id=3 address=nimbo://about",
        ],
    );
}

#[test]
fn rejects_unapproved_input_before_running_any_commands() {
    for script in [b"new\nhttps://example.invalid\n".as_slice(), b"new\nnew extra\n", b"\xff"] {
        let output = run(script);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn rejects_oversized_input_before_running() {
    let output = run(&vec![b' '; 8193]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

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

#[test]
fn go_opens_only_named_local_pages_in_the_current_tab() {
    let output = run(b"go nimbo://documents\ngo nimbo://documents\ngo nimbo://about\nback\nback\nforward\nnew\ngo nimbo://about\ngo nimbo://newtab\nback\nprev\n");
    assert!(output.status.success(), "{:?}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().lines().collect::<Vec<_>>(),
        [
            "tabs=1 selected=1 id=1 address=nimbo://newtab",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=1 selected=1 id=1 address=nimbo://about",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=1 selected=1 id=1 address=nimbo://newtab",
            "tabs=1 selected=1 id=1 address=nimbo://documents",
            "tabs=2 selected=2 id=2 address=nimbo://newtab",
            "tabs=2 selected=2 id=2 address=nimbo://about",
            "tabs=2 selected=2 id=2 address=nimbo://newtab",
            "tabs=2 selected=2 id=2 address=nimbo://about",
            "tabs=2 selected=1 id=1 address=nimbo://documents",
        ],
    );
}

#[test]
fn go_rejects_every_noncanonical_destination_before_execution() {
    for address in [
        "https://example.invalid",
        "file:///tmp/fixture",
        "nimbo://fixture",
        "nimbo://documents/",
        "nimbo://documents?x=1",
        "nimbo://documents#x",
        "nimbo://%64ocuments",
        "NIMBO://documents",
        "nimbo://about extra",
        " nimbo://about",
        "",
    ] {
        let output = run(format!("new\ngo {address}\n").as_bytes());
        assert!(!output.status.success(), "{address:?}");
        assert!(output.stdout.is_empty(), "{address:?}");
    }
}

#[test]
fn favorites_are_unique_shared_and_only_live_for_one_script() {
    let output = run(b"go nimbo://about\nmark\nmark\ngo nimbo://documents\nmark\nlist-marks\nnew\nopen-mark nimbo://about\nback\nprev\nunmark nimbo://about\nopen-mark nimbo://about\nlist-marks\n");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("tabs=2 selected=2 id=2 address=nimbo://about\ntabs=2 selected=2 id=2 address=nimbo://newtab"));
    assert_eq!(stdout.lines().filter(|line| line.starts_with("favorites=")).collect::<Vec<_>>(),
        ["favorites=nimbo://documents,nimbo://about", "favorites=nimbo://documents"]);
    assert!(stdout.lines().last().unwrap().ends_with("id=1 address=nimbo://documents"));
    let fresh = run(b"list-marks\n");
    assert!(fresh.status.success());
    assert!(String::from_utf8(fresh.stdout).unwrap().contains("\nfavorites=\n"));
}

#[test]
fn favorites_refuse_unknown_urls_before_executing_the_script() {
    for command in ["open-mark https://example.invalid", "open-mark file:///tmp/x",
                    "open-mark nimbo://fixture", "unmark nimbo://about?x=1"] {
        let output = run(format!("mark\n{command}\n").as_bytes());
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn history_reads_only_the_active_tab_and_keeps_forward_until_a_new_commit() {
    let output = run(b"documents\nabout\nback\nhistory\nforward\nback\nnew\nabout\nhistory\nprev\nhistory\nback\nabout\nforward\nhistory\n");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().filter(|line| line.starts_with("history=")).collect::<Vec<_>>(), [
        "history=nimbo://newtab,*nimbo://documents,nimbo://about",
        "history=nimbo://newtab,*nimbo://about",
        "history=nimbo://newtab,*nimbo://documents,nimbo://about",
        "history=nimbo://newtab,*nimbo://about",
    ]);
    assert!(stdout.contains("id=1 address=nimbo://documents\ntabs=1 selected=1 id=1 address=nimbo://about\ntabs=1 selected=1 id=1 address=nimbo://documents"));
    assert_eq!(stdout.lines().last(), Some("tabs=2 selected=1 id=1 address=nimbo://about"));
}

#[test]
fn invalid_history_syntax_stops_the_whole_script() {
    let output = run(b"documents\nhistory extra\n");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn clear_history_keeps_current_page_and_other_tab() {
    let output = run(b"documents\nabout\nback\nnew\nabout\nmark\nprev\nclear-history\nhistory\nback\nforward\nhistory\nnext\nhistory\nlist-marks\n");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let history: Vec<_> = stdout.lines().filter(|line| line.starts_with("history=")).collect();
    assert_eq!(history, [
        "history=*nimbo://documents",
        "history=*nimbo://documents",
        "history=nimbo://newtab,*nimbo://about",
    ]);
    assert!(stdout.lines().any(|line| line == "favorites=nimbo://about"));
}

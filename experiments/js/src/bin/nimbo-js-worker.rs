//! One-shot worker for trusted built-in fixtures; never accepts script source.
#![deny(unsafe_code)]
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../windows_limits.rs"]
mod windows_limits;
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../windows_identity.rs"]
mod windows_identity;
use std::{io::{self, Write}, process::ExitCode};
use nimbo_core::worker::{encode_response, expected_count, WorkerAction, MAX_ACTIONS};
use nimbo_js_lab::bridge::{Action, DomLab};

#[cfg(windows)]
fn isolated_fixture(expected_sid: &str) -> Result<(), ()> {
    windows_identity::require_capability_free_appcontainer(expected_sid)?;
    let _resource_job = windows_limits::install().map_err(|_| ())?;
    let mut lab = DomLab::new().map_err(|_| ())?;
    lab.dispatch(Action::Increment).map_err(|_| ())?;
    if lab.document().simple_text("status").map_err(|_| ())? != "1" { return Err(()); }
    let wasm = nimbo_js_lab::wasm::fixture_document().map_err(|_| ())?;
    if wasm.simple_text("status").map_err(|_| ())? != "42" { return Err(()); }
    Ok(())
}

fn run() -> Result<(), ()> {
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().as_deref() == Some(std::ffi::OsStr::new("--isolated-fixture-smoke")) {
            let sid=args.next().ok_or(())?;
            if args.next().is_some() { return Err(()); }
            return isolated_fixture(sid.to_str().ok_or(())?);
        }
    }
    // No script or DOM processing until Windows confirms resource limits.
    #[cfg(windows)]
    let _resource_job = windows_limits::install().map_err(|_| ())?;
    let mut actions = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if actions.len() == MAX_ACTIONS { return Err(()); }
        let action = WorkerAction::parse(arg.to_str().ok_or(())?).ok_or(())?;
        actions.push(action);
    }
    let expected = expected_count(&actions).map_err(|_| ())?;
    let mut lab = DomLab::new().map_err(|_| ())?;
    for action in actions {
        lab.dispatch(match action {
            WorkerAction::Increment => Action::Increment,
            WorkerAction::Reset => Action::Reset,
        }).map_err(|_| ())?;
    }
    let count: u32 = lab.document().simple_text("status").map_err(|_| ())?.parse().map_err(|_| ())?;
    if count != expected { return Err(()); }
    io::stdout().lock().write_all(&encode_response(count)).map_err(|_| ())
}

fn main() -> ExitCode {
    match run() { Ok(()) => ExitCode::SUCCESS, Err(()) => ExitCode::FAILURE }
}

//! One-shot worker for trusted built-in fixtures; never accepts script source.
#![deny(unsafe_code)]
#[cfg(windows)]
#[allow(unsafe_code)]
#[path = "../windows_limits.rs"]
mod windows_limits;
use std::{io::{self, Write}, process::ExitCode};
use nimbo_core::worker::{encode_response, expected_count, WorkerAction, MAX_ACTIONS};
use nimbo_js_lab::bridge::{Action, DomLab};

fn run() -> Result<(), ()> {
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

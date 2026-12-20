use std::{path::Path, process::{Command,Stdio}, time::Duration};
use nimbo_core::worker::{run_worker, WorkerAction::*, WorkerError, MAX_TIMEOUT};

fn executable() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_nimbo-js-worker"))
}
const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn separate_worker_runs_javascript_and_dom_actions() {
    assert_eq!(run_worker(executable(), &[Increment,Increment,Reset,Increment], DEADLINE),Ok(1));
}

#[test]
fn fresh_process_does_not_share_previous_document() {
    assert_eq!(run_worker(executable(), &[Increment,Increment], DEADLINE),Ok(2));
    assert_eq!(run_worker(executable(), &[Increment], DEADLINE),Ok(1));
}

#[test]
fn immediate_deadline_terminates_child_and_next_request_still_works() {
    assert_eq!(run_worker(executable(), &[Increment], Duration::ZERO),Err(WorkerError::Timeout));
    assert_eq!(run_worker(executable(), &[Increment], DEADLINE),Ok(1));
}

#[test]
fn missing_executable_is_a_spawn_error() {
    let missing = executable().with_file_name("nimbo-missing-worker-do-not-create.exe");
    assert_eq!(run_worker(&missing,&[Increment],DEADLINE),Err(WorkerError::Spawn));
}

#[test]
fn worker_rejects_unknown_action_without_output() {
    let output = Command::new(executable()).arg("unknown").stdin(Stdio::null()).output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn rejects_requests_above_timeout_budget() {
    assert_eq!(run_worker(executable(),&[Increment], MAX_TIMEOUT + Duration::from_secs(1)),Err(WorkerError::InvalidRequest));
}

#[test]
fn maximum_batch_completes_within_resource_policy() {
    use nimbo_core::worker::MAX_ACTIONS;
    assert_eq!(run_worker(executable(), &[Increment; MAX_ACTIONS], DEADLINE), Ok(MAX_ACTIONS as u32));
}

#[test]
fn worker_rejects_oversized_direct_request() {
    use nimbo_core::worker::MAX_ACTIONS;
    let output = Command::new(executable()).args(std::iter::repeat_n("increment", MAX_ACTIONS + 1))
        .stdin(Stdio::null()).output().unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

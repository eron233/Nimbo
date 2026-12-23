//! Supervisor for a trusted, one-shot laboratory worker. Not an OS sandbox.
use std::{io::Read, path::Path, process::{Child, Command, Stdio}, sync::mpsc, thread, time::{Duration, Instant}};

pub const MAX_ACTIONS: usize = 32;
pub const MAX_TIMEOUT: Duration = Duration::from_secs(10);
pub const RESPONSE_LEN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerAction { Increment, Reset }
impl WorkerAction {
    pub fn argument(self) -> &'static str {
        match self { Self::Increment => "increment", Self::Reset => "reset" }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s { "increment" => Some(Self::Increment), "reset" => Some(Self::Reset), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerError { InvalidRequest, Spawn, Io, Timeout, Exit, Protocol }

pub fn expected_count(actions: &[WorkerAction]) -> Result<u32, WorkerError> {
    if actions.is_empty() || actions.len() > MAX_ACTIONS { return Err(WorkerError::InvalidRequest); }
    Ok(actions.iter().fold(0, |count, action| match action {
        WorkerAction::Increment => count + 1, WorkerAction::Reset => 0,
    }))
}

pub fn encode_response(count: u32) -> [u8; RESPONSE_LEN] {
    let mut bytes = *b"NJS1\0\0\0\0";
    bytes[4..].copy_from_slice(&count.to_le_bytes());
    bytes
}

fn decode_response(bytes: &[u8], expected: u32) -> Result<u32, WorkerError> {
    if bytes.len() != RESPONSE_LEN || &bytes[..4] != b"NJS1" { return Err(WorkerError::Protocol); }
    let count = u32::from_le_bytes(bytes[4..].try_into().map_err(|_| WorkerError::Protocol)?);
    if count != expected { return Err(WorkerError::Protocol); }
    Ok(count)
}

/// Only a trusted absolute executable path supplied by the application is supported.
/// One child, fixed actions, null stdin/stderr, bounded stdout, no shell.
/// The worker must not launch descendants. OS permission and memory limits are not set.
pub fn run_worker(executable: &Path, actions: &[WorkerAction], timeout: Duration) -> Result<u32, WorkerError> {
    let expected = expected_count(actions)?;
    if !executable.is_absolute() || timeout > MAX_TIMEOUT { return Err(WorkerError::InvalidRequest); }
    let start = Instant::now();
    let child = Command::new(executable)
        .args(actions.iter().map(|a| a.argument()))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_| WorkerError::Spawn)?;
    let bytes = collect_bounded_stdout(child, start, timeout, RESPONSE_LEN)?;
    decode_response(&bytes, expected)
}

/// Collect one trusted child with piped stdout and no descendants. The
/// caller's start time can include process creation in the deadline.
pub fn collect_bounded_stdout(
    mut child: Child, start: Instant, timeout: Duration, limit: usize,
) -> Result<Vec<u8>, WorkerError> {
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill(); let _ = child.wait();
        return Err(WorkerError::Io);
    };
    let (tx, rx) = mpsc::sync_channel(1);
    // Read at most one byte beyond the frame. Closing the pipe prevents unbounded buffering.
    if thread::Builder::new().spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.take((limit as u64).saturating_add(1)).read_to_end(&mut bytes);
        let _ = tx.send(result.map(|_| bytes));
    }).is_err() {
        let _ = child.kill(); let _ = child.wait();
        return Err(WorkerError::Io);
    }

    loop {
        if start.elapsed() >= timeout {
            let _ = child.kill();
            child.wait().map_err(|_| WorkerError::Io)?;
            return Err(WorkerError::Timeout);
        }
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => return Err(WorkerError::Exit),
            Ok(Some(_)) => {
                let remaining = timeout.saturating_sub(start.elapsed());
                let bytes = rx.recv_timeout(remaining).map_err(|e| match e {
                    mpsc::RecvTimeoutError::Timeout => WorkerError::Timeout,
                    mpsc::RecvTimeoutError::Disconnected => WorkerError::Io,
                })?.map_err(|_| WorkerError::Io)?;
                return if bytes.len() > limit { Err(WorkerError::Protocol) } else { Ok(bytes) };
            }
            Ok(None) => thread::sleep(Duration::from_millis(5).min(timeout.saturating_sub(start.elapsed()))),
            Err(_) => {
                let _ = child.kill(); let _ = child.wait();
                return Err(WorkerError::Io);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorkerAction::*;
    #[test] fn counts_typed_actions_and_resets() {
        assert_eq!(expected_count(&[Increment,Increment,Reset,Increment]),Ok(1));
        assert_eq!(WorkerAction::parse("increment"),Some(Increment));
        assert_eq!(WorkerAction::parse("unknown"),None);
    }
    #[test] fn rejects_empty_and_excessive_requests() {
        assert_eq!(expected_count(&[]),Err(WorkerError::InvalidRequest));
        assert_eq!(expected_count(&[Increment;MAX_ACTIONS+1]),Err(WorkerError::InvalidRequest));
    }
    #[test] fn strict_frame_and_expected_value() {
        let frame = encode_response(2);
        assert_eq!(decode_response(&frame,2),Ok(2));
        assert_eq!(decode_response(&frame,1),Err(WorkerError::Protocol));
        assert_eq!(decode_response(&frame[..7],2),Err(WorkerError::Protocol));
        let mut extra = frame.to_vec(); extra.push(0);
        assert_eq!(decode_response(&extra,2),Err(WorkerError::Protocol));
        let mut wrong = frame; wrong[0] = b'X';
        assert_eq!(decode_response(&wrong,2),Err(WorkerError::Protocol));
    }
    #[test] fn rejects_relative_executable_before_launch() {
        assert_eq!(run_worker(Path::new("nimbo-js-worker"),&[Increment],Duration::from_secs(1)),Err(WorkerError::InvalidRequest));
    }
}

//! Starts a process that a web page may take over without gaining the user's powers.
//!
//! The process runs in an AppContainer with no capabilities, so Windows denies it the user's
//! files, the network and other processes, and in a job that forbids starting programs.
//! `tests/attacks.rs` proves each denial against a process started normally.
//! Not used by the browser yet: see docs/superpowers/specs/2026-12-22-windows-page-isolation-design.md.
#![cfg(windows)]

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{from_ref, null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::{ConnectionId, TransferBroker, TransferToken};
use crate::control_pipe::ControlWriter;

use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT, WAIT_FAILED,
};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile};
use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// The only variables a page process receives; others may hold the user's secrets.
/// Windows needs LOCALAPPDATA to find the storage of the container.
const ENVIRONMENT: [&str; 2] = ["LOCALAPPDATA", "SystemRoot"];

fn process_signalled(status: u32, last_error: impl FnOnce() -> io::Error) -> io::Result<bool> {
    match status {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        WAIT_FAILED => Err(last_error()),
        _ => Err(io::Error::other(format!("unexpected process wait status {status:#x}"))),
    }
}

#[cfg(test)]
mod wait_status_tests {
    use super::*;

    #[test]
    fn exit_timeout_and_os_failure_are_distinct() {
        assert!(process_signalled(WAIT_OBJECT_0, || panic!("unexpected OS error")).unwrap());
        assert!(!process_signalled(WAIT_TIMEOUT, || panic!("unexpected OS error")).unwrap());
        let error = process_signalled(WAIT_FAILED, || io::Error::from_raw_os_error(6)).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(6));
        assert!(process_signalled(42, || panic!("unexpected OS error")).is_err());
    }
}

/// A running page process. Dropping it ends the process and removes its container.
pub struct Page {
    process: OwnedHandle,
    pid: u32,
    job: OwnedHandle,
    _container: Container,
}

fn wait_process(process: &OwnedHandle, milliseconds: u32) -> io::Result<Option<u32>> {
    let mut code = 0;
    // SAFETY: the handle is owned and open; `code` outlives the call.
    unsafe {
        if !process_signalled(WaitForSingleObject(process.as_raw_handle(), milliseconds), io::Error::last_os_error)? {
            return Ok(None);
        }
        check(GetExitCodeProcess(process.as_raw_handle(), &mut code))?;
    }
    Ok(Some(code))
}

/// A browser-local observation capability. Holds neither the job nor the
/// control channel and exposes no raw handle or process-opening operation.
pub struct PageExitObserver(OwnedHandle);

impl PageExitObserver {
    /// None on timeout; otherwise the exit code from the observed process.
    pub fn wait(&self, milliseconds: u32) -> io::Result<Option<u32>> {
        wait_process(&self.0, milliseconds)
    }
}

impl Page {
    /// None if the process is still running after `milliseconds`.
    pub fn wait(&self, milliseconds: u32) -> io::Result<Option<u32>> {
        wait_process(&self.process, milliseconds)
    }

    fn exit_observer(&self) -> io::Result<PageExitObserver> {
        let mut observed = null_mut();
        // SAFETY: self owns the actual launch handle. Both source and target
        // are this process; only wait/query rights, non-inheritable, no PID.
        unsafe {
            check(DuplicateHandle(GetCurrentProcess(), self.process.as_raw_handle(),
                GetCurrentProcess(), &mut observed,
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, 0))?;
            Ok(PageExitObserver(OwnedHandle::from_raw_handle(observed)))
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if matches!(self.wait(0), Ok(Some(_))) {
            return;
        }
        // SAFETY: both handles are owned and open. The container can only be removed once the
        // process has ended.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
            WaitForSingleObject(self.process.as_raw_handle(), 5_000);
        }
    }
}

/// `name` identifies the container: at most 64 letters, digits, dots or dashes. Processes with
/// the same name could reach each other, so an existing name is refused. Containers must be
/// allowed to read `program`; `tests/attacks.rs` shows how.
pub fn start(name: &str, program: &Path, arguments: &[&str]) -> io::Result<Page> {
    start_inner(name, program, arguments, None)
}

fn start_inner(name: &str, program: &Path, arguments: &[&str], stdio: Option<[File; 3]>) -> io::Result<Page> {
    let mut command = command_line(program, arguments)?;
    let program_folder = program.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let program = wide(program.as_os_str())?;
    let folder = wide(program_folder.as_os_str())?;
    let environment = environment(|name| std::env::var_os(name))?;
    let container = Container::new(name)?;
    let job = closed_job()?;
    let capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.sid, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0 };
    let jobs = [job.as_raw_handle()];
    let mut attributes = Attributes::new(2 + u32::from(stdio.is_some()))?;
    let mut child_handles = [null_mut(); 3];
    if let Some(files) = &stdio {
        for (file, slot) in files.iter().zip(&mut child_handles) {
            *slot = file.as_raw_handle();
            // The pipe ends used by the browser were not made inheritable.
            // The explicit list excludes every other handle in the process.
            unsafe { check(SetHandleInformation(*slot, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT))?; }
        }
        unsafe { attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &child_handles)?; }
    }
    // SAFETY: both values have the type their attribute expects and outlive `attributes`' use.
    unsafe {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    }
    // SAFETY: every pointer refers to a live local; the strings end in NUL and `command` is
    // writable, as CreateProcessW requires. Only the explicit pipe list may be inherited.
    // On success the process and thread handles are new and owned here.
    unsafe {
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attributes.list();
        if stdio.is_some() {
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            [startup.StartupInfo.hStdInput, startup.StartupInfo.hStdOutput, startup.StartupInfo.hStdError] = child_handles;
        }
        let mut started: PROCESS_INFORMATION = zeroed();
        check(CreateProcessW(
            program.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            i32::from(stdio.is_some()),
            // No console: its helper process would count against the limit of one.
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT
                | if stdio.is_some() { CREATE_NO_WINDOW } else { DETACHED_PROCESS },
            environment.as_ptr().cast(),
            folder.as_ptr(),
            from_ref(&startup).cast(),
            &mut started,
        ))?;
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(Page { process: OwnedHandle::from_raw_handle(started.hProcess), pid: started.dwProcessId, job, _container: container })
    }
}

/// An isolated child with a private inherited control channel. The browser
/// connects both endpoints before launch; the child never receives an endpoint
/// name, chooses a PID, or opens the browser process.
/// This is a bounded laboratory transport, not yet the Servo IPC replacement.
pub struct ControlledPage {
    page: Page,
    input: ControlWriter,
    output: File,
    failed: bool,
    broker: Arc<Mutex<TransferBroker<OwnedHandle>>>,
    connection: ConnectionId,
}

const CONTROL_FRAME_MAX: usize = 64;

impl ControlledPage {
    pub fn start(
        name: &str,
        program: &Path,
        arguments: &[&str],
        broker: Arc<Mutex<TransferBroker<OwnedHandle>>>,
    ) -> io::Result<Self> {
        let (child_input, input) = ControlWriter::connected_pair()?;
        let (output, child_output) = private_pipe()?;
        // An untrusted page may flood stderr. Do not leave a finite,
        // undrained diagnostics pipe that can stall execution.
        let child_error = File::options().write(true).open("NUL")?;
        let page = start_inner(name, program, arguments, Some([child_input, child_output, child_error]))?;
        // Bind the connection to the process and its dedicated pipes on the
        // browser side; no connection identity can be selected by the page.
        let connection = broker.lock().map_err(|_| io::Error::other("broker lock poisoned"))?.connect()?;
        Ok(Self { page, input, output, failed: false, broker, connection })
    }

    /// Trusted callers offer only handles whose rights and purpose were checked
    /// by the browser; the page never supplies a local path or handle number.
    pub fn offer(&self, resource: OwnedHandle) -> io::Result<TransferToken> {
        self.broker.lock().map_err(|_| io::Error::other("broker lock poisoned"))?.issue(self.connection, resource)
    }

    /// Redeem for this exact page. The original process handle is retained
    /// from CreateProcessW; it is never reopened using an untrusted PID.
    /// Return the remote handle number, which is valid only in the child.
    pub fn redeem(&self, token: TransferToken) -> io::Result<Option<u64>> {
        let resource = self.broker.lock().map_err(|_| io::Error::other("broker lock poisoned"))?.redeem(self.connection, token);
        let Some(resource) = resource else { return Ok(None); };
        let mut remote = null_mut();
        // SAFETY: both process and resource handles are live and owned in the
        // browser, and the child cannot choose either. The resource has already
        // been authorized by the trusted caller. Do not close the remote value locally.
        unsafe {
            check(DuplicateHandle(
                GetCurrentProcess(), resource.as_raw_handle(),
                self.page.process.as_raw_handle(), &mut remote, 0, 0, DUPLICATE_SAME_ACCESS,
            ))?;
        }
        Ok(Some(remote as usize as u64))
    }

    /// Small, deadline-bound request; a partial write or timeout revokes the
    /// page before any next message can be sent on a desynchronized channel.
    pub fn write_control(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.write_control_timeout(bytes, Duration::from_secs(2))
    }

    pub fn write_control_timeout(&mut self, bytes: &[u8], timeout: Duration) -> io::Result<()> {
        check_frame(bytes.len())?;
        if self.failed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "control connection revoked"));
        }
        let result = self.input.write(bytes, timeout);
        if result.is_err() {
            self.revoke();
        }
        result
    }

    fn revoke(&mut self) {
        self.failed = true;
        self.broker.lock().unwrap_or_else(|poison| poison.into_inner()).disconnect(self.connection);
        // The job belongs only to the failed page; no unrelated processes.
        unsafe { TerminateJobObject(self.page.job.as_raw_handle(), 1); }
    }

    /// Read one fixed-size control message without letting an unresponsive page
    /// block the broker forever. Only the browser owns this reader.
    pub fn read_control(&mut self, bytes: &mut [u8], timeout: Duration) -> io::Result<()> {
        check_frame(bytes.len())?;
        if self.failed {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "control connection revoked"));
        }
        let started = Instant::now();
        let mut received = 0;
        while received < bytes.len() {
            if started.elapsed() >= timeout {
                if received != 0 { self.revoke(); }
                return Err(io::Error::new(io::ErrorKind::TimedOut, "control frame timed out"));
            }
            let mut available = 0u32;
            let status = unsafe { check(PeekNamedPipe(self.output.as_raw_handle(), null_mut(), 0, null_mut(), &mut available, null_mut())) };
            if let Err(error) = status {
                self.revoke();
                return Err(error);
            }
            if available == 0 {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let end = bytes.len().min(received + available as usize);
            let count = match self.output.read(&mut bytes[received..end]) {
                Ok(count) => count,
                Err(error) => {
                    self.revoke();
                    return Err(error);
                }
            };
            if count == 0 {
                self.revoke();
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "control pipe closed"));
            }
            received += count;
        }
        Ok(())
    }

    /// Diagnostic identifier from trusted process creation; never used to reopen or authorize.
    pub fn process_id(&self) -> u32 { self.page.pid }

    /// A restricted observer of the actual created process, not its authority.
    pub fn exit_observer(&self) -> io::Result<PageExitObserver> { self.page.exit_observer() }

    pub fn wait(&self, milliseconds: u32) -> io::Result<Option<u32>> {
        self.page.wait(milliseconds)
    }
}

impl Drop for ControlledPage {
    fn drop(&mut self) {
        // Recover a poisoned lock only to revoke all of this page's resources.
        let mut broker = self.broker.lock().unwrap_or_else(|poison| poison.into_inner());
        broker.disconnect(self.connection);
    }
}

fn check_frame(len: usize) -> io::Result<()> {
    if len == 0 || len > CONTROL_FRAME_MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid control frame size"));
    }
    Ok(())
}

fn private_pipe() -> io::Result<(File, File)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: pointers receive fresh handles. No SECURITY_ATTRIBUTES means
    // neither is inheritable until the specific child side is allowlisted.
    unsafe {
        check(CreatePipe(&mut read, &mut write, null(), 4096))?;
        Ok((File::from_raw_handle(read), File::from_raw_handle(write)))
    }
}

struct Container {
    name: Vec<u16>,
    sid: PSID,
}

impl Container {
    /// Windows only starts processes in containers registered for the user.
    fn new(name: &str) -> io::Result<Self> {
        let name = wide(OsStr::new(name))?;
        let mut sid = null_mut();
        // SAFETY: `name` ends in NUL; `sid` receives an allocation that `drop` frees.
        let result = unsafe { CreateAppContainerProfile(name.as_ptr(), name.as_ptr(), name.as_ptr(), null(), 0, &mut sid) };
        if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(Self { name, sid }) }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: created in `new`, released once.
        unsafe {
            FreeSid(self.sid);
            DeleteAppContainerProfile(self.name.as_ptr());
        }
    }
}

/// `NAME=value` entries in alphabetical order, each ending in NUL, with one more NUL at the end.
fn environment(read: impl Fn(&str) -> Option<OsString>) -> io::Result<Vec<u16>> {
    let mut block = Vec::new();
    for name in ENVIRONMENT {
        let value = read(name).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{name} is not set")))?;
        let mut entry = OsString::from(name);
        entry.push("=");
        entry.push(value);
        block.extend(wide(&entry)?);
    }
    block.push(0);
    Ok(block)
}

/// A job for one process, which cannot start others and ends when the job is dropped.
fn closed_job() -> io::Result<OwnedHandle> {
    // SAFETY: the structure matches the information class and its size is given.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        let size = size_of_val(&limits) as u32;
        check(SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, from_ref(&limits).cast(), size))?;
        Ok(job)
    }
}

/// Extra settings for CreateProcessW.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut bytes = 0;
        // SAFETY: the first call only reports the size; the second gets a buffer that large,
        // aligned for pointers.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
            let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            check(InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &mut bytes))?;
            Ok(Self(buffer))
        }
    }

    fn list(&mut self) -> *mut core::ffi::c_void {
        self.0.as_mut_ptr().cast()
    }

    /// # Safety
    /// `value` must have the type that `attribute` expects and outlive the use of this list.
    unsafe fn set<T>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        // SAFETY: the list is initialized; the caller vouches for `value`.
        check(unsafe {
            UpdateProcThreadAttribute(self.list(), 0, attribute as usize, from_ref(value).cast(), size_of::<T>(), null_mut(), null())
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialized in `new`, deleted once.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

fn check(succeeded: i32) -> io::Result<()> {
    if succeeded == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = text.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "NUL in a program argument"));
    }
    units.push(0);
    Ok(units)
}

/// Quotes everything. Refuses what would need escaping: quotes and a final backslash.
fn command_line(program: &Path, arguments: &[&str]) -> io::Result<Vec<u16>> {
    let mut line = OsString::new();
    for part in std::iter::once(program.as_os_str()).chain(arguments.iter().map(OsStr::new)) {
        let bytes = part.as_encoded_bytes();
        if bytes.contains(&b'"') || bytes.ends_with(b"\\") {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsupported character in a program argument"));
        }
        if !line.is_empty() {
            line.push(" ");
        }
        line.push("\"");
        line.push(part);
        line.push("\"");
    }
    wide(&line)
}

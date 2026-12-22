//! Starts a process that a web page may take over without gaining the user's powers.
//!
//! The process runs in an AppContainer with no capabilities, so Windows denies it the user's
//! files, the network and other processes, and in a job that forbids starting programs.
//! `tests/attacks.rs` proves each denial against a process started normally.
//! Not used by the browser yet: see docs/superpowers/specs/2026-12-22-windows-page-isolation-design.md.
#![cfg(windows)]

use std::ffi::OsStr;
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{from_ref, null, null_mut};

use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

/// A running page process. Dropping it ends the process.
pub struct Page {
    process: OwnedHandle,
    _job: OwnedHandle,
}

impl Page {
    /// `None` if the process is still running after `milliseconds`.
    pub fn wait(&self, milliseconds: u32) -> io::Result<Option<u32>> {
        let mut code = 0;
        // SAFETY: the handle is owned and open; `code` outlives the call.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), milliseconds) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            check(GetExitCodeProcess(self.process.as_raw_handle(), &mut code))?;
        }
        Ok(Some(code))
    }
}

/// `name` identifies the container. Processes with the same name can reach each other, so give
/// every page process its own unpredictable one. Nothing is registered in the system.
pub fn start(name: &str, program: &Path, arguments: &[&str]) -> io::Result<Page> {
    let mut command = command_line(program, arguments)?;
    let program = wide(program.as_os_str())?;
    let container = Container::new(name)?;
    let job = closed_job()?;
    let capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.0, Capabilities: null_mut(), CapabilityCount: 0, Reserved: 0 };
    let jobs = [job.as_raw_handle()];
    let mut attributes = Attributes::new(2)?;
    // SAFETY: both values have the type their attribute expects and outlive `attributes`' use.
    unsafe {
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    }
    // SAFETY: every pointer refers to a live local; the strings end in NUL and `command` is
    // writable, as CreateProcessW requires. No handle is inherited. On success the process and
    // thread handles are new and owned here.
    unsafe {
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attributes.list();
        let mut started: PROCESS_INFORMATION = zeroed();
        check(CreateProcessW(
            program.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            null(),
            from_ref(&startup).cast(),
            &mut started,
        ))?;
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(Page { process: OwnedHandle::from_raw_handle(started.hProcess), _job: job })
    }
}

struct Container(PSID);

impl Container {
    fn new(name: &str) -> io::Result<Self> {
        let name = wide(OsStr::new(name))?;
        let mut sid = null_mut();
        // SAFETY: `name` ends in NUL; `sid` receives an allocation that `drop` frees.
        let result = unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) };
        if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(Self(sid)) }
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: allocated by DeriveAppContainerSidFromAppContainerName, freed once.
        unsafe { FreeSid(self.0) };
    }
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
    let mut line = std::ffi::OsString::new();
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

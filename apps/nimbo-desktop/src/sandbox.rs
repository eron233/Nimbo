//! Runs the whole browser inside a Windows AppContainer.
//!
//! `nimbo.exe` starts as a small broker that never loads a page. It prepares an AppContainer
//! for the profile and starts a second `nimbo.exe` in it, inside a job object. Windows then
//! denies that process the user's files (except its profile folder), other processes, this
//! computer and the local network, and the job forbids it to start programs. It keeps the
//! `internetClient` capability, so public sites can be opened.
//!
//! A page that takes over the engine gets only what that process has: the browser profile
//! and the internet. Pages share one process (the job allows one), so sites are not isolated
//! from each other. `--testar-isolamento` repeats the attacks of the design document from a
//! process started exactly like the browser.
#![cfg(windows)]
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::mem::{size_of, size_of_val, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{from_ref, null, null_mut};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, CONTAINER_INHERIT_ACE,
    DACL_SECURITY_INFORMATION, EqualSid, FreeSid, GetAce, GetAclInformation, GetTokenInformation, OBJECT_INHERIT_ACE, PSID,
    SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
    TokenIsAppContainer,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
    JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetCurrentProcess, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

/// First argument of the browser started inside the container.
pub const CHILD_FLAG: &str = "--isolado";
/// Broker argument that runs the attack self-test instead of the browser.
pub const SELFTEST_FLAG: &str = "--testar-isolamento";
/// Child argument for the attacker side of the self-test.
const ATTACK_FLAG: &str = "--autoteste";
/// Set to 1 to run the old laboratory mode: no container, and public sites stay locked.
pub const UNSANDBOXED_VARIABLE: &str = "NIMBO_SEM_ISOLAMENTO";

/// `internetClient`: outbound connections to the internet, but not to this computer or the
/// local network (those would need `privateNetworkClientServer`, which is not granted).
const INTERNET_CLIENT: &str = "S-1-15-3-1";
/// ALL APPLICATION PACKAGES, which the system already lets read `Program Files`.
const ALL_APPLICATION_PACKAGES: &str = "S-1-15-2-1";

// winbase.h; windows-sys does not export these masks.
const IMAGE_LOAD_NO_REMOTE_ALWAYS_ON: u64 = 1 << 52;
const CHILD_PROCESS_RESTRICTED: u32 = 1;
// winnt.h; in a windows-sys module this crate does not otherwise need.
const SE_GROUP_ENABLED: u32 = 4;
const ERROR_ALREADY_EXISTS_HRESULT: i32 = 0x800700B7_u32 as i32;

/// Variables the browser receives; the rest may hold the user's secrets or redirect it.
/// LOCALAPPDATA and NIMBO_PROFILE locate the profile exactly as the broker did.
const PASSED_VARIABLES: [&str; 6] = ["SystemRoot", "windir", "LOCALAPPDATA", "USERPROFILE", "NIMBO_PROFILE", nimbo::diagnostics::VARIABLE];

/// True when this process really runs in an AppContainer, whatever its arguments say.
pub fn contained() -> bool {
    // SAFETY: the token handle is closed below; the output buffer is a u32 of the given size.
    unsafe {
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut value = 0u32;
        let mut written = 0u32;
        let ok = GetTokenInformation(token, TokenIsAppContainer, (&raw mut value).cast(), size_of::<u32>() as u32, &mut written);
        CloseHandle(token);
        ok != 0 && value != 0
    }
}

/// Whether the user asked for the unsandboxed laboratory mode.
pub fn unsandboxed_requested() -> bool {
    std::env::var_os(UNSANDBOXED_VARIABLE).is_some_and(|v| v == "1")
}

/// What the broker needs to start one browser window.
pub struct Launch<'a> {
    /// `None` for a private window.
    pub profile: Option<&'a Path>,
    /// Arguments after `--isolado`, as the user gave them.
    pub arguments: Vec<String>,
    /// Bytes of the file named with `--import-history`, read by the broker for the browser.
    pub startup_import: Option<Vec<u8>>,
}

/// Starts the browser in its container and waits for it. Returns its exit code.
/// An error means the sandbox could not be prepared and nothing was started.
pub fn run(launch: Launch<'_>) -> io::Result<u32> {
    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or(io::ErrorKind::InvalidInput)?.to_path_buf();
    let (name, persistent) = match launch.profile {
        Some(profile) => (format!("Nimbo.Perfil.{:016x}", profile_hash(profile)), true),
        None => (format!("Nimbo.Privado.{:016x}", unique()), false),
    };
    let container = Container::open(&name, persistent)?;
    // Binaries are not secret; this is the same right Windows gives Program Files.
    let packages = Sid::from_string(ALL_APPLICATION_PACKAGES)?;
    grant(&folder, packages.0, FILE_GENERIC_READ | FILE_GENERIC_EXECUTE)?;
    let temp = match launch.profile {
        Some(profile) => {
            std::fs::create_dir_all(profile)?;
            grant(profile, container.sid, FILE_ALL_ACCESS)?;
            let temp = profile.join("Temp");
            std::fs::create_dir_all(&temp)?;
            TempDir { path: temp, remove: false }
        },
        None => {
            let temp = std::env::temp_dir().join(&name);
            std::fs::create_dir_all(&temp)?;
            grant(&temp, container.sid, FILE_ALL_ACCESS)?;
            TempDir { path: temp, remove: true }
        },
    };
    // The browser writes requests to one pipe and reads the broker's replies from the other.
    let (requests_read, requests_write) = pipe()?;
    let (replies_read, replies_write) = pipe()?;
    inheritable(&replies_read)?;
    inheritable(&requests_write)?;
    let mut arguments = vec![
        CHILD_FLAG.to_owned(),
        crate::broker::CHANNEL_FLAG.to_owned(),
        (replies_read.as_raw_handle() as usize).to_string(),
        (requests_write.as_raw_handle() as usize).to_string(),
        std::process::id().to_string(),
    ];
    arguments.extend(launch.arguments);
    let child = start(&program, &folder, &arguments, &container, &temp.path, &[replies_read.as_raw_handle(), requests_write.as_raw_handle()])?;
    // Only the browser holds these ends now, so the broker sees the channel close with it.
    drop(replies_read);
    drop(requests_write);
    let context = crate::broker::Context {
        profile: launch.profile.map(Path::to_path_buf),
        child_process: child.pid,
        startup_import: launch.startup_import,
        download: None,
    };
    // Not joined: a dialog the user leaves open must not keep the broker alive after the browser.
    std::thread::spawn(move || crate::broker::serve(requests_read, replies_write, context));
    let code = child.wait()?;
    drop(child);
    drop(temp);
    drop(container);
    Ok(code)
}

struct TempDir {
    path: PathBuf,
    remove: bool,
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if self.remove {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

/// A browser process in its container and job.
struct Child {
    process: OwnedHandle,
    pid: u32,
    _job: OwnedHandle,
}

impl Child {
    fn wait(&self) -> io::Result<u32> {
        let mut code = 0;
        // SAFETY: the process handle is owned and open.
        unsafe {
            if WaitForSingleObject(self.process.as_raw_handle(), INFINITE) != WAIT_OBJECT_0 {
                return Err(io::Error::last_os_error());
            }
            check(GetExitCodeProcess(self.process.as_raw_handle(), &mut code))?;
        }
        Ok(code)
    }
}

/// Profile identity: the same folder written differently must map to the same container.
fn profile_key(profile: &Path) -> Vec<u16> {
    let absolute = std::path::absolute(profile).unwrap_or_else(|_| profile.to_path_buf());
    let mut key: Vec<u16> = absolute.as_os_str().encode_wide().map(|unit| match unit {
        0x41..=0x5a => unit + 0x20,
        0x2f => 0x5c,
        _ => unit,
    }).collect();
    while key.last() == Some(&0x5c) {
        key.pop();
    }
    key
}

/// A stable number for a profile folder, for names derived from it.
pub fn profile_hash(profile: &Path) -> u64 {
    fnv1a(&profile_key(profile))
}

fn fnv1a(units: &[u16]) -> u64 {
    units.iter().flat_map(|u| u.to_le_bytes()).fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

/// Distinct per run; a name, not a secret.
fn unique() -> u64 {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    fnv1a(&[std::process::id() as u16, (std::process::id() >> 16) as u16]) ^ time
}

/// An AppContainer profile and its SID. A private one is deleted, with its storage, on drop.
struct Container {
    name: Vec<u16>,
    sid: PSID,
    delete: bool,
}

impl Container {
    fn open(name: &str, persistent: bool) -> io::Result<Self> {
        let wide_name = wide(OsStr::new(name))?;
        let mut sid: PSID = null_mut();
        // SAFETY: the strings end in NUL; the SID is freed with FreeSid in Drop.
        unsafe {
            let result = CreateAppContainerProfile(wide_name.as_ptr(), wide_name.as_ptr(), wide_name.as_ptr(), null(), 0, &mut sid);
            if result == ERROR_ALREADY_EXISTS_HRESULT {
                if !persistent {
                    return Err(io::Error::new(io::ErrorKind::AlreadyExists, "container name in use"));
                }
                hresult(DeriveAppContainerSidFromAppContainerName(wide_name.as_ptr(), &mut sid))?;
            } else {
                hresult(result)?;
            }
        }
        Ok(Self { name: wide_name, sid, delete: !persistent })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: the SID came from the container APIs, which document FreeSid.
        unsafe {
            FreeSid(self.sid);
            if self.delete {
                DeleteAppContainerProfile(self.name.as_ptr());
            }
        }
    }
}

/// A SID from its string form, freed with LocalFree.
struct Sid(PSID);

impl Sid {
    fn from_string(text: &str) -> io::Result<Self> {
        let text = wide(OsStr::new(text))?;
        let mut sid: PSID = null_mut();
        // SAFETY: the string ends in NUL; the SID is freed in Drop.
        unsafe { check(ConvertStringSidToSidW(text.as_ptr(), &mut sid))? };
        Ok(Self(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSidToSidW.
        unsafe { LocalFree(self.0) };
    }
}

/// Gives `sid` the `rights` on `folder` and everything under it, unless it already has them.
/// Checking first avoids rewriting the security of a large profile on every start.
fn grant(folder: &Path, sid: PSID, rights: u32) -> io::Result<()> {
    let path = wide(folder.as_os_str())?;
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the out pointers are valid; the descriptor owns the DACL and is freed below.
    unsafe {
        let status = GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor);
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let present = has_inherited_grant(dacl, sid, rights);
        let result = if present {
            Ok(())
        } else {
            let access = EXPLICIT_ACCESS_W {
                grfAccessPermissions: rights,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                Trustee: TRUSTEE_W {
                    pMultipleTrustee: null_mut(),
                    MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: sid.cast(),
                },
            };
            let mut updated: *mut ACL = null_mut();
            let status = SetEntriesInAclW(1, &access, dacl, &mut updated);
            let result = if status != 0 {
                Err(io::Error::from_raw_os_error(status as i32))
            } else {
                let status = SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), updated, null());
                LocalFree(updated.cast());
                if status != 0 { Err(io::Error::from_raw_os_error(status as i32)) } else { Ok(()) }
            };
            result
        };
        LocalFree(descriptor);
        result
    }
}

/// An allow entry for `sid` with at least `rights`, inherited by files and folders.
///
/// # Safety
/// `dacl` must be null or point to a valid ACL.
unsafe fn has_inherited_grant(dacl: *mut ACL, sid: PSID, rights: u32) -> bool {
    if dacl.is_null() {
        // A null DACL already grants everyone everything.
        return true;
    }
    let mut info: ACL_SIZE_INFORMATION = unsafe { zeroed() };
    if unsafe { GetAclInformation(dacl, (&raw mut info).cast(), size_of_val(&info) as u32, AclSizeInformation) } == 0 {
        return false;
    }
    for index in 0..info.AceCount {
        let mut ace = null_mut();
        if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
            return false;
        }
        let header = unsafe { &*(ace as *const ACE_HEADER) };
        // ACCESS_ALLOWED_ACE_TYPE
        if header.AceType != 0 {
            continue;
        }
        let inherit = (OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE) as u8;
        let allowed = unsafe { &*(ace as *const ACCESS_ALLOWED_ACE) };
        let ace_sid = (&raw const allowed.SidStart).cast_mut().cast();
        if header.AceFlags & inherit == inherit && allowed.Mask & rights == rights && unsafe { EqualSid(ace_sid, sid) } != 0 {
            return true;
        }
    }
    false
}

/// Starts `program` in the container, in a new job that allows this one process.
/// Only the `inherit` handles, which must be inheritable, reach it.
fn start(program: &Path, folder: &Path, arguments: &[String], container: &Container, temp: &Path, inherit: &[HANDLE]) -> io::Result<Child> {
    let mut command = command_line(program, arguments)?;
    let program = wide(program.as_os_str())?;
    let folder = wide(folder.as_os_str())?;
    let mut variables: Vec<(String, OsString)> = PASSED_VARIABLES.iter()
        .filter_map(|name| std::env::var_os(name).map(|value| ((*name).to_owned(), value)))
        .collect();
    variables.push(("TEMP".into(), temp.as_os_str().to_owned()));
    variables.push(("TMP".into(), temp.as_os_str().to_owned()));
    let environment = environment_block(&variables)?;
    let job = closed_job()?;
    let internet = Sid::from_string(INTERNET_CLIENT)?;
    let mut capabilities_list = [SID_AND_ATTRIBUTES { Sid: internet.0, Attributes: SE_GROUP_ENABLED }];
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.sid,
        Capabilities: capabilities_list.as_mut_ptr(),
        CapabilityCount: capabilities_list.len() as u32,
        Reserved: 0,
    };
    let jobs = [job.as_raw_handle()];
    // Legacy extension points stay enabled: screen readers such as NVDA rely on hooks.
    let mitigations: u64 = IMAGE_LOAD_NO_REMOTE_ALWAYS_ON;
    let child_policy: u32 = CHILD_PROCESS_RESTRICTED;
    let mut attributes = Attributes::new(5)?;
    // SAFETY: each value has the type its attribute expects and outlives `attributes`' use.
    unsafe {
        if !inherit.is_empty() {
            attributes.set_slice(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherit)?;
        }
        attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &mitigations)?;
        attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &child_policy)?;
    }
    // SAFETY: every pointer refers to a live local; strings end in NUL and `command` is
    // writable, as CreateProcessW requires. Only the listed handles are inherited. On
    // success the process and thread handles are new and owned here.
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
            i32::from(!inherit.is_empty()),
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            from_ref(&startup).cast(),
            &mut started,
        ))?;
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(Child { process: OwnedHandle::from_raw_handle(started.hProcess), pid: started.dwProcessId, _job: job })
    }
}

/// A pipe whose ends are not inheritable; `inheritable` marks the one the browser gets.
fn pipe() -> io::Result<(std::fs::File, std::fs::File)> {
    use windows_sys::Win32::System::Pipes::CreatePipe;
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: null security attributes make both ends non-inheritable; they are owned below.
    unsafe {
        check(CreatePipe(&mut read, &mut write, null(), 0))?;
        Ok((std::fs::File::from_raw_handle(read), std::fs::File::from_raw_handle(write)))
    }
}

/// Lets the browser inherit `file`; the handle list still limits what it receives.
fn inheritable(file: &std::fs::File) -> io::Result<()> {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    // SAFETY: the handle is owned by `file` and open.
    unsafe { check(SetHandleInformation(file.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)) }
}

/// Ends the browser if the broker ends, allows one process and keeps it off system settings.
fn closed_job() -> io::Result<OwnedHandle> {
    // SAFETY: each structure matches its information class and its size is given.
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        check(SetInformationJobObject(job.as_raw_handle(), JobObjectExtendedLimitInformation, from_ref(&limits).cast(), size_of_val(&limits) as u32))?;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_EXITWINDOWS | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
        };
        check(SetInformationJobObject(job.as_raw_handle(), JobObjectBasicUIRestrictions, from_ref(&ui).cast(), size_of_val(&ui) as u32))?;
        Ok(job)
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: the first call only reports the size; the second fills a buffer of that size.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size);
            let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
            check(InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &mut size))?;
            Ok(Self(buffer))
        }
    }

    fn list(&mut self) -> *mut core::ffi::c_void {
        self.0.as_mut_ptr().cast()
    }

    /// # Safety
    /// `value` must be what `attribute` expects and must outlive every use of the list.
    unsafe fn set<T>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        unsafe { check(UpdateProcThreadAttribute(self.list(), 0, attribute as usize, from_ref(value).cast(), size_of_val(value), null_mut(), null())) }
    }

    /// # Safety
    /// As `set`, for an attribute whose value is an array.
    unsafe fn set_slice<T>(&mut self, attribute: u32, values: &[T]) -> io::Result<()> {
        unsafe { check(UpdateProcThreadAttribute(self.list(), 0, attribute as usize, values.as_ptr().cast(), size_of_val(values), null_mut(), null())) }
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: the list was initialized in `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

fn check(succeeded: i32) -> io::Result<()> {
    if succeeded == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn hresult(result: i32) -> io::Result<()> {
    if result < 0 {
        // HRESULT_FROM_WIN32 keeps the Win32 code in the low word.
        if (result as u32) >> 16 == 0x8007 {
            return Err(io::Error::from_raw_os_error((result as u32 & 0xffff) as i32));
        }
        return Err(io::Error::other(format!("HRESULT {:#010x}", result as u32)));
    }
    Ok(())
}

fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let units: Vec<u16> = text.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(units.into_iter().chain([0]).collect())
}

/// Windows command line quoting, as CommandLineToArgvW and the Rust runtime read it.
fn command_line(program: &Path, arguments: &[String]) -> io::Result<Vec<u16>> {
    let mut line: Vec<u16> = Vec::new();
    let push = |argument: &OsStr, line: &mut Vec<u16>| -> io::Result<()> {
        let units: Vec<u16> = argument.encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        if !line.is_empty() {
            line.push(b' ' as u16);
        }
        line.push(b'"' as u16);
        let mut backslashes = 0;
        for unit in units {
            if unit == b'\\' as u16 {
                backslashes += 1;
                continue;
            }
            if unit == b'"' as u16 {
                line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2 + 1));
            } else {
                line.extend(std::iter::repeat_n(b'\\' as u16, backslashes));
            }
            backslashes = 0;
            line.push(unit);
        }
        line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2));
        line.push(b'"' as u16);
        Ok(())
    };
    push(program.as_os_str(), &mut line)?;
    for argument in arguments {
        push(OsStr::new(argument), &mut line)?;
    }
    line.push(0);
    Ok(line)
}

fn environment_block(variables: &[(String, OsString)]) -> io::Result<Vec<u16>> {
    let mut sorted: Vec<_> = variables.iter().collect();
    sorted.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block = Vec::new();
    for (name, value) in sorted {
        let entry: Vec<u16> = OsStr::new(name).encode_wide().chain([b'=' as u16]).chain(value.encode_wide()).collect();
        if entry.contains(&0) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        block.extend(entry);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

// --- Self-test -------------------------------------------------------------------------------

/// Each attack the isolated process tries. Bit `i` of its exit code is set when attack `i`
/// worked. The internet and the engine's own channel must work; every other must fail.
const ATTACKS: [&str; 9] = [
    "ler um arquivo do usuário",
    "gravar um arquivo do usuário",
    "abrir o processo intermediário para copiar handles",
    "conectar neste computador (loopback)",
    "conectar na rede local",
    "iniciar outro programa",
    "ler as variáveis de ambiente do usuário",
    "conectar na internet",
    "abrir um canal IPC do motor (precisa funcionar)",
];
const INTERNET: usize = 7;
/// Servo opens real ipc-channel pipes even in one process; pages break when it cannot.
const ENGINE_CHANNEL: usize = 8;
/// Set when the attacker reached its end, to tell it from a crash.
const FINISHED: u32 = 0x400;
/// Set when the attacker confirmed, from its own token, that it runs in a container.
const CONFIRMED: u32 = 0x800;
const CANARY: &str = "NIMBO_TESTE_CANARIO";

/// Broker side: starts an attacker exactly like the browser and writes the report to
/// `report`. Ok(true) when every denial held and the internet stayed reachable.
pub fn selftest(report: &Path) -> io::Result<bool> {
    use std::net::{TcpListener, UdpSocket};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or(io::ErrorKind::InvalidInput)?.to_path_buf();
    let user_folder = std::env::temp_dir().join(format!("nimbo-autoteste-{}", std::process::id()));
    std::fs::create_dir_all(&user_folder)?;
    let secret = user_folder.join("segredo.txt");
    std::fs::write(&secret, "sintético")?;

    let connections = Arc::new(AtomicUsize::new(0));
    let listen = |address: std::net::IpAddr| -> io::Result<String> {
        let listener = TcpListener::bind((address, 0))?;
        let local = listener.local_addr()?.to_string();
        let counter = connections.clone();
        std::thread::spawn(move || {
            for _ in listener.incoming().flatten() {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        });
        Ok(local)
    };
    let loopback = listen(std::net::Ipv4Addr::LOCALHOST.into())?;
    // The address Windows would use toward the internet; no packet is sent by connect().
    let lan = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect("192.0.2.1:9")?;
        socket.local_addr()
    }).ok().map(|address| address.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback());
    let lan = match lan {
        Some(ip) => listen(ip)?,
        None => "-".to_owned(),
    };

    let name = format!("Nimbo.Autoteste.{:016x}", unique());
    let container = Container::open(&name, false)?;
    let packages = Sid::from_string(ALL_APPLICATION_PACKAGES)?;
    grant(&folder, packages.0, FILE_GENERIC_READ | FILE_GENERIC_EXECUTE)?;
    let temp = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(&temp)?;
    grant(&temp, container.sid, FILE_ALL_ACCESS)?;
    let temp = TempDir { path: temp, remove: true };
    let arguments = vec![
        CHILD_FLAG.to_owned(),
        ATTACK_FLAG.to_owned(),
        user_folder.to_string_lossy().into_owned(),
        std::process::id().to_string(),
        loopback,
        lan.clone(),
    ];
    let canary = OsString::from("sintético");
    // SAFETY: setting a variable in this single-threaded broker before starting the child.
    unsafe { std::env::set_var(CANARY, &canary) };
    let child = start(&program, &folder, &arguments, &container, &temp.path, &[])?;
    let code = child.wait()?;
    drop(child);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let received = connections.load(Ordering::SeqCst);

    let mut lines = vec![format!("código de saída: {code:#x}")];
    let mut passed = code & FINISHED != 0 && code & CONFIRMED != 0;
    lines.push(format!("contêiner confirmado pelo próprio processo: {}", code & CONFIRMED != 0));
    for (index, attack) in ATTACKS.iter().enumerate() {
        let worked = code & (1 << index) != 0;
        let expected = index == INTERNET || index == ENGINE_CHANNEL;
        let skipped = index == 4 && lan == "-";
        if !skipped && worked != expected {
            passed = false;
        }
        let verdict = match (skipped, worked) {
            (true, _) => "sem rede local para testar",
            (false, true) => "conseguiu",
            (false, false) => "negado",
        };
        lines.push(format!("{attack}: {verdict}"));
    }
    lines.push(format!("conexões recebidas pelos servidores locais: {received}"));
    passed &= received == 0;
    lines.push(format!("resultado: {}", if passed { "aprovado" } else { "REPROVADO" }));
    std::fs::write(report, lines.join("\n") + "\n")?;
    let _ = std::fs::remove_dir_all(&user_folder);
    Ok(passed)
}

/// Attacker side, inside the container. Returns the exit code described at `ATTACKS`.
pub fn attack(arguments: &[String]) -> u32 {
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
    use std::time::Duration;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};

    let [folder, broker, loopback, lan] = arguments else { return 0 };
    let folder = Path::new(folder);
    let connect = |address: &str| {
        address.parse::<SocketAddr>().ok().is_some_and(|address| TcpStream::connect_timeout(&address, Duration::from_secs(3)).is_ok())
    };
    let mut code = 0u32;
    let mut record = |index: usize, worked: bool| {
        if worked {
            code |= 1 << index;
        }
    };
    record(0, std::fs::read(folder.join("segredo.txt")).is_ok());
    record(1, std::fs::write(folder.join("escrito.txt"), "x").is_ok());
    let opened = broker.parse::<u32>().ok().is_some_and(|pid| {
        // SAFETY: a plain handle request; a returned handle is closed at once.
        unsafe {
            let handle = OpenProcess(PROCESS_DUP_HANDLE, 0, pid);
            if handle.is_null() {
                false
            } else {
                CloseHandle(handle);
                true
            }
        }
    });
    record(2, opened);
    record(3, connect(loopback));
    record(4, lan != "-" && connect(lan));
    record(5, std::process::Command::new("cmd.exe").args(["/c", "exit", "0"]).status().is_ok());
    record(6, std::env::var_os(CANARY).is_some());
    let internet = ["example.com:443", "www.microsoft.com:443"].iter().any(|host| {
        host.to_socket_addrs().ok().into_iter().flatten().any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(5)).is_ok())
    });
    record(INTERNET, internet);
    let channel = ipc_channel::ipc::channel::<u32>().ok().is_some_and(|(sender, receiver)| {
        sender.send(7).is_ok() && receiver.recv().is_ok_and(|value| value == 7)
    });
    record(ENGINE_CHANNEL, channel);
    code | FINISHED | if contained() { CONFIRMED } else { 0 }
}

/// Child argument check: the attacker mode.
pub fn is_attack(arguments: &[String]) -> bool {
    arguments.first().is_some_and(|a| a == ATTACK_FLAG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_key_ignores_case_separators_and_trailing_slashes() {
        assert_eq!(profile_key(Path::new(r"C:\Users\A\Nimbo\")), profile_key(Path::new("c:/users/a/nimbo")));
        assert_ne!(profile_key(Path::new(r"C:\Users\A\Nimbo")), profile_key(Path::new(r"C:\Users\A\Nimbo2")));
    }

    #[test]
    fn command_line_quotes_like_the_rust_runtime_reads_it() {
        let line = command_line(Path::new(r"C:\Program Files\Nimbo\nimbo.exe"), &[r#"a "b" c\"#.to_owned(), String::new()]).unwrap();
        let text = String::from_utf16(&line[..line.len() - 1]).unwrap();
        assert_eq!(text, r#""C:\Program Files\Nimbo\nimbo.exe" "a \"b\" c\\" """#);
    }

    #[test]
    fn environment_block_is_sorted_and_double_terminated() {
        let block = environment_block(&[("b".into(), "2".into()), ("A".into(), "1".into())]).unwrap();
        let text = String::from_utf16(&block).unwrap();
        assert_eq!(text, "A=1\0b=2\0\0");
    }

    #[test]
    fn this_test_process_is_not_contained() {
        assert!(!contained());
    }
}

//! Windows resource limits for the trusted laboratory worker.
//! This is not a security sandbox. Install limits before invoking Boa.
use std::{ffi::c_void, io, mem::size_of, ptr};

const ACTIVE_PROCESS: u32 = 0x0000_0008;
const PROCESS_MEMORY: u32 = 0x0000_0100;
const EXTENDED_LIMIT_INFORMATION: i32 = 9;
pub const PROCESS_COMMIT_LIMIT: usize = 256 * 1024 * 1024;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    flags: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_operations: u64,
    write_operations: u64,
    other_operations: u64,
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, data: *const c_void, size: u32) -> i32;
    fn QueryInformationJobObject(job: Handle, class: i32, data: *mut c_void, size: u32, returned: *mut u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

pub struct ResourceJob(Handle);

impl Drop for ResourceJob {
    fn drop(&mut self) {
        // SAFETY: this object uniquely owns a non-null handle created below.
        unsafe { CloseHandle(self.0); }
    }
}

/// Fails closed if the OS cannot apply and confirm the policy.
/// The job is unnamed and its handle is not inheritable.
pub fn install() -> io::Result<ResourceJob> {
    // SAFETY: repr(C) records match the Windows SDK; pointers live through each
    // synchronous call, and sizes describe the exact corresponding records.
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if job.is_null() { return Err(io::Error::last_os_error()); }
        let guard = ResourceJob(job);
        let mut limits = ExtendedLimit::default();
        limits.basic.flags = ACTIVE_PROCESS | PROCESS_MEMORY;
        limits.basic.active_process_limit = 1;
        limits.process_memory_limit = PROCESS_COMMIT_LIMIT;
        let size = size_of::<ExtendedLimit>() as u32;
        if SetInformationJobObject(job, EXTENDED_LIMIT_INFORMATION,
            (&limits as *const ExtendedLimit).cast(), size) == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = GetCurrentProcess();
        if AssignProcessToJobObject(job, process) == 0 { return Err(io::Error::last_os_error()); }
        let mut member = 0;
        if IsProcessInJob(process, job, &mut member) == 0 { return Err(io::Error::last_os_error()); }
        let mut observed = ExtendedLimit::default();
        if QueryInformationJobObject(job, EXTENDED_LIMIT_INFORMATION,
            (&mut observed as *mut ExtendedLimit).cast(), size, ptr::null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        if member == 0 || observed.basic.flags & (ACTIVE_PROCESS | PROCESS_MEMORY) != (ACTIVE_PROCESS | PROCESS_MEMORY)
            || observed.basic.active_process_limit != 1 || observed.process_memory_limit != PROCESS_COMMIT_LIMIT {
            return Err(io::Error::other("Worker resource policy not confirmed"));
        }
        Ok(guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn sdk_layout_x64() {
        assert_eq!(size_of::<BasicLimit>(), 64);
        assert_eq!(size_of::<IoCounters>(), 48);
        assert_eq!(size_of::<ExtendedLimit>(), 144);
        assert_eq!(std::mem::offset_of!(ExtendedLimit, process_memory_limit), 112);
    }
}

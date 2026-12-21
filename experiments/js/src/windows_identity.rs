//! Positive Windows token attestation for the trusted worker fixture.
use std::{ffi::c_void, mem::{size_of, size_of_val}, ptr};
type Handle = *mut c_void;
const TOKEN_QUERY:u32 = 8;
const TOKEN_IS_APP_CONTAINER:i32 = 29;
const TOKEN_CAPABILITIES:i32 = 30;
const TOKEN_APP_CONTAINER_SID:i32 = 31;
#[link(name="advapi32")]
unsafe extern "system" {
    fn EqualSid(a:*const c_void,b:*const c_void)->i32;
    fn ConvertStringSidToSidW(text:*const u16,sid:*mut *mut c_void)->i32;
    fn OpenProcessToken(process:Handle,access:u32,token:*mut Handle)->i32;
    fn GetTokenInformation(token:Handle,class:i32,info:*mut c_void,len:u32,returned:*mut u32)->i32;
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess()->Handle;
    fn CloseHandle(handle:Handle)->i32;
    fn LocalFree(memory:Handle)->Handle;
}
struct Token(Handle);
impl Drop for Token {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}
struct LocalSid(Handle);
impl Drop for LocalSid {
    fn drop(&mut self) { unsafe { LocalFree(self.0); } }
}
pub fn require_capability_free_appcontainer(expected_sid: &str) -> Result<(), ()> {
    if expected_sid.is_empty() || expected_sid.len() > 184 ||
        !expected_sid.bytes().all(|c| c == b'S' || c == b'-' || c.is_ascii_digit()) { return Err(()); }
    let encoded: Vec<u16> = expected_sid.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut sid=ptr::null_mut();
        if ConvertStringSidToSidW(encoded.as_ptr(),&mut sid)==0 || sid.is_null() { return Err(()); }
        let expected=LocalSid(sid);
        let mut handle=ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&mut handle)==0 || handle.is_null() { return Err(()); }
        let token=Token(handle);
        let mut value=0u32;
        let mut written=0u32;
        if GetTokenInformation(token.0,TOKEN_IS_APP_CONTAINER,(&mut value as *mut u32).cast(),4,&mut written)==0
            || written!=4 || value!=1 { return Err(()); }
        // TOKEN_GROUPS begins with a DWORD count. Allocate aligned space for the fixed,
        // zero-entry header only: an unexpectedly longer result is denied, not retried.
        let mut header=[0usize; 2];
        let size=size_of::<[usize; 2]>() as u32;
        written=0;
        if GetTokenInformation(token.0,TOKEN_CAPABILITIES,header.as_mut_ptr().cast(),size,&mut written)==0
            || written<4 || written>size || (header[0] as u32)!=0 { return Err(()); }
        // TOKEN_APPCONTAINER_INFORMATION starts with a SID pointer.
        // Reserve aligned space for that pointer and SECURITY_MAX_SID_SIZE (68).
        let mut identity=[0usize; 1+68usize.div_ceil(size_of::<usize>())];
        let size=size_of_val(&identity) as u32;
        written=0;
        if GetTokenInformation(token.0,TOKEN_APP_CONTAINER_SID,identity.as_mut_ptr().cast(),size,&mut written)==0 ||
            written<(size_of::<usize>() as u32) || written>size || identity[0]==0 ||
            EqualSid(identity[0] as *const c_void,expected.0)==0 { return Err(()); }
        Ok(())
    }
}

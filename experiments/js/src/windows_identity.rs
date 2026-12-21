//! Positive Windows token attestation for the trusted worker fixture.
use std::{ffi::c_void, mem::size_of, ptr};
type Handle = *mut c_void;
const TOKEN_QUERY:u32 = 8;
const TOKEN_IS_APP_CONTAINER:i32 = 29;
const TOKEN_CAPABILITIES:i32 = 30;
#[link(name="advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process:Handle,access:u32,token:*mut Handle)->i32;
    fn GetTokenInformation(token:Handle,class:i32,info:*mut c_void,len:u32,returned:*mut u32)->i32;
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess()->Handle;
    fn CloseHandle(handle:Handle)->i32;
}
struct Token(Handle);
impl Drop for Token {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}
pub fn require_capability_free_appcontainer() -> Result<(), ()> {
    unsafe {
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
        Ok(())
    }
}

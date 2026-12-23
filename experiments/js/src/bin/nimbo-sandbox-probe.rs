//! AppContainer capability-free launch proof, Windows only. No web content.
#![deny(unsafe_code)]
#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use nimbo_core::raster::{Surface, Viewport, LAB_PIXEL_FRAME_SIZE, LAB_VIEWPORT_FRAME_MAX_SIZE};
    use std::{ffi::{c_void, OsStr, OsString}, fs, io, mem::size_of, net::{TcpListener,TcpStream,SocketAddr}, os::windows::ffi::OsStrExt, path::{Path,PathBuf}, process::Command, ptr, time::{Duration,SystemTime,UNIX_EPOCH}};
    use std::{io::{Read, Write}, os::windows::io::AsRawHandle};
    use std::{os::windows::io::FromRawHandle, thread, time::Instant};
    type Handle = *mut c_void;
    const HANDLE_LIST: usize = 0x0002_0002;
    const MITIGATION_POLICY: usize = 0x0002_0007;
    const WIN32K_DISABLE_ALWAYS_ON: u64 = 1 << 28;
    const SECURITY_CAPABILITIES: usize = 0x0002_0009;
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const TOKEN_QUERY: u32 = 8;
    const TOKEN_IS_APP_CONTAINER: i32 = 29;

    #[repr(C)]
    struct Startup {
        cb:u32, reserved:*mut u16, desktop:*mut u16, title:*mut u16,
        x:u32,y:u32,x_size:u32,y_size:u32,x_count:u32,y_count:u32,
        fill:u32, flags:u32, show:u16, reserved_size:u16, reserved2:*mut u8,
        stdin:Handle,stdout:Handle,stderr:Handle,
    }
    #[repr(C)]
    struct StartupEx { startup:Startup, attributes:*mut c_void }
    #[repr(C)]
    struct ProcessInfo { process:Handle, thread:Handle, pid:u32, tid:u32 }
    #[repr(C)]
    struct Capabilities { sid:*mut c_void, capabilities:*mut c_void, count:u32, reserved:u32 }

    #[repr(C)]
    struct SidAttributes { sid: *mut c_void, attributes: u32 }

    #[link(name="userenv")]
    unsafe extern "system" {
        fn CreateAppContainerProfile(name:*const u16, display:*const u16, description:*const u16, capabilities:*const c_void, count:u32, sid:*mut *mut c_void)->i32;
        fn DeleteAppContainerProfile(name:*const u16)->i32;
    }
    #[link(name="advapi32")]
    unsafe extern "system" {
        fn EqualSid(first:*const c_void,second:*const c_void)->i32;
        fn FreeSid(sid:*mut c_void)->*mut c_void;
        fn ConvertSidToStringSidW(sid:*const c_void,text:*mut *mut u16)->i32;
        fn OpenProcessToken(process:Handle,access:u32,token:*mut Handle)->i32;
        fn GetTokenInformation(token:Handle,class:i32,info:*mut c_void,len:u32,returned:*mut u32)->i32;
    }
    #[link(name="kernel32")]
    unsafe extern "system" {
        fn GetProcessHeap()->Handle;
        fn HeapFree(heap:Handle,flags:u32,memory:*mut c_void)->i32;
        fn LocalFree(p:*mut c_void)->*mut c_void;
        fn LoadLibraryExW(name:*const u16, file:Handle, flags:u32)->Handle;
        fn GetProcAddress(module:Handle, name:*const u8)->*mut c_void;
        fn FreeLibrary(module:Handle)->i32;
        fn CloseHandle(h:Handle)->i32;
        fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
        fn GetCurrentProcess()->Handle;
        fn InitializeProcThreadAttributeList(list:*mut c_void,count:u32,flags:u32,size:*mut usize)->i32;
        fn UpdateProcThreadAttribute(list:*mut c_void,flags:u32,attribute:usize,value:*mut c_void,size:usize,previous:*mut c_void,returned:*mut usize)->i32;
        fn DeleteProcThreadAttributeList(list:*mut c_void);
        fn CreateProcessW(app:*const u16,command:*mut u16,pa:*const c_void,ta:*const c_void,inherit:i32,flags:u32,env:*const c_void,cwd:*const u16,startup:*const Startup,info:*mut ProcessInfo)->i32;
        fn WaitForSingleObject(handle:Handle,ms:u32)->u32;
        fn TerminateProcess(handle:Handle,code:u32)->i32;
        fn GetExitCodeProcess(handle:Handle,code:*mut u32)->i32;
        fn CreatePipe(read: *mut Handle, write: *mut Handle, attrs: *const c_void, size: u32) -> i32;
        fn PeekNamedPipe(pipe: Handle, buffer: *mut c_void, size: u32, read: *mut u32, available: *mut u32, remaining: *mut u32) -> i32;
    }

    fn wide(s:impl AsRef<OsStr>)->Vec<u16> { s.as_ref().encode_wide().chain(Some(0)).collect() }
    fn fail(label:&str)->String { format!("{label}: {}",io::Error::last_os_error()) }
    struct OwnedHandle(Handle);
    impl Drop for OwnedHandle { fn drop(&mut self){ unsafe { CloseHandle(self.0); } } }

    struct Profile { name:Vec<u16>, sid:*mut c_void }
    impl Profile {
        fn new(name:&str)->Result<Self,String> {
            let name=wide(name);
            let mut sid=ptr::null_mut();
            let hr=unsafe { CreateAppContainerProfile(name.as_ptr(),name.as_ptr(),name.as_ptr(),ptr::null(),0,&mut sid) };
            if hr<0 || sid.is_null(){ return Err(format!("CreateAppContainerProfile: {hr:#x}")); }
            Ok(Self{name,sid})
        }
        fn sid_string(&self)->Result<String,String> {
            let mut text=ptr::null_mut();
            if unsafe { ConvertSidToStringSidW(self.sid,&mut text) }==0 {return Err(fail("ConvertSidToStringSidW"));}
            let result=unsafe {
                let mut len=0;
                while *text.add(len)!=0 {len+=1;}
                let s=String::from_utf16_lossy(std::slice::from_raw_parts(text,len));
                LocalFree(text.cast()); s
            };
            Ok(result)
        }
    }
    impl Drop for Profile { fn drop(&mut self){ unsafe { FreeSid(self.sid); DeleteAppContainerProfile(self.name.as_ptr()); } } }

    struct Scratch(PathBuf);
    impl Drop for Scratch { fn drop(&mut self){ let _=fs::remove_dir_all(&self.0); } }

    struct Attributes { storage:Vec<usize> }
    impl Attributes {
        fn new(count: u32)->Result<Self,String> {
            let mut size=0;
            unsafe { InitializeProcThreadAttributeList(ptr::null_mut(),count,0,&mut size); }
            if size==0 || size>65536 { return Err(fail("Attribute list size")); }
            let mut storage=vec![0usize;size.div_ceil(size_of::<usize>())];
            if unsafe { InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(),count,0,&mut size) }==0 {return Err(fail("InitializeProcThreadAttributeList"));}
            Ok(Self{storage})
        }
        fn ptr(&mut self)->*mut c_void { self.storage.as_mut_ptr().cast() }
    }
    impl Drop for Attributes { fn drop(&mut self){ unsafe { DeleteProcThreadAttributeList(self.ptr()); } } }

    fn is_appcontainer()->Result<bool,String> {
        let mut token=ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(),TOKEN_QUERY,&mut token) }==0 {return Err(fail("OpenProcessToken"));}
        let token=OwnedHandle(token);
        let mut value=0u32;
        let mut returned=0;
        if unsafe { GetTokenInformation(token.0,TOKEN_IS_APP_CONTAINER,(&mut value as *mut u32).cast(),4,&mut returned) }==0 {
            return Err(fail("GetTokenInformation"));
        }
        Ok(value!=0 && returned==4)
    }

    // Explicit, sorted UTF-16 entries and a double NUL terminator.
    // Never enumerate or forward arbitrary environment variables.
    fn environment_block(mut lookup:impl FnMut(&str)->Option<OsString>)->Result<Vec<u16>,String> {
        let mut block=Vec::new();
        for key in ["LOCALAPPDATA","SystemDrive","SystemRoot","USERPROFILE"] {
            let value=lookup(key).ok_or_else(||format!("Required environment key missing: {key}"))?;
            if value.is_empty() || value.encode_wide().any(|c|c==0) {
                return Err(format!("Invalid environment key: {key}"));
            }
            let mut entry=OsString::from(key);
            entry.push("=");entry.push(value);
            block.extend(wide(entry));
        }
        block.push(0);
        Ok(block)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn environment_is_sorted_terminated_and_allowlisted() {
            let mut requested=Vec::new();
            let block=environment_block(|key|{requested.push(key.to_owned());Some(OsString::from("synthetic"))}).unwrap();
            assert_eq!(requested,["LOCALAPPDATA","SystemDrive","SystemRoot","USERPROFILE"]);
            assert_eq!(&block[block.len()-2..],&[0,0]);
            let decoded=String::from_utf16(&block).unwrap();
            assert_eq!(decoded,"LOCALAPPDATA=synthetic\0SystemDrive=synthetic\0SystemRoot=synthetic\0USERPROFILE=synthetic\0\0");
        }
        #[test]
        fn network_outcomes_distinguish_denial_from_timeout_and_success() {
            assert_eq!(network_result(Ok(())),15);
            assert_eq!(network_result::<()>(Err(io::Error::from_raw_os_error(10013))),0);
            assert_eq!(network_result::<()>(Err(io::Error::from_raw_os_error(10060))),16);
            assert_eq!(network_result::<()>(Err(io::Error::from_raw_os_error(10061))),17);
            assert_eq!(network_result::<()>(Err(io::Error::other("unexpected"))),18);
        }

        #[test]
        fn missing_and_empty_required_keys_fail_closed() {
            assert!(environment_block(|key|if key=="LOCALAPPDATA"{None}else{Some("synthetic".into())}).is_err());
            assert!(environment_block(|_|Some(OsString::new())).is_err());
        }
    }

    fn launch(profile:&Profile, exe:&Path, private:&Path, address:SocketAddr, cwd:&Path)->Result<(u32,u32),String> {
        let mut cmd=OsString::from("\""); cmd.push(exe); cmd.push("\" --child \""); cmd.push(private); cmd.push("\" "); cmd.push(address.to_string());
        launch_command(profile,exe,cmd,cwd,false)
    }

    fn launch_command(profile:&Profile, exe:&Path, cmd:OsString, cwd:&Path, win32k_lockdown: bool)->Result<(u32,u32),String> {
        let (process, pid) = start_command(profile, exe, cmd, cwd, None, win32k_lockdown)?;
        let wait = unsafe { WaitForSingleObject(process.0, 10000) };
        if wait != 0 {
            stop_process(&process);
            return Err(format!("AppContainer child wait: {wait:#x}"));
        }
        Ok((exit_code(&process)?, pid))
    }

    fn exit_code(process: &OwnedHandle) -> Result<u32, String> {
        let mut code = 0;
        if unsafe { GetExitCodeProcess(process.0, &mut code) } == 0 {
            return Err(fail("GetExitCodeProcess"));
        }
        Ok(code)
    }

    fn stop_process(process: &OwnedHandle) {
        unsafe {
            TerminateProcess(process.0, 1);
            WaitForSingleObject(process.0, 5000);
        }
    }

    fn start_command(profile:&Profile, exe:&Path, cmd:OsString, cwd:&Path, stdio: Option<[fs::File; 3]>, win32k_lockdown: bool)->Result<(OwnedHandle,u32),String> {
        let mut mitigation = WIN32K_DISABLE_ALWAYS_ON;
        let mut attrs=Attributes::new(1 + u32::from(stdio.is_some()) + u32::from(win32k_lockdown))?;
        let mut caps=Capabilities{sid:profile.sid,capabilities:ptr::null_mut(),count:0,reserved:0};
        if unsafe { UpdateProcThreadAttribute(attrs.ptr(),0,SECURITY_CAPABILITIES,(&mut caps as *mut Capabilities).cast(),size_of::<Capabilities>(),ptr::null_mut(),ptr::null_mut()) }==0 {
            return Err(fail("UpdateProcThreadAttribute"));
        }
        if win32k_lockdown && unsafe {
            UpdateProcThreadAttribute(attrs.ptr(), 0, MITIGATION_POLICY,
                (&mut mitigation as *mut u64).cast(), size_of::<u64>(), ptr::null_mut(), ptr::null_mut())
        } == 0 {
            return Err(fail("Set renderer Win32k lockdown"));
        }
        let mut startup:StartupEx=unsafe{std::mem::zeroed()};
        startup.startup.cb=size_of::<StartupEx>() as u32;
        let mut handles = [ptr::null_mut(); 3];
        if let Some(files) = stdio.as_ref() {
            for (file, slot) in files.iter().zip(&mut handles) {
                *slot = file.as_raw_handle();
                // Only these newly opened, direction-specific handles are inheritable.
                if unsafe { SetHandleInformation(*slot, 1, 1) } == 0 {
                    return Err(fail("Mark fixture handle inheritable"));
                }
            }
            if unsafe {
                UpdateProcThreadAttribute(attrs.ptr(), 0, HANDLE_LIST, handles.as_mut_ptr().cast(),
                    size_of::<[Handle; 3]>(), ptr::null_mut(), ptr::null_mut())
            } == 0 {
                return Err(fail("Set fixture handle allowlist"));
            }
            startup.startup.flags = 0x100; // STARTF_USESTDHANDLES
            [startup.startup.stdin, startup.startup.stdout, startup.startup.stderr] = handles;
        }
        startup.attributes=attrs.ptr();
        let mut info:ProcessInfo=unsafe{std::mem::zeroed()};
        let app=wide(exe);
        let cwd=wide(cwd);
        let mut cmd=wide(cmd);
        // Minimal allowlisted environment, not the inherited environment.
        // Windows needs profile location to resolve AppContainer storage.
        let env=environment_block(|key| std::env::var_os(key))?;
        let ok=unsafe { CreateProcessW(app.as_ptr(),cmd.as_mut_ptr(),ptr::null(),ptr::null(),i32::from(stdio.is_some()),
            EXTENDED_STARTUPINFO_PRESENT|CREATE_UNICODE_ENVIRONMENT|CREATE_NO_WINDOW,
            env.as_ptr().cast(),cwd.as_ptr(),&startup.startup,&mut info) };
        if ok==0 {return Err(fail("CreateProcessW AppContainer"));}
        drop(stdio);
        let _thread = OwnedHandle(info.thread);
        Ok((OwnedHandle(info.process), info.pid))
    }

    fn denied<T>(r:io::Result<T>)->bool { matches!(r,Err(e) if e.kind()==io::ErrorKind::PermissionDenied) }

    // A timeout or connection refusal is not proof of access denial.
    fn network_result<T>(result:io::Result<T>)->u8 {
        match result {
            Ok(_) => 15,
            Err(e) if e.raw_os_error()==Some(10013) || e.kind()==io::ErrorKind::PermissionDenied => 0,
            Err(e) if e.raw_os_error()==Some(10060) || e.kind()==io::ErrorKind::TimedOut => 16,
            Err(e) if e.raw_os_error()==Some(10061) || e.kind()==io::ErrorKind::ConnectionRefused => 17,
            Err(_) => 18,
        }
    }

    fn classify_timeout_with_diagnosis(outcome:u8, status:u32, reason:i32)->u8 {
        // ERROR_SUCCESS + an explicitly documented missing-capability reason.
        if outcome==16 && status==0 && matches!(reason,1..=3) { 19 } else { outcome }
    }

    #[cfg(test)]
    #[test]
    fn only_a_successful_missing_capability_diagnosis_corroborates_timeout() {
        assert_eq!(classify_timeout_with_diagnosis(16,0,1),19);
        assert_eq!(classify_timeout_with_diagnosis(16,0,2),19);
        assert_eq!(classify_timeout_with_diagnosis(16,0,3),19);
        for reason in [-1,0,4,5] {
            assert_eq!(classify_timeout_with_diagnosis(16,0,reason),16);
        }
        assert_eq!(classify_timeout_with_diagnosis(16,5,1),16);
        assert_eq!(classify_timeout_with_diagnosis(15,0,1),15);
        assert_eq!(classify_timeout_with_diagnosis(17,0,1),17);
    }

    fn diagnose_loopback_timeout(address:SocketAddr)->Option<(u32,i32)> {
        if !address.ip().is_loopback() { return None; }
        const LOAD_LIBRARY_SEARCH_SYSTEM32:u32=0x800;
        type Diagnose=unsafe extern "system" fn(*const u16,*mut i32)->u32;
        let name=wide("FirewallAPI.dll");
        let literal=wide(address.ip().to_string());
        unsafe {
            let module=LoadLibraryExW(name.as_ptr(),ptr::null_mut(),LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() { return None; }
            let symbol=GetProcAddress(module,b"NetworkIsolationDiagnoseConnectFailureAndGetInfo\0".as_ptr());
            if symbol.is_null() { FreeLibrary(module); return None; }
            let diagnose:Diagnose=std::mem::transmute(symbol);
            let mut reason=-1;
            let status=diagnose(literal.as_ptr(),&mut reason);
            FreeLibrary(module);
            Some((status,reason))
        }
    }

    fn child(private:&Path,address:SocketAddr)->u8 {
        if !matches!(is_appcontainer(),Ok(true)){return 11;}
        if !denied(fs::read(private)){return 12;}
        if !denied(fs::OpenOptions::new().write(true).open(private)){return 13;}
        if !address.ip().is_loopback(){return 14;}
        let outcome=network_result(TcpStream::connect_timeout(&address,Duration::from_secs(2)));
        if outcome==16 {
            if let Some((status,reason))=diagnose_loopback_timeout(address) {
                return classify_timeout_with_diagnosis(outcome,status,reason);
            }
        }
        outcome
    }

    fn listener_control(listener: &TcpListener, address: SocketAddr) -> Result<(), String> {
        let _control = TcpStream::connect_timeout(&address, Duration::from_secs(2))
            .map_err(|e| format!("Trusted listener control connect: {e}"))?;
        let started = std::time::Instant::now();
        loop {
            match listener.accept() {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock
                    && started.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(5)),
                Err(error) => return Err(format!("Trusted listener control accept: {error}")),
            }
        }
    }

    fn observe_loopback<F>(listener: &TcpListener, launch_child: F) -> Result<(u32, u32, SocketAddr), String>
    where
        F: FnOnce(SocketAddr) -> Result<(u32, u32), String>,
    {
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        listener_control(listener, address)?;
        let (code, pid) = launch_child(address)?;
        match listener.accept() {
            Ok(_) => return Err("AppContainer TCP failure: listener received a child connection".into()),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(format!("Listener observation failed: {error}")),
        }
        listener_control(listener, address)?;
        Ok((code, pid, address))
    }

    fn report_loopback_outcome(code: u32, pid: u32, address: SocketAddr) -> Result<(), String> {
        match code {
            0 => println!("Nimbo AppContainer: local TCP permission denial passed ({})", address.ip()),
            19 => println!("Nimbo AppContainer: loopback blocked; Windows diagnosed a missing capability after timeout"),
            15 => return Err("AppContainer TCP failure: child connected".into()),
            16 => {
                println!("Nimbo WFP correlation pid={pid} listener={} port={}", std::process::id(), address.port());
                return Err(format!("AppContainer TCP inconclusive: connection to {} timed out; listener controls passed", address.ip()));
            }
            17 => return Err("AppContainer TCP inconclusive: connection refused; listener controls passed".into()),
            18 => return Err("AppContainer TCP inconclusive: unexpected socket error".into()),
            _ => return Err(format!("AppContainer child failed check {code}")),
        }
        Ok(())
    }

    fn parent()->Result<(),String> {
        if is_appcontainer()? { return Err("Parent unexpectedly sandboxed".into()); }
        let nonce=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
        let name=format!("Nimbo.Probe.{}.{}",std::process::id(),nonce);
        let scratch_path=std::env::temp_dir().join(&name);
        fs::create_dir(&scratch_path).map_err(|e|e.to_string())?;
        let scratch=Scratch(scratch_path);
        let public=scratch.0.join("launch");
        fs::create_dir(&public).map_err(|e|e.to_string())?;
        let exe=public.join("probe.exe");
        fs::copy(std::env::current_exe().map_err(|e|e.to_string())?,&exe).map_err(|e|e.to_string())?;
        let private=scratch.0.join("private.txt");
        fs::write(&private,b"synthetic sentinel").map_err(|e|e.to_string())?;
        assert_eq!(fs::read(&private).map_err(|e|e.to_string())?,b"synthetic sentinel");
        let listener=TcpListener::bind("127.0.0.1:0").map_err(|e|e.to_string())?;
        let profile=Profile::new(&name)?;
        let sid=profile.sid_string()?;
        let icacls=PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot missing")?).join("System32").join("icacls.exe");
        // Grant only this temporary identity read/execute on the staged executable directory.
        // The sentinel is outside that grant. Never change a user directory or network policy.
        let result=Command::new(icacls).arg(&public).arg("/grant:r").arg(format!("*{sid}:(OI)(CI)(RX)")).arg("/T").output().map_err(|e|e.to_string())?;
        if !result.status.success(){return Err("Temporary executable ACL failed".into());}
        let (code, pid, address) = observe_loopback(&listener, |address| {
            launch(&profile, &exe, &private, address, &public)
        })?;
        if matches!(code, 0 | 15..=19) {
            println!("Nimbo AppContainer: token and private file read/write denial passed");
        }
        report_loopback_outcome(code, pid, address)
    }


    // Read-only observation: absence of a loopback exemption is not a packet-level denial.
    fn require_no_loopback_exemption(profile:&Profile)->Result<(),String> {
        type Query=unsafe extern "system" fn(*mut u32,*mut *mut SidAttributes)->u32;
        unsafe {
            let heap=GetProcessHeap();
            if heap.is_null() { return Err(fail("GetProcessHeap")); }
            let module=LoadLibraryExW(wide("FirewallAPI.dll").as_ptr(),ptr::null_mut(),0x800);
            if module.is_null() { return Err(fail("Load FirewallAPI from System32")); }
            let symbol=GetProcAddress(module,b"NetworkIsolationGetAppContainerConfig\0".as_ptr());
            if symbol.is_null() {
                let error=fail("Read Windows loopback exemptions");
                FreeLibrary(module);
                return Err(error);
            }
            let query:Query=std::mem::transmute(symbol);
            let mut count=0u32;
            let mut rows=ptr::null_mut();
            let result=query(&mut count,&mut rows);
            // Windows documents process-heap ownership of the array and each SID.
            let mut invalid=count!=0 && rows.is_null();
            let mut exempt=false;
            if !rows.is_null() {
                for i in 0..count as usize {
                    let sid=(*rows.add(i)).sid;
                    if sid.is_null() { invalid=true; continue; }
                    if result==0 && EqualSid(profile.sid,sid)!=0 { exempt=true; }
                    if HeapFree(heap,0,sid)==0 { invalid=true; }
                }
                if HeapFree(heap,0,rows.cast())==0 { invalid=true; }
            }
            FreeLibrary(module);
            if result!=0 { return Err(format!("Unable to attest Windows loopback exemptions (code {result})")); }
            if invalid { return Err("Invalid Windows loopback exemption result".into()); }
            if exempt { return Err("The exact worker profile is exempt from Windows loopback isolation".into()); }
            Ok(())
        }
    }

    const FIXTURE: &[u8] = nimbo_core::dom::TRANSPORT_FIXTURE.as_bytes();
    const INPUT_SIZE: usize = 8 + FIXTURE.len();
    const MAX_DIAGNOSTIC: usize = 512;

    fn output_pipe() -> Result<(fs::File, fs::File), String> {
        let mut read = ptr::null_mut();
        let mut write = ptr::null_mut();
        // Both ends start private. The launcher explicitly allows only the writer.
        if unsafe { CreatePipe(&mut read, &mut write, ptr::null(), 4096) } == 0 {
            return Err(fail("Create renderer output pipe"));
        }
        Ok(unsafe { (fs::File::from_raw_handle(read), fs::File::from_raw_handle(write)) })
    }

    fn drain_output(
        reader: &mut fs::File,
        output: &mut Vec<u8>,
        limit: usize,
        stream: &str,
    ) -> Result<bool, String> {
        let mut available = 0;
        // The broker is the only reader, so reading the available bytes cannot
        // wait for the worker to write more data.
        let ok = unsafe {
            PeekNamedPipe(reader.as_raw_handle(), ptr::null_mut(), 0, ptr::null_mut(),
                &mut available, ptr::null_mut())
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::BrokenPipe {
                return Ok(true);
            }
            return Err(format!("Inspect renderer {stream}: {error}"));
        }
        let available = available as usize;
        if available > limit - output.len() {
            return Err(format!("Isolated renderer {stream} exceeded its limit"));
        }
        if available != 0 {
            let start = output.len();
            output.resize(start + available, 0);
            reader.read_exact(&mut output[start..])
                .map_err(|e| format!("Read renderer {stream}: {e}"))?;
        }
        Ok(false)
    }

    #[test]
    fn pipe_checks_cumulative_limit_before_accepting_more_bytes() {
        let (mut reader, mut writer) = output_pipe().unwrap();
        let mut output = Vec::new();
        writer.write_all(b"abc").unwrap();
        assert!(!drain_output(&mut reader, &mut output, 3, "test").unwrap());
        assert_eq!(output, b"abc");
        writer.write_all(b"d").unwrap();
        assert!(drain_output(&mut reader, &mut output, 3, "test").is_err());
        assert_eq!(output, b"abc");
    }

    #[test]
    fn pipe_drains_final_bytes_after_writer_closes() {
        let (mut reader, mut writer) = output_pipe().unwrap();
        let mut output = Vec::new();
        writer.write_all(b"abc").unwrap();
        drop(writer);
        assert!(!drain_output(&mut reader, &mut output, 3, "test").unwrap());
        assert!(drain_output(&mut reader, &mut output, 3, "test").unwrap());
        assert_eq!(output, b"abc");
    }

    fn collect_renderer_output(
        process: &OwnedHandle,
        mut pixel_pipe: fs::File,
        mut diagnostic_pipe: fs::File,
        pixel_limit: usize,
    ) -> Result<(u32, Vec<u8>, Vec<u8>), String> {
        let start = Instant::now();
        let mut pixels = Vec::new();
        let mut diagnostic = Vec::new();
        loop {
            if start.elapsed() >= Duration::from_secs(10) {
                return Err("Isolated renderer timed out".into());
            }
            let pixels_closed = drain_output(&mut pixel_pipe, &mut pixels, pixel_limit, "pixels")?;
            let diagnostic_closed = drain_output(&mut diagnostic_pipe, &mut diagnostic, MAX_DIAGNOSTIC, "diagnostics")?;
            match unsafe { WaitForSingleObject(process.0, 0) } {
                0 if pixels_closed && diagnostic_closed => {
                    return Ok((exit_code(process)?, pixels, diagnostic));
                }
                0 | 258 => thread::sleep(Duration::from_millis(5)),
                wait => return Err(format!("AppContainer renderer wait: {wait:#x}")),
            }
        }
    }

    fn fixture_frame() -> Vec<u8> {
        let mut frame = b"NHT1".to_vec();
        frame.extend_from_slice(&(FIXTURE.len() as u32).to_le_bytes());
        frame.extend_from_slice(FIXTURE);
        frame
    }

    struct WorkerLaunch {
        profile: Profile,
        exe: PathBuf,
        public: PathBuf,
        scratch: Scratch,
    }

    impl WorkerLaunch {
        fn render(&self, expected_sid: &str, frame: &[u8], scroll_y: u32, viewport: bool) -> Result<(u32, Vec<u8>, Vec<u8>), String> {
            // Only the three allowlisted handles cross into the renderer.
            let input = self.scratch.0.join("fixture-input");
            fs::write(&input, frame).map_err(|e| format!("Stage renderer fixture: {e}"))?;
            let open_error = |error| format!("Open renderer fixture handle: {error}");
            // Confirm the exact pathname is writable to the broker before the
            // child's denial check. This open neither truncates nor writes.
            drop(fs::OpenOptions::new().write(true).open(&input).map_err(open_error)?);
            let (pixels, pixel_writer) = output_pipe()?;
            let (diagnostic, diagnostic_writer) = output_pipe()?;
            let files = [fs::File::open(&input).map_err(open_error)?, pixel_writer, diagnostic_writer];
            let mut cmd = OsString::from("\"");
            cmd.push(&self.exe);
            let (mode, pixel_limit) = if viewport {
                ("\" --isolated-viewport-ipc ", LAB_VIEWPORT_FRAME_MAX_SIZE)
            } else {
                ("\" --isolated-fixture-ipc ", LAB_PIXEL_FRAME_SIZE)
            };
            cmd.push(mode);
            cmd.push(expected_sid);
            cmd.push(" --scroll-y ");
            cmd.push(scroll_y.to_string());
            let (process, _) = start_command(&self.profile, &self.exe, cmd, &self.public, Some(files), true)?;
            let result = collect_renderer_output(&process, pixels, diagnostic, pixel_limit);
            if result.is_err() {
                stop_process(&process);
            }
            result
        }

        fn render_fixture(&self, frame: &[u8], scroll_y: u32, viewport: bool) -> Result<Vec<u8>, String> {
            let (code, pixels, diagnostic) = self.render(&self.profile.sid_string()?, frame, scroll_y, viewport)?;
            if code != 0 {
                let message = String::from_utf8_lossy(&diagnostic);
                return Err(format!("Isolated renderer IPC failed ({code}): {message}"));
            }
            let surface = if viewport {
                Viewport::from_lab_viewport_frame(&pixels, scroll_y).map(|result| result.surface)
            } else {
                Surface::from_lab_renderer_frame(&pixels)
            }.map_err(|error| format!("Invalid pixels from AppContainer: {error:?}"))?;
            if scroll_y == 0 && !surface.pixels().contains(&0xff0000) {
                return Err("Isolated renderer IPC did not return expected red text".into());
            }
            Ok(pixels)
        }
    }

    fn render_transport_fixture(scroll_y: u32, viewport: bool) -> Result<(), String> {
        let mut frame = Vec::with_capacity(INPUT_SIZE + 1);
        io::stdin().lock().take((INPUT_SIZE + 1) as u64).read_to_end(&mut frame)
            .map_err(|e| e.to_string())?;
        if frame != fixture_frame() {
            return Err("Only the fixed transport fixture is allowed".into());
        }
        let worker = stage_worker("nimbo-render-worker.exe")?;
        require_no_loopback_exemption(&worker.profile)?;
        let pixels = worker.render_fixture(&frame, scroll_y, viewport)?;
        io::stdout().lock().write_all(&pixels).map_err(|e| e.to_string())
    }

    fn verify_renderer_ipc(worker: &WorkerLaunch) -> Result<(), String> {
        let frame = fixture_frame();
        let wrong_profile = Profile::new(&format!("Nimbo.WrongIpc.{}", std::process::id()))?;
        let (wrong_code, wrong_pixels, _) = worker.render(&wrong_profile.sid_string()?, &frame, 0, false)?;
        if wrong_code != 1 || !wrong_pixels.is_empty() {
            return Err("Isolated renderer IPC accepted the wrong profile".into());
        }

        let sid = worker.profile.sid_string()?;
        let (invalid_code, invalid_pixels, _) = worker.render(&sid, &frame[..frame.len() - 1], 0, false)?;
        if invalid_code != 1 || !invalid_pixels.is_empty() {
            return Err("Isolated renderer IPC accepted a truncated fixture".into());
        }

        worker.render_fixture(&frame, 0, false)?;
        println!("Nimbo real AppContainer renderer: fixture IPC pixels passed");
        println!("Nimbo real AppContainer renderer: fixture pathname read/write denial passed");
        let requested_y = nimbo_core::raster::MAX_SIDE;
        let pixels = worker.render_fixture(&frame, requested_y, true)?;
        let viewport = Viewport::from_lab_viewport_frame(&pixels, requested_y)
            .map_err(|error| format!("Invalid scrolled pixels: {error:?}"))?;
        if viewport.scroll_y != viewport.max_scroll_y || viewport.scroll_y == 0
            || viewport.surface.pixels().last() != Some(&0x117744) || viewport.surface.pixels().contains(&0xff0000) {
            return Err("Isolated renderer did not reach the bottom of its fixture".into());
        }
        println!("Nimbo real AppContainer renderer: fixed-size scrolled viewport passed");
        Ok(())
    }

    fn stage_worker(executable: &str) -> Result<WorkerLaunch, String> {
        if is_appcontainer()? { return Err("Parent unexpectedly sandboxed".into()); }
        let nonce=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
        let name=format!("Nimbo.WorkerProbe.{}.{}",std::process::id(),nonce);
        let path=std::env::temp_dir().join(&name);
        fs::create_dir(&path).map_err(|e|e.to_string())?;
        let scratch=Scratch(path);
        let public=scratch.0.join("launch");
        fs::create_dir(&public).map_err(|e|e.to_string())?;
        let source=std::env::current_exe().map_err(|e|e.to_string())?.with_file_name(executable);
        let exe=public.join(executable);
        fs::copy(source,&exe).map_err(|e|e.to_string())?;
        let profile=Profile::new(&name)?;
        let sid=profile.sid_string()?;
        let icacls=PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot missing")?).join("System32").join("icacls.exe");
        let result=Command::new(icacls).arg(&public).arg("/grant:r").arg(format!("*{sid}:(OI)(CI)(RX)")).arg("/T").output().map_err(|e|e.to_string())?;
        if !result.status.success() { return Err("Temporary worker executable ACL failed".into()); }
        Ok(WorkerLaunch { profile, exe, public, scratch })
    }

    fn renderer_network(ipv6: bool) -> Result<(), String> {
        let worker = stage_worker("nimbo-render-worker.exe")?;
        require_no_loopback_exemption(&worker.profile)?;
        let sid = worker.profile.sid_string()?;
        let bind = if ipv6 { "[::1]:0" } else { "127.0.0.1:0" };
        let listener = TcpListener::bind(bind).map_err(|e| format!("Bind {bind}: {e}"))?;
        let (code, pid, address) = observe_loopback(&listener, |address| {
            let mut cmd = OsString::from("\"");
            cmd.push(&worker.exe);
            cmd.push("\" --isolated-loopback-probe ");
            cmd.push(&sid);
            cmd.push(" ");
            cmd.push(address.to_string());
            launch_command(&worker.profile, &worker.exe, cmd, &worker.public, true)
        })?;
        if matches!(code, 0 | 15..=18) {
            println!("Nimbo real AppContainer renderer: TCP probe identity and listener controls passed");
        }
        report_loopback_outcome(code, pid, address)
    }

    fn worker_positive(renderer: bool)->Result<(),String> {
        let executable = if renderer { "nimbo-render-worker.exe" } else { "nimbo-js-worker.exe" };
        let worker = stage_worker(executable)?;
        let WorkerLaunch { profile, exe, public, .. } = &worker;
        let sid = profile.sid_string()?;
        let other_name = format!("Nimbo.WrongSmoke.{}", std::process::id());
        let mut cmd=OsString::from("\""); cmd.push(&exe); cmd.push("\" --isolated-fixture-smoke "); cmd.push(&sid);
        let other=Profile::new(&other_name)?;
        let mut mismatch=OsString::from("\""); mismatch.push(&exe); mismatch.push("\" --isolated-fixture-smoke "); mismatch.push(other.sid_string()?);
        let (mismatch_code,_)=launch_command(profile,exe,mismatch,public,renderer)?;
        if mismatch_code != 1 { return Err(format!("Real worker did not reject the wrong profile ({mismatch_code})")); }
        let (code,_)=launch_command(profile,exe,cmd,public,renderer)?;
        if code != 0 { return Err(format!("Isolated worker fixture rejected or failed ({code})")); }
        if renderer {
            println!("Nimbo real AppContainer renderer: trusted fixture passed");
            println!("Nimbo real AppContainer renderer: Win32k lockdown confirmed");
        }
        else {
            println!("Nimbo real AppContainer worker: trusted fixture passed");
            println!("Nimbo real AppContainer worker: JavaScript and WebAssembly fixture passed");
        }
        require_no_loopback_exemption(&profile)?;
        if renderer {
            println!("Nimbo real AppContainer renderer: no Windows loopback exemption for exact profile");
            verify_renderer_ipc(&worker)?;
        }
        else { println!("Nimbo real AppContainer worker: no Windows loopback exemption for exact profile"); }
        Ok(())
    }

    pub fn run()->u8 {
        let args:Vec<_>=std::env::args_os().skip(1).collect();
        match args.as_slice() {
            []=>match parent(){Ok(())=>0,Err(e)=>{eprintln!("{e}");1}},
            [mode] if mode=="--worker-positive"=>match worker_positive(false){Ok(())=>0,Err(e)=>{eprintln!("{e}");1}},
            [mode] if mode=="--renderer-positive"=>match worker_positive(true){Ok(())=>0,Err(e)=>{eprintln!("{e}");1}},
            [mode, rest @ ..] if mode == "--render-transport-fixture" || mode == "--render-transport-viewport" => {
                let scroll_y = match rest {
                    [] => 0,
                    [flag, raw] if flag == "--scroll-y" => {
                        let value = raw.to_str().and_then(|text| text.parse::<u32>().ok());
                        let Some(value) = value.filter(|offset| *offset <= nimbo_core::raster::MAX_SIDE) else { return 2; };
                        value
                    }
                    _ => return 2,
                };
                match render_transport_fixture(scroll_y, mode == "--render-transport-viewport") {Ok(())=>0,Err(e)=>{eprintln!("{e}");1}}
            }
            [mode] if mode=="--renderer-network-v4" || mode=="--renderer-network-v6"=>
                match renderer_network(mode=="--renderer-network-v6"){Ok(())=>0,Err(e)=>{eprintln!("{e}");1}},
            [mode,private,address] if mode=="--child"=>{
                match address.to_str().and_then(|s|s.parse().ok()){Some(a)=>child(Path::new(private),a),None=>2}
            }
            _=>2,
        }
    }
}

fn main()->std::process::ExitCode {
    #[cfg(windows)]
    { std::process::ExitCode::from(windows::run()) }
    #[cfg(not(windows))]
    { eprintln!("AppContainer probe is Windows-only.");std::process::ExitCode::FAILURE }
}

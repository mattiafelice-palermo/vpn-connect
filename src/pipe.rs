//! Overlapped named-pipe I/O, so one side can wait for a line while the other writes.
use crate::wide;
use std::sync::Mutex;
use windows::{core::*, Win32::{Foundation::*, Security::{Authorization::*, *}, Storage::FileSystem::*, System::{IO::*, Pipes::*, Threading::*}}};

pub struct Pipe {
    h: HANDLE,
    write: Mutex<()>,
}
unsafe impl Send for Pipe {}
unsafe impl Sync for Pipe {}
impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.h); }
    }
}

struct Ev(HANDLE);
impl Ev {
    fn new() -> Result<Ev> { Ok(Ev(unsafe { CreateEventW(None, true, false, None)? })) }
}
impl Drop for Ev {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

impl Pipe {
    /// SYSTEM and Administrators: full. Interactive users: read and write, but not create further instances
    /// (which would let another program pose as the service). No remote clients.
    pub fn listen(name: &str, first: bool) -> Result<Pipe> {
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            // Console test mode runs unelevated, so the owner also needs access.
            let sddl = wide("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)(A;;0x12019b;;;IU)");
            ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(sddl.as_ptr()), SDDL_REVISION_1, &mut sd, None)?;
            let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: false.into() };
            let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
            if first { mode |= FILE_FLAG_FIRST_PIPE_INSTANCE; }
            let h = CreateNamedPipeW(PCWSTR(wide(name).as_ptr()), mode, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 8, 65536, 65536, 0, Some(&sa));
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            if h.is_invalid() { return Err(Error::from_win32()); }
            Ok(Pipe { h, write: Mutex::new(()) })
        }
    }

    pub fn accept(&self) -> Result<()> {
        let ev = Ev::new()?;
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let r = unsafe { ConnectNamedPipe(self.h, Some(&mut ov)) };
        match r {
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
            r => self.finish(r, &mut ov).map(|_| ()),
        }
    }

    /// Opens the service's pipe and checks that the process behind it is `server_pid`.
    pub fn open(name: &str, server_pid: Option<u32>) -> Result<Pipe> {
        unsafe {
            let h = CreateFileW(PCWSTR(wide(name).as_ptr()), GENERIC_READ.0 | FILE_WRITE_DATA.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None)?;
            let p = Pipe { h, write: Mutex::new(()) };
            if let Some(want) = server_pid {
                let mut pid = 0;
                GetNamedPipeServerProcessId(h, &mut pid)?;
                if pid != want { return Err(E_ACCESSDENIED.into()); }
            }
            Ok(p)
        }
    }

    fn finish(&self, r: Result<()>, ov: &mut OVERLAPPED) -> Result<u32> {
        if let Err(e) = r {
            if e.code() != ERROR_IO_PENDING.to_hresult() { return Err(e); }
        }
        let mut n = 0;
        unsafe { GetOverlappedResult(self.h, ov, &mut n, true)? };
        Ok(n)
    }

    fn read(&self, buf: &mut [u8]) -> Result<usize> {
        let ev = Ev::new()?;
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let r = unsafe { ReadFile(self.h, Some(buf), None, Some(&mut ov)) };
        Ok(self.finish(r, &mut ov)? as usize)
    }

    pub fn send<T: serde::Serialize>(&self, v: &T) -> Result<()> {
        let mut data = serde_json::to_vec(v).map_err(|_| Error::from(E_FAIL))?;
        data.push(b'\n');
        let _g = self.write.lock().unwrap();
        let mut at = 0;
        while at < data.len() {
            let ev = Ev::new()?;
            let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
            let r = unsafe { WriteFile(self.h, Some(&data[at..]), None, Some(&mut ov)) };
            at += self.finish(r, &mut ov)? as usize;
        }
        Ok(())
    }

    /// Calls `f` for every message until it returns false, or the other side goes away or misbehaves.
    pub fn each<T: serde::de::DeserializeOwned>(&self, mut f: impl FnMut(T) -> bool) {
        let (mut acc, mut buf) = (Vec::new(), [0u8; 4096]);
        while let Ok(n) = self.read(&mut buf) {
            if n == 0 { break; }
            acc.extend_from_slice(&buf[..n]);
            while let Some(i) = acc.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = acc.drain(..=i).collect();
                match serde_json::from_slice(&line) { Ok(v) => if !f(v) { return }, Err(_) => return }
            }
            if acc.len() > 65536 { return; }
        }
    }
}

//! Connection to the background service, starting it when needed.
use crate::{post, Msg};
use std::{sync::Arc, time::Duration};
use vpn_core::{pipe::Pipe, proto::{Event, Phase, Request}, wide, PIPE_NAME, SERVICE_NAME};
use windows::{core::*, Win32::{Foundation::*, System::Services::*}};

fn service_pid() -> std::result::Result<u32, String> {
    unsafe {
        let m = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| e.message())?;
        let r = (|| {
            let s = OpenServiceW(m, PCWSTR(wide(SERVICE_NAME).as_ptr()), SERVICE_START | SERVICE_QUERY_STATUS).map_err(|_| "The VPN Connect background service is not installed. Run the installer again.".to_string())?;
            let r = (|| {
                for i in 0..60 {
                    let mut st = SERVICE_STATUS_PROCESS::default();
                    let mut n = 0;
                    let buf = std::slice::from_raw_parts_mut(&mut st as *mut _ as *mut u8, size_of::<SERVICE_STATUS_PROCESS>());
                    QueryServiceStatusEx(s, SC_STATUS_PROCESS_INFO, Some(buf), &mut n).map_err(|e| e.message())?;
                    match st.dwCurrentState {
                        SERVICE_RUNNING => return Ok(st.dwProcessId),
                        SERVICE_STOPPED if i == 0 || i == 30 => if let Err(e) = StartServiceW(s, None) { if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() { return Err(format!("The background service did not start: {}", e.message())); } },
                        _ => {}
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err("The background service did not start in time.".to_string())
            })();
            let _ = CloseServiceHandle(s);
            r
        })();
        let _ = CloseServiceHandle(m);
        r
    }
}

fn open() -> std::result::Result<Pipe, String> {
    #[cfg(feature = "demo")]
    if let Ok(n) = std::env::var("VPN_CONNECT_PIPE") { return Pipe::open(&n, None).map_err(|e| e.message()); }
    let pid = service_pid()?;
    for _ in 0..30 {
        match Pipe::open(PIPE_NAME, Some(pid)) { Ok(p) => return Ok(p), Err(e) if e.code() == E_ACCESSDENIED => return Err("The background service could not be verified.".into()), Err(_) => std::thread::sleep(Duration::from_millis(100)) }
    }
    Err("The background service is not answering.".into())
}

/// Opens the pipe, sends the request, then forwards everything the service reports.
pub fn start(req: Request) {
    std::thread::spawn(move || match open() {
        Err(e) => post(Msg::LinkDown(Some(e))),
        Ok(p) => {
            let p = Arc::new(p);
            post(Msg::LinkUp(p.clone()));
            let mut first = true;
            if p.send(&req).is_ok() { 
                // The first message only describes the past. Closing the pipe once the tunnel is gone lets the service stop.
                p.each(|e: Event| {
                    if std::mem::take(&mut first) { return true; }
                    let over = matches!(&e, Event::Status(s) if s.phase == Phase::Idle);
                    post(Msg::Service(e));
                    !over
                });
             }
            post(Msg::LinkDown(None));
        }
    });
}

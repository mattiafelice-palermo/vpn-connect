//! End-to-end check of the service in console mode. Usage: pipe_test <service.exe> <dir with fake openconnect.exe>
use std::{os::windows::process::CommandExt, process::Command, sync::{mpsc, Arc}, thread, time::{Duration, Instant}};
use vpn_core::{pipe::Pipe, proto::*};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let name = format!(r"\\.\pipe\vpn-connect-test-{}", std::process::id());
    struct Kill(std::process::Child); impl Drop for Kill { fn drop(&mut self) { let _ = self.0.kill(); } }
    let svc = Kill(Command::new(&a[1]).args(["--console", &name, &a[2]]).creation_flags(0x08000000).spawn().unwrap());
    let pid = svc.0.id();
    let mut p = None;
    for _ in 0..50 { match Pipe::open(&name, Some(pid)) { Ok(x) => { p = Some(Arc::new(x)); break } _ => thread::sleep(Duration::from_millis(50)) } }
    let p = p.expect("pipe");
    assert!(Pipe::open(&name, Some(pid + 1)).is_err(), "wrong server pid must be refused"); println!("ok   refuses a pipe owned by another process");
    let (tx, rx) = mpsc::channel(); let q = p.clone(); thread::spawn(move || q.each(|e: Event| { tx.send(e).is_ok() }));
    let mut logs = String::new();
    let mut until = |what: &str, f: &dyn Fn(&Status) -> bool| -> Status {
        let t = Instant::now();
        loop { match rx.recv_timeout(Duration::from_secs(8)) { Ok(Event::Log { line }) => { logs += &line; logs.push('\n'); } Ok(Event::Status(s)) if f(&s) => { println!("ok   {what} ({} ms)", t.elapsed().as_millis()); return s } Ok(_) => {} Err(_) => panic!("timeout: {what}\n{logs}") } }
    };
    let c = |user: &str| Request::Connect { host: "vpn.example.com".into(), user: user.into(), secret: "TOPSECRETCOOKIE".into(), kind: Secret::PreloginCookie, pin: None };
    p.send(&c("me@example.com")).unwrap();
    let s = until("connects", &|s| s.phase == Phase::Connected); assert_eq!((s.address.as_str(), s.cipher.as_str(), s.transport.as_str()), ("10.20.30.40", "TLS1.2, AES-256-GCM", "ESP over UDP"));
    p.send(&Request::Disconnect).unwrap(); let s = until("Ctrl+C stops it cleanly", &|s| s.phase == Phase::Idle); assert_eq!(s.failure, None);
    p.send(&c("refused")).unwrap(); let s = until("reports a refused sign-in", &|s| s.phase == Phase::Idle); assert_eq!(s.failure, Some(Failure::Refused));
    p.send(&c("dropped")).unwrap(); let s = until("reports a dropped tunnel", &|s| s.phase == Phase::Idle); assert!(matches!(s.failure, Some(Failure::Dropped(_))), "{s:?}");
    p.send(&c("again@example.com")).unwrap(); until("reconnects after a drop", &|s| s.phase == Phase::Connected);
    p.send(&Request::Disconnect).unwrap(); until("second Ctrl+C works too", &|s| s.phase == Phase::Idle);
    p.send(&Request::Connect { host: "--script=evil".into(), user: "x".into(), secret: "y".into(), kind: Secret::PreloginCookie, pin: None }).unwrap();
    until("rejects an injected option", &|s| matches!(&s.failure, Some(Failure::Other(m)) if m.contains("address")));
    drop(until);
    assert!(logs.contains("Logout successful"), "graceful stop missing"); assert!(!logs.contains("TOPSECRET"), "secret leaked"); println!("ok   cookie never appears in the log");
    println!("--- log\n{}", logs.lines().take(12).collect::<Vec<_>>().join("\n"));
}

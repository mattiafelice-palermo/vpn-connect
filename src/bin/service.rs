//! Runs openconnect with the rights a tunnel needs. Started on demand by the app; stops itself when unused.
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{atomic::{AtomicBool, AtomicU64, Ordering::SeqCst}, Arc, Mutex, OnceLock},
    thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use vpn_core::{pipe::Pipe, proto::*, wide, ADAPTER, PIPE_NAME, SERVICE_NAME};
use vpn_core::proto::Event;
use windows::{core::*, Win32::{Foundation::*, NetworkManagement::{IpHelper::{ConvertInterfaceAliasToLuid, FreeMibTable, GetIfEntry2, GetUnicastIpAddressTable, MIB_IF_ROW2}}, Networking::WinSock::AF_INET, System::{Console::*, Diagnostics::ToolHelp::*, Services::*, Threading::*}}};

struct Tunnel { pid: u32, secret: String, last_error: String, user_stop: bool, reason: Option<String> }
struct Shared {
    status: Mutex<Status>,
    tunnel: Mutex<Option<Tunnel>>,
    clients: Mutex<Vec<(u64, Arc<Pipe>)>>,
    last_client: Mutex<Instant>,
    dir: PathBuf,
    stopping: AtomicBool,
}
static S: OnceLock<Shared> = OnceLock::new();
fn s() -> &'static Shared { S.get().unwrap() }

fn broadcast(e: Event) {
    let list: Vec<_> = s().clients.lock().unwrap().iter().map(|c| c.1.clone()).collect();
    for c in list { let _ = c.send(&e); }
}
fn log(line: impl Into<String>) { broadcast(Event::Log { line: line.into() }); }
fn update(f: impl FnOnce(&mut Status)) {
    let st = { let mut g = s().status.lock().unwrap(); let old = g.clone(); f(&mut g); if *g == old { return; } g.clone() };
    broadcast(Event::Status(st));
}

fn connect(host: String, user: String, secret: String, kind: Secret, pin: Option<String>) {
    let mut slot = s().tunnel.lock().unwrap();
    if slot.is_some() {
        log("A connection is already active");
        let st = s().status.lock().unwrap().clone();
        return broadcast(Event::Status(st));
    }
    let dir = &s().dir;
    let mut c = Command::new(dir.join("openconnect.exe"));
    c.args(["--protocol=gp", "--os=win", "--passwd-on-stdin", "--non-inter"])
        // After a minute the app signs in again, which also helps when the one-time pass has expired
        .arg("--reconnect-timeout=60")
        .arg(format!("--user={user}"))
        .arg(format!("--usergroup={}", kind.usergroup()))
        .arg(format!("--interface={ADAPTER}"))
        .arg(format!("--script={}", dir.join("route-guard.js").display()));
    // The routes and DNS script writes its output to this folder, for the app's log
    let run = dir.join("run");
    let _ = std::fs::create_dir_all(&run);
    let _ = std::fs::remove_file(run.join("vpnc.log"));
    c.envs([("TMP", &run), ("TEMP", &run), ("VPN_CONNECT_RUN", &run)]).env("LOG2FILE", "1");
    if let Some(p) = pin { c.arg(format!("--servercert={p}")); }
    c.arg(&host).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
    update(|t| *t = Status { phase: Phase::Connecting, host: host.clone(), user: user.clone(), ..Default::default() });
    // An inherited "ignore Ctrl+C" flag would pass on to openconnect and make a clean stop impossible.
    unsafe { let _ = SetConsoleCtrlHandler(None, false); }
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => return update(|t| { t.phase = Phase::Idle; t.failure = Some(Failure::Other(format!("openconnect could not start: {e}"))) }),
    };
    log("openconnect started, adapter: Wintun");
    if let Some(mut i) = child.stdin.take() { let _ = i.write_all(format!("{secret}\n").as_bytes()); }
    let (o, e) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    *slot = Some(Tunnel { pid: child.id(), secret, last_error: String::new(), user_stop: false, reason: None });
    drop(slot);
    thread::spawn(move || watch(child, o, e));
}

fn watch(mut child: Child, out: impl Read + Send + 'static, err: impl Read + Send + 'static) {
    let a = thread::spawn(move || lines(out, false));
    let b = thread::spawn(move || lines(err, true));
    let code = child.wait().ok().and_then(|c| c.code()).unwrap_or(-1);
    let _ = (a.join(), b.join());
    let t = s().tunnel.lock().unwrap().take();
    let (last, user, reason) = t.map_or((String::new(), true, None), |t| (t.last_error, t.user_stop, t.reason));
    script_log();
    log(format!("openconnect ended, code {code}"));
    update(|st| {
        let was = st.phase.clone();
        let failure = if reason.is_some() { reason.map(Failure::Other) } else if user { None } else if was == Phase::Connected { Some(Failure::Dropped(last)) } else { Some(st.failure.take().unwrap_or(Failure::Other(last))) };
        *st = Status { failure, host: st.host.clone(), ..Default::default() };
    });
    unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); }
}

fn lines(r: impl Read, is_err: bool) {
    let mut r = BufReader::new(r);
    let mut raw = vec![];
    while { raw.clear(); r.read_until(b'\n', &mut raw).unwrap_or(0) > 0 } {
        let l = String::from_utf8_lossy(&raw).trim().to_string();
        if l.is_empty() { continue; }
        let clean = {
            let mut g = s().tunnel.lock().unwrap();
            let c = redact(&l, &g.as_ref().map_or(vec![], |t| vec![t.secret.as_str()]));
            if let Some(t) = g.as_mut() { if is_err && (t.last_error.is_empty() || !VAGUE.iter().any(|v| l.contains(v))) { t.last_error = c.clone(); } }
            c
        };
        parse(&l);
        if l.contains("Using Wintun device") { confirm(); }
        if ["GPST Dead Peer Detection", "Failed to reconnect", "remaining timeout"].iter().any(|x| l.contains(x)) { interrupted(); }
        log(clean);
    }
}

/// Lines that follow the real reason, or say nothing about it.
const VAGUE: [&str; 9] = ["Unknown error", "Cookie was rejected", "certificate verify failed", "SSL negotiation", "Set up tun device failed", "Set up UDP failed", "https://", "WARNING", "encounter problems"];

/// openconnect says "Configured" before the adapter exists. Connected means: its routes and DNS script
/// has finished and Windows really has the VPN address.
fn confirm() {
    let Some(pid) = s().tunnel.lock().unwrap().as_ref().map(|t| t.pid) else { return };
    thread::spawn(move || {
        let t0 = Instant::now();
        let mut seen = false;
        loop {
            thread::sleep(Duration::from_millis(150));
            if !s().tunnel.lock().unwrap().as_ref().is_some_and(|t| t.pid == pid && !t.user_stop) { return; }
            let busy = script_running(pid);
            seen |= busy;
            if seen && !busy { script_log(); }
            let addr = s().status.lock().unwrap().address.clone();
            if !busy && (seen || t0.elapsed() > Duration::from_secs(2)) && has_address(&addr) {
                return update(|t| if t.phase == Phase::Connecting { t.phase = Phase::Connected; t.since = now(); t.failure = None; });
            }
            if t0.elapsed() > Duration::from_secs(25) {
                script_log();
                log("Windows did not take the VPN address, closing the connection");
                if let Some(t) = s().tunnel.lock().unwrap().as_mut() { t.reason = Some("Windows did not accept the VPN's address. The log has the details.".into()); }
                return disconnect(20);
            }
        }
    });
}
/// openconnect lost the gateway and tries again, perhaps before the connection counts as up. It does not say when that worked.
/// The script does, and so does data from the VPN: openconnect passes none on while it is still trying.
fn interrupted() {
    let mut start = false;
    update(|t| if matches!(t.phase, Phase::Connecting | Phase::Connected) && !t.retrying { t.retrying = true; start = true; });
    if start { thread::spawn(|| {
        let (t0, mut last, mut grew) = (Instant::now(), received(), 0);
        while s().status.lock().unwrap().retrying {
            thread::sleep(Duration::from_millis(300));
            script_log();
            let n = received();
            // What was still on its way when the line broke does not count
            if n > last && t0.elapsed() > Duration::from_secs(2) { grew += 1; }
            last = n;
            if grew >= 3 { log("Data is arriving again"); update(|t| t.retrying = false); }
        }
    }); }
}
/// Bytes that came in through the VPN so far
fn received() -> u64 {
    #[cfg(feature = "demo")]
    if std::env::var_os("VPN_CONNECT_FAKE").is_some() { return std::fs::read_to_string(s().dir.join("run").join("rx")).ok().and_then(|t| t.parse().ok()).unwrap_or(0); }
    let mut row = MIB_IF_ROW2::default();
    unsafe { if ConvertInterfaceAliasToLuid(PCWSTR(wide(ADAPTER).as_ptr()), &mut row.InterfaceLuid).is_ok() && GetIfEntry2(&mut row).is_ok() { row.InOctets } else { 0 } }
}
/// Passes on what the routes and DNS script wrote, once.
fn script_log() {
    let f = s().dir.join("run").join("vpnc.log");
    // Moved away first, so nothing written in between is lost. That fails while the script still has it open.
    let mine = f.with_extension("read");
    if std::fs::rename(&f, &mine).is_err() { return; }
    if let Ok(b) = std::fs::read(&mine) { let _ = std::fs::remove_file(&mine); for l in String::from_utf8_lossy(&b).lines().filter(|l| !l.trim().is_empty()) {
        if l.contains("Connection restored") { update(|t| t.retrying = false); }
        log(redact(l.trim(), &[]));
    } }
}
fn script_running(parent: u32) -> bool {
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let (mut more, mut hit) = (Process32FirstW(h, &mut e).is_ok(), false);
        while more && !hit {
            hit = e.th32ParentProcessID == parent && String::from_utf16_lossy(&e.szExeFile).to_lowercase().starts_with("cscript");
            more = Process32NextW(h, &mut e).is_ok();
        }
        let _ = CloseHandle(h);
        hit
    }
}
fn has_address(a: &str) -> bool {
    #[cfg(feature = "demo")]
    if let Some(f) = std::env::var_os("VPN_CONNECT_FAKE") { return f != "no-address"; }
    let Ok(a) = a.parse::<std::net::Ipv4Addr>() else { return false };
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetUnicastIpAddressTable(AF_INET, &mut t).is_err() { return false; }
        let r = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize).iter().any(|r| r.Address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes() == a.octets());
        FreeMibTable(t as _);
        r
    }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

fn parse(l: &str) {
    let has = |x: &str| l.contains(x);
    update(|t| {
        if has("auth-failed") || has("Invalid username or password") || has("Authentication failure") || has("Failed to complete authentication") {
            t.failure.get_or_insert(Failure::Refused);
        } else if has("failed verification") || has("match server's certificate") || (has("--servercert pin-sha256:") && t.step == 0) {
            // Not "Server certificate verify failed": openconnect prints that even when the saved pin then matches
            let pin = l.find("pin-sha256:").map_or(String::new(), |i| l[i..].split_whitespace().next().unwrap_or("").into());
            t.failure = Some(Failure::Certificate(pin));
        }
        if let Some(c) = l.split("with ciphersuite ").nth(1) { t.cipher = tidy_cipher(c); }
        if has("asked us to submit HIP report") { t.hip_requested = true; }
        if t.phase == Phase::Connecting {
            if has("Connected to HTTPS on") { t.step = t.step.max(1); }
            if has("Using Wintun device") || has("VPN Interface Identifiers") || has("Set up tun") { t.step = 2; }
        }
        if has("ESP session established") || has("ESP tunnel connected") { t.transport = "ESP over UDP".into(); }
        if has("using HTTPS instead") || has("using SSL instead") || has("ESP detected dead peer") { t.transport = "HTTPS (TLS)".into(); }
        if let Some(rest) = l.strip_prefix("Configured as ") {
            t.address = rest.split([',', ' ']).next().unwrap_or("").into();
            if has("ESP established") || has("ESP connected") { t.transport = "ESP over UDP".into(); }
            if t.transport.is_empty() { t.transport = if has("SSL connected") { "HTTPS (TLS)" } else { "ESP over UDP" }.into(); }
        }
    });
}

/// "(TLS1.2)-(ECDHE-SECP256R1)-(RSA-SHA256)-(AES-256-GCM)" becomes "TLS1.2, AES-256-GCM"
fn tidy_cipher(c: &str) -> String {
    let p: Vec<_> = c.split(['(', ')']).filter(|x| x.len() > 1).collect();
    match (p.first(), p.iter().rev().find(|x| x.contains("AES") || x.contains("CHACHA"))) { (Some(a), Some(b)) => format!("{a}, {b}"), _ => c.trim().into() }
}

unsafe extern "system" fn swallow(_: u32) -> BOOL { true.into() }

/// Ctrl+C, so openconnect logs out and vpnc-script restores routes and DNS. Kill only if that hangs.
fn disconnect(secs: u64) {
    let pid = { let mut g = s().tunnel.lock().unwrap(); let Some(t) = g.as_mut() else { return }; if t.user_stop { return; } t.user_stop = true; t.pid };
    update(|t| t.phase = Phase::Disconnecting);
    log("Stop sent to openconnect, restoring routes and DNS");
    unsafe {
        let _ = FreeConsole();
        let ok = AttachConsole(pid).is_ok() && { let _ = SetConsoleCtrlHandler(Some(swallow), true); GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0).is_ok() };
        thread::sleep(Duration::from_millis(200));
        let _ = FreeConsole();
        if !ok { log("Could not signal openconnect"); }
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        if s().tunnel.lock().unwrap().as_ref().is_none_or(|t| t.pid != pid) { return; }
        thread::sleep(Duration::from_millis(50));
    }
    log("openconnect did not stop in time and was ended");
    unsafe { if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) { let _ = TerminateProcess(h, 1); let _ = CloseHandle(h); } }
}

fn serve(name: &str) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut first = true;
    loop {
        let p = Arc::new(Pipe::listen(name, first)?);
        first = false;
        if p.accept().is_err() { continue; }
        let id = NEXT.fetch_add(1, SeqCst);
        let st = s().status.lock().unwrap().clone();
        if p.send(&Event::Status(st)).is_err() { continue; }
        s().clients.lock().unwrap().push((id, p.clone()));
        thread::spawn(move || {
            p.each(|r: Request| {
                if let Err(e) = validate(&r) { update(|t| t.failure = Some(Failure::Other(e.into()))); return true; }
                match r {
                    Request::Connect { host, user, secret, kind, pin } => connect(host, user, secret, kind, pin),
                    Request::Disconnect => { thread::spawn(|| disconnect(20)); }
                    Request::Drop => { thread::spawn(|| disconnect(5)); }
                }
                true
            });
            let mut c = s().clients.lock().unwrap();
            c.retain(|c| c.0 != id);
            *s().last_client.lock().unwrap() = Instant::now();
        });
    }
}

/// No app attached: bring the tunnel down after 10 s, stop the service after 60 s.
fn idle_watch(on_idle: impl Fn()) {
    loop {
        thread::sleep(Duration::from_secs(2));
        if s().stopping.load(SeqCst) { return; }
        if !s().clients.lock().unwrap().is_empty() { continue; }
        let quiet = s().last_client.lock().unwrap().elapsed();
        if s().tunnel.lock().unwrap().is_some() { if quiet > Duration::from_secs(10) { disconnect(20); } }
        else if quiet > Duration::from_secs(60) { return on_idle(); }
    }
}

fn init(dir: PathBuf) {
    let _ = S.set(Shared { status: Default::default(), tunnel: Default::default(), clients: Default::default(), last_client: Mutex::new(Instant::now()), dir, stopping: false.into() });
}

static STATUS: OnceLock<isize> = OnceLock::new();
fn report(state: SERVICE_STATUS_CURRENT_STATE) {
    let st = SERVICE_STATUS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state, dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 }, dwWaitHint: 25000, ..Default::default() };
    unsafe { let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(*STATUS.get().unwrap() as _), &st); }
}
fn stop() {
    if s().stopping.swap(true, SeqCst) { return; }
    report(SERVICE_STOP_PENDING);
    disconnect(20);
    report(SERVICE_STOPPED);
}
unsafe extern "system" fn control(c: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    if c == SERVICE_CONTROL_STOP || c == SERVICE_CONTROL_SHUTDOWN { thread::spawn(stop); }
    0
}
unsafe extern "system" fn service_main(_: u32, _: *mut PWSTR) {
    let Ok(h) = RegisterServiceCtrlHandlerExW(PCWSTR(wide(SERVICE_NAME).as_ptr()), Some(control), None) else { return };
    let _ = STATUS.set(h.0 as isize);
    let dir = std::env::current_exe().unwrap().parent().unwrap().join("openconnect");
    // An update cannot remove the files of the app that was still running from them
    for d in [dir.parent().unwrap(), &dir] {
        for f in std::fs::read_dir(d).into_iter().flatten().flatten().map(|f| f.path()) {
            if f.extension().is_some_and(|e| e.to_string_lossy().strip_prefix("old").is_some_and(|n| n.parse::<u8>().is_ok())) { let _ = std::fs::remove_file(f); }
        }
    }
    init(dir);
    report(SERVICE_RUNNING);
    thread::spawn(|| if serve(PIPE_NAME).is_err() { stop() });
    idle_watch(stop);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() == 4 && a[1] == "--console" {
        init(PathBuf::from(&a[3]));
        let name = a[2].clone();
        thread::spawn(move || { if let Err(e) = serve(&name) { eprintln!("pipe: {e}"); std::process::exit(2) } });
        return idle_watch(|| std::process::exit(0));
    }
    let mut n = wide(SERVICE_NAME);
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(n.as_mut_ptr()), lpServiceProc: Some(service_main) }, Default::default()];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.is_err() { std::process::exit(1); }
}

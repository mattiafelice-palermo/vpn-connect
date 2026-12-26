//! Stand-in for openconnect.exe in tests: same output and Ctrl+C behaviour, no network, no admin rights.
use std::{io::Write, sync::atomic::{AtomicBool, Ordering::SeqCst}, thread::sleep, time::Duration};
use windows::{core::BOOL, Win32::System::Console::SetConsoleCtrlHandler};
static STOP: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn h(_: u32) -> BOOL { STOP.store(true, SeqCst); true.into() }
fn say(s: &str) { println!("{s}"); let _ = std::io::stdout().flush(); sleep(Duration::from_millis(150)); }
/// Where the service looks. Not the temporary folder: Windows gives services another one than they ask for.
fn run() -> std::path::PathBuf { std::env::var_os("VPN_CONNECT_RUN").unwrap().into() }
fn main() {
    unsafe { let _ = SetConsoleCtrlHandler(Some(h), true); }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cookie = String::new(); std::io::stdin().read_line(&mut cookie).unwrap();
    say(&format!("ARGS {}", args.join(" | ")));
    say(&format!("cookie seen: {}", cookie.trim()));
    say("POST https://vpn.example.com/ssl-vpn/login.esp");
    if args.iter().any(|a| a == "--user=refused") { eprintln!("Authentication failure: Invalid username or password"); eprintln!("Failed to complete authentication"); std::process::exit(2); }
    say("Connected to HTTPS on vpn.example.com with ciphersuite (TLS1.2)-(ECDHE-SECP256R1)-(RSA-SHA256)-(AES-256-GCM)");
    say("ESP session established with server");
    say(&format!("Configured as {}, with SSL disconnected and ESP established", std::env::var("FAKE_ADDRESS").unwrap_or("10.20.30.40".into())));
    say("Using Wintun device 'VPN Connect', index 42");
    let early = args.iter().any(|a| a == "--user=early");
    if early || args.iter().any(|a| a == "--user=retry") {
        sleep(Duration::from_millis(if early { 300 } else { 5000 }));
        for l in ["GPST Dead Peer Detection detected dead peer!", "Failed to reconnect to host vpn.example.com: timed out", "sleep 10s, remaining timeout 60s"] { eprintln!("{l}"); }
        sleep(Duration::from_secs(4));
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(run().join("vpnc.log")).unwrap();
        let _ = writeln!(f, "Connection restored");
    }
    // The line comes back without a word from the script, only with data
    if args.iter().any(|a| a == "--user=data") {
        let _ = std::fs::write(run().join("rx"), "1000");
        sleep(Duration::from_millis(5000));
        eprintln!("GPST Dead Peer Detection detected dead peer!");
        let _ = std::fs::write(run().join("rx"), "1400");
        sleep(Duration::from_secs(6));
        for i in 0..8 { let _ = std::fs::write(run().join("rx"), format!("{}", 2000 + i * 100)); sleep(Duration::from_millis(400)); }
    }
    // Lost the server and never gets through again by itself. "deaf" does not even react to Ctrl+C.
    let deaf = args.iter().any(|a| a == "--user=deaf");
    if deaf || args.iter().any(|a| a == "--user=stuck" || a == "--user=unlucky") {
        sleep(Duration::from_millis(if args.iter().any(|a| a == "--user=unlucky") { 300 } else { 5000 }));
        for l in ["GPST Dead Peer Detection detected dead peer!", "Failed to reconnect to host vpn.example.com: timed out", "sleep 10s, remaining timeout 60s"] { eprintln!("{l}"); }
    }
    while deaf { sleep(Duration::from_secs(1)); }
    let t = std::time::Instant::now(); while !STOP.load(SeqCst) { sleep(Duration::from_millis(20)); if args.iter().any(|a| a == "--user=dropped") && t.elapsed().as_millis() > 3000 { eprintln!("Session terminated by server"); std::process::exit(1); } }
    if args.iter().any(|a| a == "--user=slow") { sleep(Duration::from_secs(5)); }
    say("Logout successful."); say("User cancelled (SIGINT/SIGTERM); exiting.");
}

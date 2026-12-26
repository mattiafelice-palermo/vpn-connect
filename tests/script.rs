//! The routes and DNS script must report where the service reads, not in the temporary folder:
//! for services Windows picks that folder itself. Otherwise the app never learns that the line is back.
use std::{fs, path::Path, process::Command};

#[test]
fn script_reports_where_the_service_reads() {
    let base = std::env::temp_dir().join(format!("vpn-connect-script-{}", std::process::id()));
    let (run, other) = (base.join("run"), base.join("other"));
    for d in [&run, &other] { fs::create_dir_all(d).unwrap(); }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("payload").join("openconnect").join("route-guard.js");
    // "reconnect" changes nothing on the computer
    let out = Command::new("cscript.exe").arg("//nologo").arg(&script)
        .env("reason", "reconnect").env("LOG2FILE", "1").env("TMP", &other).env("TEMP", &other).env("VPN_CONNECT_RUN", &run)
        .output().unwrap();
    let text = fs::read_to_string(run.join("vpnc.log")).unwrap_or_default();
    let stray = other.join("vpnc.log").exists();
    let _ = fs::remove_dir_all(&base);
    assert!(text.contains("Connection restored"), "{text:?} {out:?}");
    assert!(!stray, "something was written to the temporary folder");
    assert!(out.status.success(), "{out:?}");
}

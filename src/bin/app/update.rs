//! Updates from this project's GitHub releases. Looks once a day, installs only when asked.
use crate::{config, http, post, Msg};
use std::{io::Write, os::windows::fs::OpenOptionsExt, path::Path};
use vpn_core::wide;
use windows::{core::*, Win32::{Foundation::*, Security::Cryptography::*, System::{Com::*, Threading::*}, UI::{Shell::*, WindowsAndMessaging::*}}};

const REPO: &str = "mattiafelice-palermo/vpn-connect";
const FILE: &str = "VPN-Connect-Setup.exe";
const AGENT: &str = concat!("vpn-connect/", env!("CARGO_PKG_VERSION"));
type Res<T> = std::result::Result<T, String>;

#[derive(Clone, PartialEq, Debug)]
pub struct Release { pub version: String, url: String, sha256: String }

/// What the Settings page shows.
#[derive(Clone, PartialEq, Debug)]
pub enum State { Unknown, Checking, Latest, Available(Release), Downloading(String, f32), Approve, Installing, Updated, Failed(String) }

#[cfg(not(feature = "demo"))]
fn env(_: &str) -> Option<String> { None }
#[cfg(feature = "demo")]
fn env(k: &str) -> Option<String> { std::env::var(k).ok() }

#[cfg(feature = "demo")]
pub fn sample() -> State { State::Available(Release { version: "0.4.0".into(), url: String::new(), sha256: String::new() }) }

pub fn version() -> String { env("VPN_CONNECT_VERSION").unwrap_or(env!("CARGO_PKG_VERSION").into()) }
fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let r = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(r)
}

/// None when the newest release is not newer than this app.
fn parse(json: &[u8], current: &str) -> Res<Option<Release>> {
    let bad = || "GitHub sent an answer this version does not understand.".to_string();
    let j: serde_json::Value = serde_json::from_slice(json).map_err(|_| bad())?;
    let tag = j["tag_name"].as_str().ok_or_else(bad)?;
    if numbers(tag).ok_or_else(bad)? <= numbers(current).ok_or_else(bad)? { return Ok(None); }
    let a = j["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == FILE)).ok_or("The new release has no installer yet. Try again later.")?;
    let (url, sha) = (a["browser_download_url"].as_str().ok_or_else(bad)?, a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or_else(bad)?);
    let home = env("VPN_CONNECT_UPDATE_HOME").unwrap_or(format!("https://github.com/{REPO}/releases/download/"));
    if !url.starts_with(&home) || sha.len() != 64 { return Err(bad()); }
    Ok(Some(Release { version: tag.trim_start_matches('v').into(), url: url.into(), sha256: sha.to_lowercase() }))
}

pub fn check(asked: bool) {
    std::thread::spawn(move || {
        let url = env("VPN_CONNECT_UPDATE_API").unwrap_or(format!("https://api.github.com/repos/{REPO}/releases/latest"));
        let r = match http::request(&url, None, AGENT, env("VPN_CONNECT_UPDATE_PIN").as_deref(), 2 << 20) {
            Ok((200, b)) => parse(&b, &version()),
            Ok((404, _)) => Ok(None),
            Ok((403 | 429, _)) => Err("GitHub is limiting requests from this network. Try again in an hour.".into()),
            Ok((c, _)) => Err(format!("GitHub answered with error {c}.")),
            Err(e) => Err(e.text()),
        };
        post(Msg::Checked(asked, r));
    });
}

fn sha256(b: &[u8]) -> String {
    let mut h = [0u8; 32];
    unsafe { let _ = BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut h); }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// Downloads, compares the checksum, then runs the installer without a window of its own. Windows asks permission.
/// The app stays open meanwhile and hands over to the new version at the end.
pub fn install(r: Release, owner: isize) {
    std::thread::spawn(move || {
        let go = || -> Res<bool> {
            let (code, b) = {
                let told = std::cell::Cell::new(0);
                http::request_with(&r.url, None, AGENT, env("VPN_CONNECT_UPDATE_PIN").as_deref(), 100 << 20, |n, of| {
                    let p = if of > 0 { n * 100 / of } else { 0 };
                    if p > told.get() { told.set(p); post(Msg::Got(p as f32 / 100.0)); }
                })
            }.map_err(|e| e.text())?;
            if code != 200 { return Err(format!("The download failed with error {code}.")); }
            if sha256(&b) != r.sha256 { return Err("The download did not match its checksum, so it was deleted.".into()); }
            let dir = config::dir().join("update");
            let file = dir.join(FILE);
            let io = |e: std::io::Error| format!("The update could not be saved: {e}");
            std::fs::create_dir_all(&dir).map_err(io)?;
            std::fs::File::create(&file).and_then(|mut f| f.write_all(&b)).map_err(io)?;
            // Held open without write sharing, then read back: what was checked is what runs
            let mut held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&file).map_err(io)?;
            let mut again = vec![];
            std::io::Read::read_to_end(&mut held, &mut again).map_err(io)?;
            if sha256(&again) != r.sha256 { return Err("The saved update was changed by another program, so it was not run.".into()); }
            post(Msg::Approve);
            run(&file, owner)
        };
        let r = go();
        post(Msg::Updated(r));
    });
}

/// Waits until the installer is done. False when the Windows prompt was declined.
fn run(file: &Path, owner: isize) -> Res<bool> {
    let mut args = format!("--update --inapp={}", std::process::id());
    if let Some(v) = env("VPN_CONNECT_UPDATE_RUN") {
        match v.as_str() {
            "yes" => { post(Msg::Installing); loop { std::thread::park(); } }
            "no" => return Ok(false),
            // A test folder instead of the real one, without administrator rights
            d => args += &format!(" --files \"{d}\""),
        }
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let (f, p) = (wide(&file.display().to_string()), wide(&args));
        let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS, hwnd: HWND(owner as _), lpFile: PCWSTR(f.as_ptr()), lpParameters: PCWSTR(p.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        let r = ShellExecuteExW(&mut i);
        CoUninitialize();
        match r {
            Ok(()) => { post(Msg::Installing); finished(i.hProcess) }
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(false),
            Err(e) => Err(format!("The installer could not start: {}", e.message())),
        }
    }
}

fn finished(p: HANDLE) -> Res<bool> {
    unsafe {
        let mut code = 1;
        let done = WaitForSingleObject(p, 180_000) == WAIT_OBJECT_0 && GetExitCodeProcess(p, &mut code).is_ok();
        let _ = CloseHandle(p);
        if !done { return Err("Setup is taking too long. Restart Windows and try again.".into()); }
        match code {
            0 => Ok(true),
            2 => Err("Setup is already running.".into()),
            _ => Err(std::fs::read_to_string(Path::new(&config::exe()).with_file_name("update-error.txt")).unwrap_or("Setup could not finish.".into())),
        }
    }
}

/// Removes the installer of an update that has finished.
pub fn tidy() { let _ = std::fs::remove_dir_all(config::dir().join("update")); }

#[cfg(test)]
mod tests {
    use super::*;
    fn json(tag: &str, name: &str, url: &str, digest: &str) -> Vec<u8> { format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"{name}","browser_download_url":"{url}","digest":"{digest}"}}]}}"#).into_bytes() }
    #[test]
    fn releases() {
        let (url, d) = (format!("https://github.com/{REPO}/releases/download/v0.10.0/{FILE}"), format!("sha256:{}", "A".repeat(64)));
        assert_eq!(parse(&json("v0.10.0", FILE, &url, &d), "0.9.9").unwrap().unwrap().version, "0.10.0");
        for old in ["0.10.0", "0.10.1", "1.0.0"] { assert_eq!(parse(&json("v0.10.0", FILE, &url, &d), old), Ok(None)); }
        assert!(parse(&json("v0.10.0", FILE, "https://github.com/someone/else/releases/download/x.exe", &d), "0.1.0").is_err());
        assert!(parse(&json("v0.10.0", FILE, &url, ""), "0.1.0").is_err());
        assert!(parse(&json("v0.10.0", "other.zip", &url, &d), "0.1.0").is_err());
        assert!(parse(&json("latest", FILE, &url, &d), "0.1.0").is_err());
        assert!(parse(b"<html>", "0.1.0").is_err());
    }
    #[test]
    fn checksum() { assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"); }
}

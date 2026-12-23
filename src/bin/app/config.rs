use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use vpn_core::wide;
use windows::{core::*, Win32::System::Registry::*};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Path { #[default] Auto, Gateway, Portal }

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Server { pub host: String, pub path: Path, pub pin: String }

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config { pub servers: Vec<Server>, pub selected: usize, pub keep: bool, pub boot: bool, pub known: bool, pub updates: bool, pub checked: u64 }
impl Default for Config {
    fn default() -> Self {
        Config { servers: vec![], selected: 0, keep: true, boot: false, known: false, updates: true, checked: 0 }
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("VPN_CONNECT_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("VPN Connect"))
}
pub fn browser_dir() -> PathBuf { dir().join("browser") }
pub fn logo_file(host: &str) -> PathBuf { dir().join("logos").join(host.replace(':', "_").to_lowercase()) }

impl Config {
    pub fn load() -> Config {
        let mut c: Config = std::fs::read(dir().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        c.servers.retain(|s| vpn_core::proto::valid_host(&s.host));
        c.selected = c.selected.min(c.servers.len().saturating_sub(1));
        c
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(dir());
        let tmp = dir().join("config.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap()).is_ok() { let _ = std::fs::rename(tmp, dir().join("config.json")); }
    }
    /// The chosen server, or an empty one before the first is added.
    pub fn server(&self) -> &Server {
        static NONE: Server = Server { host: String::new(), path: Path::Auto, pin: String::new() };
        self.servers.get(self.selected).unwrap_or(&NONE)
    }
}

fn set(key: &str, name: &str, value: &str) -> bool {
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(wide(key).as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None).is_err() { return false; }
        let v = wide(value);
        let r = RegSetValueExW(k, PCWSTR(wide(name).as_ptr()), None, REG_SZ, Some(std::slice::from_raw_parts(v.as_ptr() as _, v.len() * 2)));
        let _ = RegCloseKey(k);
        r.is_ok()
    }
}
fn get(key: &str) -> Option<String> {
    unsafe {
        let (mut b, mut n) = ([0u16; 1024], 2048u32);
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(wide(key).as_ptr()), None, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
    }
}
fn exe() -> String { std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default() }

pub fn set_boot(on: bool) {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if on { set(RUN, "VPN Connect", &format!("\"{}\" --tray", exe())); }
    else { unsafe { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(wide(RUN).as_ptr()), w!("VPN Connect")); } }
}

/// The callback link type is claimed only while a browser sign-in is open, then released,
/// so an installed GlobalProtect client keeps working.
const CB: &str = r"Software\Classes\globalprotectcallback";
pub fn claim_links() -> bool {
    let cmd = format!("{CB}\\shell\\open\\command");
    if get(&cmd).is_some_and(|v| !v.contains("vpn-connect.exe")) { return false; }
    set(CB, "", "URL:VPN Connect sign-in") && set(CB, "URL Protocol", "") && set(&cmd, "", &format!("\"{}\" \"%1\"", exe()))
}
pub fn release_links() {
    if get(&format!("{CB}\\shell\\open\\command")).is_some_and(|v| v.contains("vpn-connect.exe")) {
        unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(CB).as_ptr())); }
    }
}

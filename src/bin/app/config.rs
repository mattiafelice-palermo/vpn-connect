use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use vpn_core::wide;
use windows::{core::*, Win32::System::Registry::*};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Path { #[default] Auto, Gateway, Portal }

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Server { pub host: String, pub path: Path, pub pin: String, pub accounts: Vec<Account>, pub account: usize }

/// A Microsoft sign-in with its own browser folder. Number 0 is shared by all servers.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Account { pub id: u32, pub user: String, pub known: bool }
impl Server {
    pub fn new(host: String) -> Server { Server { host, accounts: vec![Account::default()], ..Default::default() } }
    pub fn id(&self) -> u32 { self.accounts.get(self.account).map_or(0, |a| a.id) }
}
impl Account {
    pub fn name(&self) -> &str { if !self.user.is_empty() { &self.user } else if self.id == 0 { "Default account" } else { "New account" } }
}

/// How long to keep reconnecting
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Limit { #[default] Always, Minutes, Attempts }

/// What closing the window does
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Close { #[default] Ask, Tray, Quit }

/// A keyboard shortcut: Alt 1, Ctrl 2, Shift 4 and Windows 8 added up, and the key's number in Windows
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default, Debug)]
#[serde(default)]
pub struct Key { pub with: u32, pub key: u32 }

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config { pub servers: Vec<Server>, pub selected: usize, pub keep: bool, pub boot: bool, pub known: bool, pub updates: bool, pub checked: u64, pub auto: bool, pub retry: bool, pub silent: bool, pub offered: String, pub limit: Limit, pub minutes: u32, pub attempts: u32, pub snooze: u64, pub notify: bool, pub close: Close, pub ask: bool, pub shortcuts: bool, pub keys: [Key; 3] }
impl Default for Config {
    fn default() -> Self {
        Config { servers: vec![], selected: 0, keep: true, boot: false, known: false, updates: true, checked: 0, auto: false, retry: true, silent: false, offered: String::new(), limit: Limit::Always, minutes: 30, attempts: 10, snooze: 0, notify: true, close: Close::Ask, ask: true, shortcuts: false, keys: [0x78, 0x79, 0x7A].map(|key| Key { with: 3, key }) }
    }
}

pub fn dir() -> PathBuf {
    std::env::var_os("VPN_CONNECT_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("VPN Connect"))
}
pub fn browser_dir(id: u32) -> PathBuf { if id == 0 { dir().join("browser") } else { dir().join("accounts").join(id.to_string()) } }
pub fn logo_file(host: &str) -> PathBuf { dir().join("logos").join(host.replace(':', "_").to_lowercase()) }

impl Config {
    pub fn load() -> Config {
        let mut c: Config = std::fs::read(dir().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        c.servers.retain(|s| vpn_core::proto::valid_host(&s.host));
        for s in &mut c.servers {
            if s.accounts.is_empty() { s.accounts.push(Account::default()); }
            s.account = s.account.min(s.accounts.len() - 1);
        }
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
        static NONE: Server = Server { host: String::new(), path: Path::Auto, pin: String::new(), accounts: vec![], account: 0 };
        self.servers.get(self.selected).unwrap_or(&NONE)
    }
    /// Accounts with a saved sign-in.
    pub fn saved(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.servers.iter().flat_map(|s| &s.accounts).filter(|a| a.known).map(|a| a.id).collect();
        if self.known { v.push(0); }
        v
    }
    pub fn set_known(&mut self, id: u32, on: bool) {
        if id == 0 { self.known = on; } else { for a in self.servers.iter_mut().flat_map(|s| &mut s.accounts).filter(|a| a.id == id) { a.known = on; } }
    }
    pub fn new_id(&self) -> u32 {
        let top = self.servers.iter().flat_map(|s| &s.accounts).map(|a| a.id).max().unwrap_or(0);
        (top + 1..).find(|i| !browser_dir(*i).exists()).unwrap()
    }
}

pub fn set(key: &str, name: &str, value: &str) -> bool {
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
/// Asked for once at the start, because an update renames the file of the running program.
pub fn exe() -> String {
    static EXE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()).clone()
}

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

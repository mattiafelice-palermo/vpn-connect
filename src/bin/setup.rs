//! Installer and uninstaller in one. Copies the files, registers the background service, adds a Start menu entry.
#![windows_subsystem = "windows"]
use std::{ffi::c_void, fs, path::{Path, PathBuf}, thread::sleep, time::Duration};
use vpn_core::{wide, SERVICE_NAME};
use windows::{core::*, Win32::{Foundation::*, Security::{Authorization::*, *}, System::{Com::*, Diagnostics::ToolHelp::*, Registry::*, Services::*, Threading::*}, UI::{Shell::*, WindowsAndMessaging::*}}};
include!(concat!(env!("OUT_DIR"), "/files.rs"));

const NAME: &str = "VPN Connect";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\VPN Connect";
/// Same rights as any service, plus: the person at the PC may start it. Only administrators may change or stop it.
const SDDL: PCWSTR = w!("D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLOCRRC;;;IU)");
type Res<T = ()> = std::result::Result<T, String>;

trait Ctx<T> { fn ctx(self, what: &str) -> Res<T>; }
impl<T> Ctx<T> for Result<T> { fn ctx(self, what: &str) -> Res<T> { self.map_err(|e| format!("{what}: {}", e.message())) } }
impl<T> Ctx<T> for std::io::Result<T> { fn ctx(self, what: &str) -> Res<T> { self.map_err(|e| format!("{what}: {e}")) } }

fn ask(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    unsafe { matches!(MessageBoxW(None, PCWSTR(wide(text).as_ptr()), w!("VPN Connect setup"), style | MB_SETFOREGROUND), IDOK | IDYES) }
}
fn known(id: &GUID) -> PathBuf {
    unsafe { let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).expect("known folder"); let s = p.to_string().unwrap(); CoTaskMemFree(Some(p.0 as _)); s.into() }
}
fn target() -> PathBuf { known(&FOLDERID_ProgramFiles).join(NAME) }
fn shortcut() -> PathBuf { known(&FOLDERID_CommonPrograms).join("VPN Connect.lnk") }

/// Asks a running app to disconnect and quit, then waits for it. Ends it only if it does not answer.
fn close_app(dir: &Path) {
    unsafe {
        if let Ok(h) = FindWindowW(w!("VpnConnectWindow"), None) { let _ = PostMessageW(Some(h), WM_APP + 3, WPARAM(0), LPARAM(0)); }
        let exe = dir.join("vpn-connect.exe");
        for i in 0..150 {
            let pids = running(&exe);
            if pids.is_empty() { return; }
            if i == 149 { for p in pids { if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, p) { let _ = TerminateProcess(h, 1); let _ = CloseHandle(h); } } }
            sleep(Duration::from_millis(200));
        }
    }
}
/// Processes started from exactly this file.
unsafe fn running(exe: &Path) -> Vec<u32> {
    let mut out = vec![];
    let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
    let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut more = Process32FirstW(s, &mut e).is_ok();
    while more {
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
            let (mut b, mut n) = ([0u16; 1024], 1024u32);
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() && String::from_utf16_lossy(&b[..n as usize]).eq_ignore_ascii_case(&exe.display().to_string()) { out.push(e.th32ProcessID); }
            let _ = CloseHandle(h);
        }
        more = Process32NextW(s, &mut e).is_ok();
    }
    let _ = CloseHandle(s);
    out
}

struct Sc(SC_HANDLE);
impl Drop for Sc { fn drop(&mut self) { unsafe { let _ = CloseServiceHandle(self.0); } } }
/// Stops the service, which first ends the tunnel and restores routes and DNS.
unsafe fn stop_service(s: &Sc) -> Res {
    let mut st = SERVICE_STATUS::default();
    let _ = ControlService(s.0, SERVICE_CONTROL_STOP, &mut st);
    for _ in 0..200 {
        QueryServiceStatus(s.0, &mut st).ctx("The background service could not be checked")?;
        if st.dwCurrentState == SERVICE_STOPPED { return Ok(()); }
        sleep(Duration::from_millis(150));
    }
    Err("The background service did not stop. Restart Windows and try again.".into())
}
unsafe fn service(dir: &Path) -> Res {
    let m = Sc(OpenSCManagerW(None, None, SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE).ctx("Windows services could not be opened")?);
    let name = wide(SERVICE_NAME);
    let path = wide(&format!("\"{}\"", dir.join("vpn-connect-service.exe").display()));
    let s = match OpenServiceW(m.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) {
        Ok(s) => { ChangeServiceConfigW(s, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, PCWSTR(path.as_ptr()), None, None, None, None, None, w!("VPN Connect")).ctx("The background service could not be updated")?; Sc(s) }
        Err(_) => Sc(CreateServiceW(m.0, PCWSTR(name.as_ptr()), w!("VPN Connect"), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_DEMAND_START, SERVICE_ERROR_NORMAL, PCWSTR(path.as_ptr()), None, None, None, None, None).ctx("The background service could not be added")?),
    };
    let mut text = wide("Runs openconnect for the VPN Connect app. Starts when you connect and stops by itself.");
    let d = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(text.as_mut_ptr()) };
    let _ = ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, Some(&d as *const _ as *const c_void));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    ConvertStringSecurityDescriptorToSecurityDescriptorW(SDDL, SDDL_REVISION_1, &mut sd, None).ctx("The service rights could not be read")?;
    let r = SetServiceObjectSecurity(s.0, DACL_SECURITY_INFORMATION, sd).ctx("The service rights could not be set");
    let _ = LocalFree(Some(HLOCAL(sd.0)));
    r
}
unsafe fn open_service() -> Option<Sc> {
    let m = Sc(OpenSCManagerW(None, None, SC_MANAGER_CONNECT).ok()?);
    OpenServiceW(m.0, PCWSTR(wide(SERVICE_NAME).as_ptr()), SERVICE_ALL_ACCESS).ok().map(Sc)
}

unsafe fn link(dir: &Path) -> Result<()> {
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    l.SetPath(PCWSTR(wide(&dir.join("vpn-connect.exe").display().to_string()).as_ptr()))?;
    l.SetWorkingDirectory(PCWSTR(wide(&dir.display().to_string()).as_ptr()))?;
    l.SetDescription(w!("Connect to a GlobalProtect VPN"))?;
    l.cast::<IPersistFile>()?.Save(PCWSTR(wide(&shortcut().display().to_string()).as_ptr()), true)
}
unsafe fn register(dir: &Path) -> Result<()> {
    let mut k = HKEY::default();
    RegCreateKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wide(UNINSTALL).as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut k, None).ok()?;
    let exe = dir.join("uninstall.exe").display().to_string();
    for (n, v) in [("DisplayName", NAME.to_string()), ("DisplayVersion", env!("CARGO_PKG_VERSION").into()), ("DisplayIcon", dir.join("vpn-connect.exe").display().to_string()), ("InstallLocation", dir.display().to_string()), ("Publisher", "Open source (GPL-3.0)".into()), ("UninstallString", format!("\"{exe}\" --uninstall"))] {
        let v = wide(&v);
        RegSetValueExW(k, PCWSTR(wide(n).as_ptr()), None, REG_SZ, Some(std::slice::from_raw_parts(v.as_ptr() as _, v.len() * 2))).ok()?;
    }
    let kb = (FILES.iter().map(|f| f.1.len()).sum::<usize>() / 1024) as u32;
    for (n, v) in [("EstimatedSize", kb), ("NoModify", 1), ("NoRepair", 1)] { RegSetValueExW(k, PCWSTR(wide(n).as_ptr()), None, REG_DWORD, Some(&v.to_le_bytes())).ok()?; }
    RegCloseKey(k).ok()
}

fn copy_files(dir: &Path) -> Res {
    for (name, data) in FILES {
        let to = dir.join(name);
        fs::create_dir_all(to.parent().unwrap()).ctx("The program folder could not be created")?;
        fs::write(&to, data).ctx(&format!("{name} could not be written"))?;
    }
    fs::copy(std::env::current_exe().unwrap(), dir.join("uninstall.exe")).ctx("The uninstaller could not be written")?;
    Ok(())
}
fn install(dir: &Path) -> Res {
    if FILES.is_empty() { return Err("This setup file was built without its contents. Use build.ps1.".into()); }
    close_app(dir);
    unsafe {
        if let Some(s) = open_service() { stop_service(&s)?; }
        copy_files(dir)?;
        service(dir)?;
        link(dir).ctx("The Start menu entry could not be added")?;
        register(dir).ctx("The uninstall entry could not be added")
    }
}
fn uninstall(dir: &Path) -> Res {
    close_app(dir);
    unsafe {
        if let Some(s) = open_service() { stop_service(&s)?; DeleteService(s.0).ctx("The background service could not be removed")?; }
        let _ = fs::remove_file(shortcut());
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(wide(UNINSTALL).as_ptr()));
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!("VPN Connect"));
    }
    // Only files this installer put there, then folders that are empty
    let _ = fs::remove_file(dir.join(r"openconnect\run\vpnc.log"));
    let _ = fs::remove_dir(dir.join(r"openconnect\run"));
    let mut dirs: Vec<PathBuf> = FILES.iter().filter_map(|(n, _)| { let p = dir.join(n); let _ = fs::remove_file(&p); p.parent().map(Into::into) }).filter(|p: &PathBuf| p != dir).collect();
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    dirs.dedup();
    for d in dirs { let _ = fs::remove_dir(d); }
    Ok(())
}
fn forget_user() {
    let d = known(&FOLDERID_LocalAppData).join(NAME);
    for f in ["config.json", "config.tmp"] { let _ = fs::remove_file(d.join(f)); }
    for f in ["browser", "logos", "update"] { let _ = fs::remove_dir_all(d.join(f)); }
    let _ = fs::remove_dir(d);
}
/// A running program cannot delete itself, so Windows' command line does it a moment later.
fn remove_self(dir: &Path) {
    use std::os::windows::process::CommandExt;
    let cmd = known(&FOLDERID_System).join("cmd.exe");
    let _ = std::process::Command::new(cmd).raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & del \"{0}\\uninstall.exe\" & rmdir \"{0}\"", dir.display())).current_dir(known(&FOLDERID_System)).creation_flags(CREATE_NO_WINDOW.0).spawn();
}
/// Starts the app as the normal user, not with this installer's administrator rights.
fn launch(dir: &Path) {
    let _ = std::process::Command::new(known(&FOLDERID_Windows).join("explorer.exe")).arg(dir.join("vpn-connect.exe")).spawn();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let quiet = has("--quiet");
    // Started by the app itself, where the person already chose to update
    let update = has("--update");
    unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
    // Checks the file part without administrator rights
    #[cfg(feature = "demo")]
    if let Some(d) = args.iter().position(|a| a == "--files").and_then(|i| args.get(i + 1)) {
        let d = Path::new(d);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(SDDL, SDDL_REVISION_1, &mut sd, None).expect("SDDL"); }
        std::process::exit(if copy_files(d).is_ok() { 0 } else { 1 });
    }
    let dir = target();
    let r = if has("--uninstall") {
        if !quiet && !ask("Remove VPN Connect from this PC?\n\nAn active connection is ended first.", MB_YESNO | MB_ICONQUESTION) { return; }
        uninstall(&dir).map(|_| {
            if !quiet && ask("VPN Connect was removed.\n\nAlso delete your saved servers and saved Microsoft sign-in?", MB_YESNO | MB_ICONQUESTION) { forget_user(); }
            remove_self(&dir);
        })
    } else {
        if !quiet && !update && !ask(&format!("Install VPN Connect {} in\n{}?\n\nThis adds the app, a background service that runs openconnect, and a Start menu entry.", env!("CARGO_PKG_VERSION"), dir.display()), MB_OKCANCEL | MB_ICONINFORMATION) { return; }
        install(&dir).map(|_| if !quiet { launch(&dir) })
    };
    if let Err(e) = r {
        if !quiet { ask(&format!("Setup could not finish.\n\n{e}"), MB_OK | MB_ICONERROR); }
        std::process::exit(1);
    }
}

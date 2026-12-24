//! Installer and uninstaller in one. Copies the files, registers the background service, adds a Start menu entry.
#![windows_subsystem = "windows"]
use std::{ffi::c_void, fs, path::{Path, PathBuf}, sync::Mutex, thread::sleep, time::{Duration, Instant}};
use vpn_core::{wide, SERVICE_NAME};
use windows::{core::*, Win32::{Foundation::*, Security::{Authorization::*, *}, Storage::FileSystem::*, System::{Com::*, Diagnostics::ToolHelp::*, Registry::*, Services::*, Threading::*}, UI::{Controls::*, Shell::*, WindowsAndMessaging::*}}};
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
    unsafe { matches!(MessageBoxW(None, PCWSTR(wide(text).as_ptr()), w!("VPN Connect setup"), style | MB_SETFOREGROUND), IDOK | IDYES | IDRETRY) }
}
fn known(id: &GUID) -> PathBuf {
    unsafe { let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).expect("known folder"); let s = p.to_string().unwrap(); CoTaskMemFree(Some(p.0 as _)); s.into() }
}
fn target() -> PathBuf { known(&FOLDERID_ProgramFiles).join(NAME) }
fn shortcut() -> PathBuf { known(&FOLDERID_CommonPrograms).join("VPN Connect.lnk") }

/// Asks a running app to disconnect and quit, then waits for it. Ends it only if it does not answer.
fn close_app(dir: &Path, keep: u32) {
    let exe = dir.join("vpn-connect.exe");
    let pids: Vec<u32> = running(|p| same(p, &exe)).into_iter().filter(|p| *p != keep).collect();
    if pids.is_empty() { return; }
    step("Closing VPN Connect and ending its connection");
    // It gives its own disconnect up to 25 seconds. A copy without a window here, such as one of another
    // person signed in to this PC, cannot be asked.
    let asked = ask_to_quit(&pids);
    finish(|p| same(p, &exe), if asked { 30 } else { 5 }, keep);
}
fn ask_to_quit(pids: &[u32]) -> bool {
    let w = windows_of(pids);
    w.iter().filter(|h| unsafe { PostMessageW(Some(**h), WM_APP + 3, WPARAM(0), LPARAM(0)) }.is_ok()).count() > 0
}
/// 0 comes from a version that does not know the question, or an app that is not ready yet.
fn resume(h: HWND, now: bool) -> usize {
    let mut r = 0;
    unsafe { SendMessageTimeoutW(h, WM_APP + 4, WPARAM(now as usize), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut r)); }
    r
}
/// Whether the VPN is on or being connected, so that it can come back after the update.
fn wanted(dir: &Path) -> bool {
    let pids = running(|p| same(p, &dir.join("vpn-connect.exe")));
    match windows_of(&pids).first().map(|h| resume(*h, false)) {
        Some(1) => true,
        Some(2) => false,
        _ => !pids.is_empty() && !running(|p| same(p, &dir.join(r"openconnect\openconnect.exe"))).is_empty(),
    }
}
/// Waits for the reopened app and lets it connect.
fn reconnect(dir: &Path) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if windows_of(&running(|p| same(p, &dir.join("vpn-connect.exe")))).iter().any(|h| resume(*h, true) == 1) { return; }
        sleep(Duration::from_millis(200));
    }
}
fn windows_of(pids: &[u32]) -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let (pids, found) = &mut *(l.0 as *mut (&[u32], Vec<HWND>));
        let (mut pid, mut name) = (0, [0u16; 32]);
        GetWindowThreadProcessId(h, Some(&mut pid));
        let n = GetClassNameW(h, &mut name) as usize;
        if pids.contains(&pid) && String::from_utf16_lossy(&name[..n]).starts_with("VpnConnectWindow") { found.push(h); }
        true.into()
    }
    let mut state = (pids, vec![]);
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut state as *mut _ as isize)); }
    state.1
}
fn same(a: &Path, b: &Path) -> bool { a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) }
/// Any program of this folder except this one, which is there itself when it uninstalls.
fn ours(p: &Path, dir: &Path) -> bool {
    p.to_string_lossy().to_lowercase().starts_with(&format!("{}\\", dir.display()).to_lowercase()) && !std::env::current_exe().is_ok_and(|me| same(p, &me))
}
/// Waits until these programs have exited, and ends those that have not after `secs`.
fn finish(which: impl Fn(&Path) -> bool, secs: u64, keep: u32) {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        let left: Vec<u32> = running(&which).into_iter().filter(|p| *p != keep).collect();
        if left.is_empty() { return; }
        if Instant::now() > end {
            for p in left { unsafe { if let Ok(h) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, p) { let _ = TerminateProcess(h, 1); WaitForSingleObject(h, 5000); let _ = CloseHandle(h); } } }
            return;
        }
        sleep(Duration::from_millis(100));
    }
}
fn running(which: impl Fn(&Path) -> bool) -> Vec<u32> {
    let mut out = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more {
            if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let (mut b, mut n) = ([0u16; 1024], 1024u32);
                if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() && which(Path::new(&String::from_utf16_lossy(&b[..n as usize]))) { out.push(e.th32ProcessID); }
                let _ = CloseHandle(h);
            }
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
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
    l.cast::<IPersistFile>()?.Save(PCWSTR(wide(&shortcut().display().to_string()).as_ptr()), true)?;
    SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); // a new icon shows at once, not the remembered one
    Ok(())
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

/// Puts all files in place or none: everything is written next to the old files first, then swapped by renaming,
/// which Windows allows even for a program that is still running. A failure puts the old files back.
fn copy_files(dir: &Path) -> Res {
    step("Copying files");
    let side = |p: &Path, end: &str| PathBuf::from(format!("{}.{end}", p.display()));
    let me = fs::read(std::env::current_exe().unwrap()).ctx("The uninstaller could not be read")?;
    let all: Vec<(PathBuf, &[u8])> = FILES.iter().map(|(n, d)| (dir.join(n), *d)).chain([(dir.join("uninstall.exe"), &me[..])]).collect();
    let mut swapped: Vec<(&PathBuf, Option<PathBuf>)> = vec![];
    let r = (|| -> Res {
        for (to, data) in &all {
            fs::create_dir_all(to.parent().unwrap()).ctx("The program folder could not be created")?;
            fs::write(side(to, "new"), data).ctx(&format!("{} could not be written", to.display()))?;
        }
        for (to, _) in &all {
            let mut old = None;
            if to.exists() {
                // One left by an earlier update may still be in use
                let free = (0..20).map(|i| side(to, &format!("old{i}"))).find(|p| fs::remove_file(p).is_ok() || !p.exists()).ok_or("Old files could not be removed. Restart Windows and try again.")?;
                patient(|| fs::rename(to, &free)).map_err(|_| format!("{} is in use by another program. Restart Windows and try again.", to.file_name().unwrap().to_string_lossy()))?;
                old = Some(free);
            }
            swapped.push((to, old));
            patient(|| fs::rename(side(to, "new"), to)).ctx(&format!("{} could not be written", to.display()))?;
        }
        Ok(())
    })();
    if r.is_err() {
        for (to, old) in swapped.iter().rev() { let _ = fs::remove_file(to); if let Some(o) = old { let _ = patient(|| fs::rename(o, to)); } }
        for (to, _) in &all { let _ = fs::remove_file(side(to, "new")); }
        return r;
    }
    for o in swapped.iter().filter_map(|(_, o)| o.as_ref()) {
        if fs::remove_file(o).is_err() { unsafe { let _ = MoveFileExW(PCWSTR(wide(&o.display().to_string()).as_ptr()), None, MOVEFILE_DELAY_UNTIL_REBOOT); } }
    }
    Ok(())
}
/// Virus scanners hold new files for a moment, so a refusal is tried again for a few seconds.
fn patient(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..40 { if f().is_ok() { return Ok(()); } sleep(Duration::from_millis(150)); }
    f()
}
/// Ends everything that runs from the folder, in the order that lets the connection close cleanly.
/// `keep` is the app that runs this update. It stays open and starts the new version itself; its file is only renamed.
fn close_all(dir: &Path, keep: u32) -> Res {
    close_app(dir, keep);
    step("Stopping the background service");
    unsafe { if let Some(s) = open_service() { stop_service(&s)?; } }
    // Windows calls a service stopped slightly before its program has exited
    finish(|p| ours(p, dir), 10, keep);
    Ok(())
}
fn install(dir: &Path, keep: u32) -> Res {
    if FILES.is_empty() { return Err("This setup file was built without its contents. Use build.ps1.".into()); }
    close_all(dir, keep)?;
    copy_files(dir)?;
    step("Finishing");
    unsafe {
        service(dir)?;
        link(dir).ctx("The Start menu entry could not be added")?;
        register(dir).ctx("The uninstall entry could not be added")
    }
}
fn uninstall(dir: &Path) -> Res {
    close_all(dir, 0)?;
    let _ = fs::remove_file(dir.join("update-error.txt"));
    unsafe {
        if let Some(s) = open_service() { DeleteService(s.0).ctx("The background service could not be removed")?; }
        let _ = fs::remove_file(shortcut());
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(wide(UNINSTALL).as_ptr()));
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Run"), w!("VPN Connect"));
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, w!(r"Software\Classes\AppUserModelId\VPNConnect"));
    }
    // Only files this installer put there, then folders that are empty
    let _ = fs::remove_file(dir.join(r"openconnect\run\vpnc.log"));
    let _ = fs::remove_dir(dir.join(r"openconnect\run"));
    let mut dirs: Vec<PathBuf> = FILES.iter().filter_map(|(n, _)| { let p = dir.join(n); let _ = fs::remove_file(&p); for i in 0..20 { let _ = fs::remove_file(format!("{}.old{i}", p.display())); } p.parent().map(Into::into) }).filter(|p: &PathBuf| p != dir).collect();
    dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    dirs.dedup();
    for d in dirs { let _ = fs::remove_dir(d); }
    Ok(())
}
fn forget_user() {
    let d = known(&FOLDERID_LocalAppData).join(NAME);
    for f in ["config.json", "config.tmp"] { let _ = fs::remove_file(d.join(f)); }
    for f in ["browser", "accounts", "logos", "update"] { let _ = fs::remove_dir_all(d.join(f)); }
    let _ = fs::remove_dir(d);
}
/// A running program cannot delete itself, so Windows' command line does it a moment later.
fn remove_self(dir: &Path) {
    use std::os::windows::process::CommandExt;
    let cmd = known(&FOLDERID_System).join("cmd.exe");
    let _ = std::process::Command::new(cmd).raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & del \"{0}\\uninstall.exe\" \"{0}\\uninstall.exe.old*\" & rmdir \"{0}\"", dir.display())).current_dir(known(&FOLDERID_System)).creation_flags(CREATE_NO_WINDOW.0).spawn();
}
/// Starts the app as the normal user, not with this installer's administrator rights.
fn launch(dir: &Path) {
    let _ = std::process::Command::new(known(&FOLDERID_Windows).join("explorer.exe")).arg(dir.join("vpn-connect.exe")).spawn();
}

/// Leaves the reason of a failure where only administrators can write and the app can read.
fn tell(dir: &Path, r: &Res) {
    let f = dir.join("update-error.txt");
    let _ = match r { Err(e) => fs::write(f, e), Ok(()) => fs::remove_file(f) };
}

static STEP: Mutex<&str> = Mutex::new("");
fn step(s: &'static str) { *STEP.lock().unwrap() = s; }

/// Runs the work with a small progress window, so that the wait for a disconnect does not look like nothing happens.
fn progress(title: PCWSTR, work: impl FnOnce() -> Res + Send) -> Res {
    unsafe extern "system" fn event(h: HWND, m: TASKDIALOG_NOTIFICATIONS, _: WPARAM, _: LPARAM, data: isize) -> HRESULT {
        let done = (*(data as *const Mutex<Option<Res>>)).lock().unwrap().is_some();
        match m {
            TDN_CREATED => { SendMessageW(h, TDM_ENABLE_BUTTON.0 as u32, Some(WPARAM(IDCANCEL.0 as usize)), Some(LPARAM(0))); SendMessageW(h, TDM_SET_PROGRESS_BAR_MARQUEE.0 as u32, Some(WPARAM(1)), Some(LPARAM(0))); }
            TDN_TIMER if done => { SendMessageW(h, TDM_ENABLE_BUTTON.0 as u32, Some(WPARAM(IDCANCEL.0 as usize)), Some(LPARAM(1))); SendMessageW(h, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(IDCANCEL.0 as usize)), Some(LPARAM(0))); }
            TDN_TIMER => { let t = wide(*STEP.lock().unwrap()); SendMessageW(h, TDM_UPDATE_ELEMENT_TEXT.0 as u32, Some(WPARAM(TDE_CONTENT.0 as usize)), Some(LPARAM(t.as_ptr() as isize))); }
            // Stopping halfway is not offered, so the window stays until the work is done
            TDN_BUTTON_CLICKED if !done => return S_FALSE,
            _ => {}
        }
        S_OK
    }
    let result: Mutex<Option<Res>> = Mutex::new(None);
    std::thread::scope(|s| {
        s.spawn(|| {
            unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(Err("Unexpected error.".into()));
            *result.lock().unwrap() = Some(r);
        });
        let c = TASKDIALOGCONFIG { cbSize: size_of::<TASKDIALOGCONFIG>() as u32, dwFlags: TDF_SHOW_MARQUEE_PROGRESS_BAR | TDF_CALLBACK_TIMER, dwCommonButtons: TDCBF_CANCEL_BUTTON, pszWindowTitle: w!("VPN Connect setup"), pszMainInstruction: title, pszContent: w!("Getting ready"), pfCallback: Some(event), lpCallbackData: &result as *const _ as isize, ..Default::default() };
        unsafe { let _ = TaskDialogIndirect(&c, None, None, None); }
    });
    result.into_inner().unwrap().unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    // The app shows the progress of its own update, so there is no window here
    let app: Option<u32> = args.iter().find_map(|a| a.strip_prefix("--inapp=")).and_then(|v| v.parse().ok());
    let keep = app.unwrap_or(0);
    let quiet = has("--quiet") || app.is_some();
    // Started by the app itself, where the person already chose to update
    let update = has("--update");
    unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }
    // Two setups at once would replace each other's files
    let _one = unsafe { CreateMutexW(None, false, w!("Global\\VpnConnectSetup")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if !quiet { ask("Setup is already running.", MB_OK | MB_ICONINFORMATION); }
        std::process::exit(2);
    }
    // Checks the file part in another folder, without administrator rights or the service
    #[cfg(feature = "demo")]
    if let Some(d) = args.iter().position(|a| a == "--files").and_then(|i| args.get(i + 1)) {
        let d = Path::new(d);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(SDDL, SDDL_REVISION_1, &mut sd, None).expect("SDDL"); }
        let vpn = wanted(d);
        let work = || { close_app(d, keep); step("Stopping the background service"); finish(|p| ours(p, d), 3, keep); copy_files(d) };
        let r = if quiet { work() } else { progress(w!("Installing VPN Connect"), work) };
        if let Err(e) = &r { let _ = fs::write(d.join("error.txt"), e); }
        if app.is_some() { tell(d, &r); }
        // The test opens the app itself, with its own settings
        if has("--resume") && vpn { reconnect(d); }
        std::process::exit(r.is_err() as i32);
    }
    let dir = target();
    let open = !running(|p| same(p, &dir.join("vpn-connect.exe"))).is_empty();
    let vpn = wanted(&dir);
    let remove = has("--uninstall");
    if remove {
        if !quiet && !ask("Remove VPN Connect from this PC?\n\nAn active connection is ended first.", MB_YESNO | MB_ICONQUESTION) { return; }
    } else if !quiet && !update {
        let note = if open { "\n\nVPN Connect is open. Setup closes it first, which interrupts any active connection, then opens it again and reconnects." } else { "" };
        if !ask(&format!("Install VPN Connect {} in\n{}?\n\nThis adds the app, a background service that runs openconnect, and a Start menu entry.{note}", env!("CARGO_PKG_VERSION"), dir.display()), MB_OKCANCEL | MB_ICONINFORMATION) { return; }
    }
    let work = || if remove { uninstall(&dir) } else { install(&dir, keep) };
    loop {
        let r = if quiet { work() } else { progress(if remove { w!("Removing VPN Connect") } else { w!("Installing VPN Connect") }, work) };
        if app.is_some() { tell(&dir, &r); }
        let Err(e) = r else { break };
        if quiet || !ask(&format!("Setup could not finish.\n\n{e}"), MB_RETRYCANCEL | MB_ICONERROR) {
            // The version that was there still works
            if !remove && open && !quiet { launch(&dir); if vpn { reconnect(&dir); } }
            std::process::exit(1);
        }
    }
    if remove {
        if !quiet && ask("VPN Connect was removed.\n\nAlso delete your saved servers and saved Microsoft sign-in?", MB_YESNO | MB_ICONQUESTION) { forget_user(); }
        remove_self(&dir);
    } else if !quiet {
        launch(&dir);
        if vpn { reconnect(&dir); }
    }
}

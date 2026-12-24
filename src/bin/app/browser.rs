//! The embedded sign-in page. Exists only during a sign-in; closing it ends all of its processes.
use crate::{config, http, post, Msg};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::atomic::{AtomicU32, Ordering::SeqCst}};
use vpn_core::{saml::Start, wide};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{core::{Interface, Result, HSTRING, PCWSTR, PWSTR}, Win32::{Foundation::*, Security::Cryptography::*, System::Com::CoTaskMemFree}};

pub struct Browser { ctl: Rc<RefCell<Option<ICoreWebView2Controller>>>, closed: Rc<Cell<bool>> }

fn take(p: PWSTR) -> String { unsafe { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); s } }
fn host_of(u: &str) -> &str { u.split_once("://").map_or("", |x| x.1).split(['/', '?', '#']).next().unwrap_or("") }
fn is_cb(u: &str) -> bool { u.starts_with("globalprotectcallback:") }

/// Finds the callback link when the page waits for a click instead of navigating by itself.
const FIND: &str = r#"(()=>{const m=document.documentElement.innerHTML.match(/globalprotectcallback:[A-Za-z0-9+\/=%_-]{20,}/);return m?m[0]:''})()"#;

impl Browser {
    pub fn open(host: HWND, account: u32, gen: u32, gateway: String, start: Start, pin: Option<String>) -> Browser {
        let (ctl, closed) = (Rc::new(RefCell::new(None)), Rc::new(Cell::new(false)));
        let (c2, x2) = (ctl.clone(), closed.clone());
        let opts = CoreWebView2EnvironmentOptions::default();
        unsafe { opts.set_allow_single_sign_on_using_os_primary_account(account == 0 && !cfg!(feature = "demo")); }
        let opts: ICoreWebView2EnvironmentOptions = opts.into();
        let dir = HSTRING::from(config::browser_dir(account).as_os_str());
        let r = unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &dir, &opts, &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
            let Some(env) = env.filter(|_| hr.is_ok() && !x2.get()) else { if !x2.get() { post(Msg::BrowserFailed(gen)); } return Ok(()) };
            env.CreateCoreWebView2Controller(host, &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
                let Some(c) = c.filter(|_| hr.is_ok()) else { post(Msg::BrowserFailed(gen)); return Ok(()) };
                if x2.get() { return c.Close(); }
                if setup(&c, host, gen, &gateway, &start, pin).is_err() { let _ = c.Close(); post(Msg::BrowserFailed(gen)); return Ok(()) }
                *c2.borrow_mut() = Some(c);
                Ok(())
            })))
        }))) };
        if r.is_err() { post(Msg::BrowserFailed(gen)); }
        Browser { ctl, closed }
    }
    pub fn resize(&self, w: i32, h: i32) { if let Some(c) = &*self.ctl.borrow() { unsafe { let _ = c.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }); } } }
    /// Call once its frame is on screen: a page created in a hidden frame does not start drawing by itself.
    pub fn show(&self) { if let Some(c) = &*self.ctl.borrow() { unsafe { let _ = c.SetIsVisible(false); let _ = c.SetIsVisible(true); let _ = c.NotifyParentWindowPositionChanged(); let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); } } }
}
impl Drop for Browser {
    fn drop(&mut self) { self.closed.set(true); if let Some(c) = self.ctl.borrow_mut().take() { unsafe { let _ = c.Close(); } } }
}

unsafe fn setup(c: &ICoreWebView2Controller, host: HWND, gen: u32, gateway: &str, start: &Start, pin: Option<String>) -> Result<()> {
    let mut rc = RECT::default();
    windows::Win32::UI::WindowsAndMessaging::GetClientRect(host, &mut rc)?;
    c.SetBounds(rc)?;
    let v = c.CoreWebView2()?;
    let s = v.Settings()?;
    s.SetAreDevToolsEnabled(false)?;
    s.SetAreDefaultContextMenusEnabled(false)?;
    s.SetIsStatusBarEnabled(false)?;
    s.SetAreHostObjectsAllowed(false)?;
    s.SetIsWebMessageEnabled(false)?;
    let mut t = 0i64;
    v.add_NavigationStarting(&NavigationStartingEventHandler::create(Box::new(move |_, a| {
        let a = a.unwrap();
        let mut u = PWSTR::null();
        a.Uri(&mut u)?;
        let u = take(u);
        if is_cb(&u) { a.SetCancel(true)?; post(Msg::Callback(gen, u)); } else { post(Msg::PageBusy(gen)); }
        Ok(())
    })), &mut t)?;
    v.cast::<ICoreWebView2_18>()?.add_LaunchingExternalUriScheme(&LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, a| {
        let a = a.unwrap();
        let mut u = PWSTR::null();
        a.Uri(&mut u)?;
        let u = take(u);
        // Nothing may open outside this window
        a.SetCancel(true)?;
        if is_cb(&u) { post(Msg::Callback(gen, u)); }
        Ok(())
    })), &mut t)?;
    v.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(move |v, a| {
        let a = a.unwrap();
        let mut u = PWSTR::null();
        a.Uri(&mut u)?;
        let u = take(u);
        a.SetHandled(true)?;
        if is_cb(&u) { post(Msg::Callback(gen, u)) } else if u.starts_with("https://") { v.unwrap().Navigate(PCWSTR(wide(&u).as_ptr()))?; }
        Ok(())
    })), &mut t)?;
    let gw = gateway.to_string();
    v.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |v, a| {
        let v = v.unwrap();
        let mut ok = windows::core::BOOL::default();
        a.unwrap().IsSuccess(&mut ok)?;
        let mut u = PWSTR::null();
        v.Source(&mut u)?;
        if host_of(&take(u)) == gw {
            v.ExecuteScript(PCWSTR(wide(FIND).as_ptr()), &ExecuteScriptCompletedHandler::create(Box::new(move |_, r| {
                if let Some(l) = serde_json::from_str::<String>(&r).ok().filter(|l| is_cb(l)) { post(Msg::Callback(gen, l)); }
                Ok(())
            })))?;
        }
        post(Msg::PageReady(gen, ok.as_bool()));
        Ok(())
    })), &mut t)?;
    v.add_SourceChanged(&SourceChangedEventHandler::create(Box::new(move |v, _| {
        let mut u = PWSTR::null();
        v.unwrap().Source(&mut u)?;
        post(Msg::PageHost(gen, host_of(&take(u)).to_string()));
        Ok(())
    })), &mut t)?;
    // Some gateways return the cookie in response headers instead of a link.
    let gw = gateway.to_string();
    v.cast::<ICoreWebView2_2>()?.add_WebResourceResponseReceived(&WebResourceResponseReceivedEventHandler::create(Box::new(move |_, a| {
        let a = a.unwrap();
        let mut u = PWSTR::null();
        a.Request()?.Uri(&mut u)?;
        if host_of(&take(u)) != gw { return Ok(()); }
        let h = a.Response()?.Headers()?;
        let get = |n: &str| { let mut p = PWSTR::null(); h.GetHeader(PCWSTR(wide(n).as_ptr()), &mut p).ok().map(|_| take(p)).filter(|v| !v.is_empty()) };
        if let (Some(user), Some(cookie)) = (get("saml-username"), get("prelogin-cookie")) {
            let st = get("saml-auth-status").unwrap_or_default();
            post(Msg::Callback(gen, format!("<saml-auth-status>{st}</saml-auth-status><prelogin-cookie>{cookie}</prelogin-cookie><saml-username>{user}</saml-username>")));
        }
        Ok(())
    })), &mut t)?;
    // An untrusted gateway certificate is accepted only if it is exactly the pinned one.
    if let Some(pin) = pin {
        let gw = gateway.to_string();
        v.cast::<ICoreWebView2_14>()?.add_ServerCertificateErrorDetected(&ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, a| {
            let a = a.unwrap();
            let (mut u, mut p) = (PWSTR::null(), PWSTR::null());
            a.RequestUri(&mut u)?;
            a.ServerCertificate()?.ToPemEncoding(&mut p)?;
            let ok = host_of(&take(u)) == gw && pem_pin(&take(p)).as_deref() == Some(&pin);
            a.SetAction(if ok { COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW } else { COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL })
        })), &mut t)?;
    }
    match start {
        Start::Url(u) => v.Navigate(PCWSTR(wide(u).as_ptr())),
        Start::Html(h) => v.NavigateToString(PCWSTR(wide(h).as_ptr())),
    }
}

fn pem_pin(pem: &str) -> Option<String> {
    let b: String = pem.lines().filter(|l| !l.starts_with("---")).collect();
    let der = vpn_core::saml::b64(&b)?;
    unsafe {
        let c = CertCreateCertificateContext(X509_ASN_ENCODING, &der);
        if c.is_null() { return None; }
        let p = http::pin_of(c);
        let _ = CertFreeCertificateContext(Some(c));
        p
    }
}

/// Deletes the saved Microsoft sign-in of an account. Browser processes need a moment to let go of their files.
pub fn forget(account: u32) {
    BUSY.fetch_add(1, SeqCst);
    std::thread::spawn(move || {
        let d = config::browser_dir(account);
        let ok = (0..40).any(|i| {
            if i > 0 { std::thread::sleep(std::time::Duration::from_millis(250)); }
            !d.exists() || std::fs::remove_dir_all(&d).is_ok()
        });
        BUSY.fetch_sub(1, SeqCst);
        post(Msg::Forgotten(account, ok));
    });
}
static BUSY: AtomicU32 = AtomicU32::new(0);
/// A new sign-in must not start in a folder that is being deleted.
pub fn forgetting() -> bool { BUSY.load(SeqCst) > 0 }

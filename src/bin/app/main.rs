//! VPN Connect: the window, the tray icon and what happens when.
#![windows_subsystem = "windows"]
mod browser;
mod config;
mod edit;
mod flow;
mod gfx;
mod http;
mod link;
mod stats;
mod ui;
mod update;

use browser::Browser;
use config::Config;
use edit::Edit;
use flow::{Fail, Ready, Stage};
use gfx::Gfx;
use std::{cell::{Cell, RefCell}, collections::VecDeque, sync::{atomic::{AtomicIsize, Ordering::SeqCst}, Arc}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use ui::{Hit, Id, Page, P};
use vpn_core::{pipe::Pipe, proto::{self, Event, Failure, Phase, Request, Secret, Status}, saml::{self, Start}, wide};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, System::{Com::*, DataExchange::COPYDATASTRUCT, LibraryLoader::*, Threading::*}, UI::{Controls::{MARGINS, WM_MOUSELEAVE}, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*}}};

/// How much of the design's own colour lies over Windows' blur.
pub const TINT: f32 = 0.7;
const MIN: (f32, f32) = (480.0, 600.0);
const PANEL: f32 = 500.0;
const WM_MSG: u32 = WM_APP;
const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
/// Sent by the installer before it replaces or removes files.
const WM_LEAVE: u32 = WM_APP + 3;
const T_REVEAL: usize = 1;
const T_ANIM: usize = 2;
const T_TICK: usize = 3;
const T_QUIT: usize = 4;
const T_UPDATE: usize = 5;

#[derive(Clone, PartialEq, Debug)]
pub enum View { Disconnected, Checking, Signin, Connecting(u8), Connected, Disconnecting, Failed(&'static str, String) }

pub enum Msg {
    Log(String),
    Ready(u32, std::result::Result<Ready, Fail>),
    Tunnel(u32, String, String, String, Secret),
    Logo,
    BrowserFailed(u32),
    Callback(u32, String),
    PageBusy(u32),
    PageReady(u32, bool),
    PageHost(u32, String),
    LinkUp(Arc<Pipe>),
    LinkDown(Option<String>),
    Service(Event),
    Latency(Option<u32>),
    Forgotten(bool),
    Checked(bool, std::result::Result<Option<update::Release>, String>),
    Approve,
    Updated(std::result::Result<bool, String>),
}

static WND: AtomicIsize = AtomicIsize::new(0);
/// Hands a result to the window from any thread.
pub fn post(m: Msg) {
    let p = Box::into_raw(Box::new(m));
    let h = HWND(WND.load(SeqCst) as _);
    unsafe { if PostMessageW(Some(h), WM_MSG, WPARAM(0), LPARAM(p as isize)).is_err() { drop(Box::from_raw(p)); } }
}

struct Anim { from: RECT, to: RECT, t0: Instant, open: bool }

pub struct App {
    h: HWND,
    child: HWND,
    menu: HWND,
    gfx: Option<Gfx>,
    pub cfg: Config,
    pub page: Page,
    pub view: View,
    pub hover: Option<Id>,
    pub down: Option<Id>,
    pub focus: Option<Id>,
    pub keys: bool,
    pub scroll: f32,
    max_scroll: f32,
    pub paste: Edit,
    pub pin: Edit,
    pub draft: Edit,
    pub draft_bad: bool,
    pub adding: bool,
    pub external: bool,
    pub page_host: String,
    pub base_w: f32,
    open: bool,
    before: RECT,
    anim: Option<Anim>,
    hits: Vec<Hit>,
    pub status: Status,
    pub speed: VecDeque<(f32, f32)>,
    pub sample: stats::Sample,
    last: Option<(Instant, u64, u64)>,
    pub latency: Option<Option<u32>>,
    ticks: u32,
    pub log: VecDeque<(u64, String)>,
    pub chart_x: Option<f32>,
    gen: u32,
    stage: Stage,
    gateway: String,
    start: Option<Start>,
    browser: Option<Browser>,
    link: Option<Arc<Pipe>>,
    quitting: bool,
    pub update: update::State,
    tray_on: Option<bool>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static MIN_W: Cell<f32> = const { Cell::new(MIN.0) };
}
/// Windows calls back into the window during some calls; those nested calls find the state in use and are skipped.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> { APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f))) }

fn work_area(h: HWND) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m); }
    m.rcWork
}
fn scale(h: HWND) -> f32 { unsafe { GetDpiForWindow(h).max(96) as f32 / 96.0 } }

impl App {
    fn k(&self) -> f32 { scale(self.h) }
    fn redraw(&self) { unsafe { let _ = InvalidateRect(Some(self.h), None, false); } }
    fn size(&self) -> (f32, f32) { let mut r = RECT::default(); unsafe { let _ = GetClientRect(self.h, &mut r); } let k = self.k(); (r.right as f32 / k, r.bottom as f32 / k) }
    pub fn split(&self) -> bool { self.open || self.anim.is_some() }
    pub fn uptime(&self) -> String {
        let s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()).saturating_sub(self.status.since);
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
    fn note(&mut self, s: impl Into<String>) {
        let s = s.into();
        #[cfg(feature = "demo")]
        { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(config::dir().join("log.txt")) { let _ = writeln!(f, "{:.1} {s}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() % 1000.0); } }
        if self.log.len() >= 500 { self.log.pop_front(); }
        self.log.push_back((0, proto::redact(&s, &[])));
        if self.page == Page::Log { self.redraw(); }
    }
    fn timer(&self, id: usize, ms: u32) { unsafe { SetTimer(Some(self.h), id, ms, None); } }
    fn stop(&self, id: usize) { unsafe { let _ = KillTimer(Some(self.h), id); } }
    fn visible(&self) -> bool { unsafe { IsWindowVisible(self.h).as_bool() && !IsIconic(self.h).as_bool() } }

    fn go(&mut self, v: View) {
        if self.view == v { return; }
        #[cfg(feature = "demo")]
        self.note(format!("VIEW {v:?}"));
        self.view = v;
        self.stop(T_REVEAL);
        if self.view == View::Connected {
            self.speed.clear();
            self.last = None;
            self.latency = None;
            self.ticks = 0;
            self.sample = Default::default();
            self.timer(T_TICK, 1000);
        } else { self.stop(T_TICK); }
        self.tray(true);
        if !self.visible() {
            match &self.view {
                View::Connected => self.balloon("Connected", &self.status.address.clone()),
                View::Failed(t, d) => { let (t, d) = (t.to_string(), d.clone()); self.balloon(&t, &d) }
                _ => {}
            }
        }
        self.redraw();
    }
    fn fail(&mut self, t: &'static str, d: impl Into<String>) {
        let d = d.into();
        self.close_browser();
        self.note(format!("{t}: {d}"));
        self.page = Page::Connect;
        self.go(View::Failed(t, d));
    }

    // ---- connecting ----
    fn connect(&mut self) {
        if !matches!(self.view, View::Disconnected | View::Failed(..)) { return; }
        if self.cfg.servers.is_empty() { self.page = Page::Servers; self.click(Id::Add); return self.show(); }
        self.gen += 1;
        self.page = Page::Connect;
        self.scroll = 0.0;
        let s = self.cfg.server().clone();
        self.go(View::Checking);
        flow::begin(self.gen, s.host, s.path, Some(s.pin).filter(|p| proto::valid_pin(p)));
    }
    fn pin_for(&self, host: &str) -> Option<String> { let s = self.cfg.server(); (s.host == host && proto::valid_pin(&s.pin)).then(|| s.pin.clone()) }
    fn ready(&mut self, r: std::result::Result<Ready, Fail>) {
        match r {
            Err(Fail::Certificate) => {
                let pinned = !self.cfg.server().pin.is_empty();
                self.fail("Certificate not trusted", if pinned { "The server's certificate does not match the one you saved for it. No sign-in data was sent." } else { "Windows does not trust this server's certificate, so no sign-in data was sent. If your IT team gave you its pin-sha256 value, add it under Servers." })
            }
            Err(Fail::Text(t)) => self.fail("Could not connect", t),
            Ok(r) if browser::forgetting() => { let g = self.gen; std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); post(Msg::Ready(g, Ok(r))) }); }
            Ok(r) => {
                self.stage = r.stage;
                self.gateway = r.host.clone();
                self.start = Some(r.start.clone());
                self.page_host = "Loading".into();
                self.go(View::Checking);
                self.layout_child();
                let pin = self.pin_for(&r.host);
                self.browser = Some(Browser::open(self.child, self.gen, r.host, r.start, pin));
                self.timer(T_REVEAL, 15000);
            }
        }
    }
    /// The page needs the user: widen the window and show it.
    fn reveal(&mut self) {
        self.stop(T_REVEAL);
        if self.view != View::Checking || self.browser.is_none() { return; }
        self.note("Sign-in needs you, window expanded");
        self.page = Page::Connect;
        self.go(View::Signin);
        self.show();
        self.panel(true);
    }
    fn close_browser(&mut self) {
        self.stop(T_REVEAL);
        if self.browser.take().is_some() { self.note("Browser closed, memory released"); }
        if self.external { self.external = false; self.paste.set(""); config::release_links(); }
        self.start = None;
        unsafe { let _ = ShowWindow(self.child, SW_HIDE); }
        self.panel(false);
    }
    fn callback(&mut self, text: &str) {
        let gw = self.gateway.clone();
        match saml::parse_callback(text) {
            Err(e) if self.external => { self.note(format!("Sign-in link not accepted: {e}")); self.draft_bad = true; self.redraw(); }
            Err(e) => self.fail("Sign-in refused", e),
            Ok(a) => {
                self.note("Sign-in accepted, status 1");
                self.note(format!("{} [redacted]", if a.portal_cookie { "portal-userauthcookie" } else { "prelogin-cookie" }));
                let embedded = self.browser.is_some();
                self.close_browser();
                if embedded { self.remember(); }
                if self.stage == Stage::Portal {
                    self.go(View::Checking);
                    flow::portal(self.gen, gw.clone(), a, self.pin_for(&gw));
                } else {
                    let kind = if a.portal_cookie { Secret::PortalUserauthcookie } else { Secret::PreloginCookie };
                    self.tunnel(gw, a.user, a.cookie, kind);
                }
            }
        }
    }
    fn remember(&mut self) {
        if self.cfg.keep { if !self.cfg.known { self.cfg.known = true; self.cfg.save(); } }
        else { browser::forget(); }
    }
    fn tunnel(&mut self, host: String, user: String, secret: String, kind: Secret) {
        self.status = Status { host: host.clone(), user: user.clone(), ..Default::default() };
        self.go(View::Connecting(0));
        let pin = self.pin_for(&host);
        link::start(Request::Connect { host, user, secret, kind, pin });
    }
    fn send_stop(&self) { if let Some(p) = &self.link { let _ = p.send(&Request::Disconnect); } }
    fn disconnect(&mut self) {
        match self.view {
            View::Checking | View::Signin => { self.gen += 1; self.note("Cancelled"); self.close_browser(); self.go(View::Disconnected); }
            View::Connecting(_) | View::Connected => { self.go(View::Disconnecting); self.send_stop(); }
            _ => {}
        }
    }
    fn service(&mut self, e: Event) {
        let s = match e { Event::Log { line } => return self.note(line), Event::Status(s) => s };
        let stopping = self.view == View::Disconnecting;
        self.status = s.clone();
        match s.phase {
            // Cancel was pressed before the service had started: repeat it now
            Phase::Connecting | Phase::Connected if stopping => self.send_stop(),
            Phase::Connecting => self.go(View::Connecting(s.step)),
            Phase::Connected => { self.go(View::Connected); self.redraw(); }
            Phase::Disconnecting => self.go(View::Disconnecting),
            Phase::Idle => {
                self.link = None;
                match s.failure {
                    _ if stopping => self.go(View::Disconnected),
                    None => self.go(View::Disconnected),
                    Some(Failure::Refused) => self.fail("Sign-in refused", "Microsoft accepted your sign-in, but the gateway did not. Sign in again to get a new one-time pass."),
                    Some(Failure::Certificate(p)) => self.fail("Certificate not trusted", if p.is_empty() { "The gateway's certificate is not trusted.".into() } else { format!("The gateway presented {p}. Add it under Servers only if your IT team confirms it.") }),
                    Some(Failure::Dropped(t)) => self.fail("Connection lost", t),
                    Some(Failure::Other(t)) => self.fail("Could not connect", t),
                }
                if self.quitting { self.end(); }
            }
        }
    }
    fn external(&mut self) {
        let Some(start) = self.start.clone() else { return };
        self.browser = None;
        unsafe { let _ = ShowWindow(self.child, SW_HIDE); }
        self.panel(false);
        self.external = true;
        self.draft_bad = false;
        self.focus = Some(Id::Paste);
        let auto = config::claim_links();
        self.note(format!("Opened your browser, {}", if auto { "waiting for the sign-in link" } else { "paste the sign-in link to continue" }));
        let url = match start {
            Start::Url(u) => u,
            Start::Html(page) => match serve_once(page) { Some(u) => u, None => return self.fail("Could not connect", "Your browser could not be opened.") },
        };
        unsafe { ShellExecuteW(None, w!("open"), PCWSTR(wide(&url).as_ptr()), None, None, SW_SHOWNORMAL); }
        self.redraw();
    }
    fn message(&mut self, m: Msg) {
        match m {
            Msg::Log(s) => self.note(s),
            Msg::Ready(g, r) if g == self.gen && self.view == View::Checking => self.ready(r),
            Msg::Tunnel(g, h, u, s, k) if g == self.gen && self.view == View::Checking => self.tunnel(h, u, s, k),
            Msg::Logo => { let h = self.cfg.server().host.clone(); if let Some(g) = &mut self.gfx { g.load_logo(&h); } self.redraw(); }
            Msg::BrowserFailed(g) if g == self.gen && matches!(self.view, View::Checking | View::Signin) => self.fail("Could not connect", "The sign-in page could not open. Microsoft Edge WebView2 may be missing or damaged."),
            Msg::Callback(g, s) if g == self.gen && self.browser.is_some() => self.callback(&s),
            Msg::PageBusy(g) if g == self.gen && self.view == View::Checking => self.timer(T_REVEAL, 15000),
            Msg::PageReady(g, ok) if g == self.gen && self.view == View::Checking => { if !ok { self.note("The sign-in page did not load completely"); } self.timer(T_REVEAL, 1200) }
            Msg::PageHost(g, h) if g == self.gen && !h.is_empty() => { self.page_host = h; self.redraw(); }
            Msg::Checked(asked, r) => {
                if r.is_ok() { self.cfg.checked = now(); self.cfg.save(); }
                self.update = match r {
                    Ok(Some(r)) => {
                        self.note(format!("Version {} is available", r.version));
                        if !self.visible() { self.balloon("Update available", &format!("VPN Connect {} can be installed from Settings.", r.version)); }
                        update::State::Available(r)
                    }
                    Ok(None) => update::State::Latest,
                    Err(e) => { self.note(format!("Update check: {e}")); if asked { update::State::Failed(e) } else { update::State::Unknown } }
                };
                self.redraw();
            }
            Msg::Approve => { self.update = update::State::Approve; self.redraw(); }
            Msg::Updated(r) => {
                self.update = match r {
                    // The installer now asks this app to quit
                    Ok(true) => { self.note("Installer started"); update::State::Approve }
                    Ok(false) => update::State::Failed("Update cancelled.".into()),
                    Err(e) => { self.note(format!("Update: {e}")); update::State::Failed(e) }
                };
                self.redraw();
            }
            Msg::LinkUp(p) => { self.link = Some(p); }
            Msg::LinkDown(e) => {
                self.link = None;
                if matches!(self.view, View::Connecting(_) | View::Connected | View::Disconnecting) {
                    match e { Some(e) => self.fail("Could not connect", e), None => self.fail("Connection lost", "The background service stopped.") }
                    if self.quitting { self.end(); }
                }
            }
            Msg::Service(e) => self.service(e),
            Msg::Latency(l) => { self.latency = Some(l); self.redraw(); }
            Msg::Forgotten(ok) => {
                self.cfg.known = !ok;
                self.cfg.save();
                self.note(if ok { "Saved Microsoft sign-in deleted" } else { "The saved Microsoft sign-in could not be deleted, its files are in use" });
                self.redraw();
            }
            _ => {}
        }
    }

    /// Every few hours: looks for an update if the last look was a day ago.
    fn daily(&mut self) {
        self.timer(T_UPDATE, 6 * 3600 * 1000);
        let idle = matches!(self.update, update::State::Unknown | update::State::Latest | update::State::Failed(_));
        if self.cfg.updates && idle && now().saturating_sub(self.cfg.checked) > 86400 { update::check(false); }
    }

    // ---- window ----
    fn build(&mut self) {
        let mut g = match Gfx::new(self.k()) { Ok(g) => g, Err(_) => return };
        g.load_logo(&self.cfg.server().host);
        self.gfx = Some(g);
    }
    fn paint(&mut self, dc: HDC) {
        if self.gfx.is_none() { self.build(); }
        let mut rc = RECT::default();
        unsafe { let _ = GetClientRect(self.h, &mut rc); }
        let (w, h) = self.size();
        let Some(g) = &self.gfx else { return };
        let mut p = P { g, a: self, hits: vec![], w, h, max_scroll: 0.0 };
        let ok = g.frame(dc, rc.right.max(1), rc.bottom.max(1), |_| p.all());
        let (hits, max) = (p.hits, p.max_scroll);
        self.hits = hits;
        self.max_scroll = max;
        // The page got shorter, or was asked to jump to its end
        if self.scroll > max { self.scroll = max; self.redraw(); }
        // A lost drawing surface is rebuilt on the next frame
        if ok.is_err() { self.gfx = None; }
    }
    fn show(&mut self) {
        unsafe {
            let _ = ShowWindow(self.h, if IsIconic(self.h).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.h);
        }
        if self.view == View::Connected { self.tick(); }
        self.redraw();
    }
    fn hide(&mut self) {
        unsafe { let _ = ShowWindow(self.h, SW_HIDE); }
        self.slim();
    }
    /// Drops the drawing objects and hands unused memory back while nobody is looking.
    fn slim(&mut self) {
        self.gfx = None;
        if self.browser.is_none() { unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); } }
    }
    fn end(&mut self) { config::release_links(); self.tray(false); unsafe { let _ = DestroyWindow(self.h); } }
    fn quit(&mut self) {
        self.quitting = true;
        match self.view {
            View::Connecting(_) | View::Connected => { self.disconnect(); self.timer(T_QUIT, 25000); }
            View::Disconnecting => self.timer(T_QUIT, 25000),
            _ => { self.browser = None; self.end() }
        }
    }

    fn panel(&mut self, open: bool) {
        if self.open == open { return; }
        self.open = open;
        let k = self.k();
        let mut now = RECT::default();
        unsafe { let _ = GetWindowRect(self.h, &mut now); }
        let fixed = unsafe { IsZoomed(self.h).as_bool() };
        let from = self.anim.take().map_or(now, |_| now);
        let to = if open {
            let w = self.size().0;
            if fixed || w >= MIN.0 + PANEL { self.base_w = MIN.0; self.before = RECT::default(); now }
            else {
                self.before = now;
                self.base_w = w;
                let wa = work_area(self.h);
                let width = ((w + PANEL) * k).round().min((wa.right - wa.left) as f32) as i32;
                let left = now.left.min(wa.right - width).max(wa.left);
                RECT { left, right: left + width, ..now }
            }
        } else if self.before.right > 0 && !fixed {
            // Back to the old size, wherever the window is now
            let w = self.before.right - self.before.left;
            let left = if now.left < self.before.left && now.right - now.left > w { self.before.left.min(now.right - w) } else { now.left };
            RECT { left, right: left + w, ..now }
        } else { now };
        MIN_W.set(MIN.0);
        let mut smooth = BOOL(1);
        unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut smooth as *mut _ as _), Default::default()); }
        let still = to == from || !smooth.as_bool() || !self.visible();
        self.anim = Some(Anim { from, to, t0: Instant::now() - if still { Duration::from_secs(1) } else { Duration::ZERO }, open });
        self.timer(T_ANIM, 10);
        self.animate();
    }
    fn animate(&mut self) {
        let Some(a) = &self.anim else { return self.stop(T_ANIM) };
        let t = (a.t0.elapsed().as_secs_f32() / 0.3).min(1.0);
        let e = ease(t);
        let mix = |a: i32, b: i32| a + ((b - a) as f32 * e).round() as i32;
        let (l, r, open) = (mix(a.from.left, a.to.left), mix(a.from.right, a.to.right), a.open);
        if a.from != a.to { unsafe { let _ = SetWindowPos(self.h, None, l, a.to.top, r - l, a.to.bottom - a.to.top, SWP_NOZORDER | SWP_NOACTIVATE); } }
        if t >= 1.0 {
            self.anim = None;
            self.stop(T_ANIM);
            if open && self.browser.is_some() {
                MIN_W.set(self.base_w + 380.0);
                self.layout_child();
                unsafe { let _ = ShowWindow(self.child, SW_SHOWNA); }
                if let Some(b) = &self.browser { b.show(); }
            } else { self.before = RECT::default(); }
        }
        self.redraw();
    }
    fn layout_child(&self) {
        let k = self.k();
        let (mut w, h) = self.size();
        if !self.split() { w = MIN.0 + PANEL; }
        let base = if self.split() { self.base_w } else { MIN.0 };
        let px = |v: f32| (v * k).round() as i32;
        let (x, y) = (px(base - 2.0), px(88.0));
        let (cw, ch) = ((px(w - 12.0) - x).max(1), (px(h - 12.0) - y).max(1));
        unsafe {
            let _ = SetWindowPos(self.child, None, x, y, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
            // Square at the top, rounded at the bottom like the panel around it
            let rad = px(16.0);
            SetWindowRgn(self.child, Some(CreateRoundRectRgn(0, -rad, cw + 1, ch + 1, rad, rad)), true);
        }
        if let Some(b) = &self.browser { b.resize(cw, ch); }
    }
    fn tick(&mut self) {
        if self.view != View::Connected || !self.visible() { self.last = None; self.speed.clear(); return; }
        if let Some(s) = stats::sample(&self.status.address) {
            if let Some((t, rx, tx)) = self.last {
                let f = 8e-6 / t.elapsed().as_secs_f32().max(0.05);
                self.speed.push_back((s.rx.saturating_sub(rx) as f32 * f, s.tx.saturating_sub(tx) as f32 * f));
                if self.speed.len() > 60 { self.speed.pop_front(); }
            }
            self.last = Some((Instant::now(), s.rx, s.tx));
            if self.page == Page::Stats && self.ticks % 5 == 0 { if let Some(d) = s.dns { std::thread::spawn(move || post(Msg::Latency(stats::ping(d)))); } }
            self.ticks = self.ticks.wrapping_add(1);
            self.sample = s;
        }
        if matches!(self.page, Page::Connect | Page::Stats) { self.redraw(); }
    }

    fn tray(&mut self, on: bool) {
        let lit = self.view == View::Connected;
        unsafe {
            let mut n = self.nid();
            if !on { let _ = Shell_NotifyIconW(NIM_DELETE, &n); self.tray_on = None; return; }
            n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            n.uCallbackMessage = WM_TRAY;
            n.hIcon = icon(if lit { 2 } else { 1 }, GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(self.h)));
            let tip = match &self.view { View::Connected => format!("VPN Connect: connected to {}", self.status.host), View::Failed(t, _) => format!("VPN Connect: {}", t.to_lowercase()), View::Disconnected => "VPN Connect: disconnected".into(), _ => "VPN Connect: working".into() };
            for (d, s) in n.szTip.iter_mut().take(127).zip(tip.encode_utf16()) { *d = s; }
            if self.tray_on.is_none() || !Shell_NotifyIconW(NIM_MODIFY, &n).as_bool() { let _ = Shell_NotifyIconW(NIM_ADD, &n); }
            let _ = DestroyIcon(n.hIcon);
            self.tray_on = Some(lit);
        }
    }
    fn nid(&self) -> NOTIFYICONDATAW { NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.h, uID: 1, ..Default::default() } }
    fn balloon(&self, t: &str, d: &str) {
        let mut n = self.nid();
        n.uFlags = NIF_INFO;
        for (o, s) in n.szInfoTitle.iter_mut().take(63).zip(t.encode_utf16()) { *o = s; }
        for (o, s) in n.szInfo.iter_mut().take(255).zip(d.encode_utf16()) { *o = s; }
        unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, &n); }
    }

    // ---- input ----
    fn at(&self, x: f32, y: f32) -> Option<Id> { self.hits.iter().rev().find(|h| h.r.has(x, y)).map(|h| h.id) }
    fn set_hover(&mut self, id: Option<Id>) { if self.hover != id { self.hover = id; self.redraw(); } }
    fn field(&mut self) -> Option<&mut Edit> { match self.focus { Some(Id::Paste) => Some(&mut self.paste), Some(Id::Pin) => Some(&mut self.pin), Some(Id::Draft) => Some(&mut self.draft), _ => None } }
    fn field_mut(&mut self, id: Id) -> Option<&mut Edit> { match id { Id::Paste => Some(&mut self.paste), Id::Pin => Some(&mut self.pin), Id::Draft => Some(&mut self.draft), _ => None } }
    /// Moves the text cursor to the clicked character.
    fn place(&mut self, id: Id, x: f32, extend: bool) {
        let Some(r) = self.hits.iter().find(|h| h.id == id).map(|h| h.r) else { return };
        let was = self.focus == Some(id);
        let Some(g) = self.gfx.take() else { return };
        if let Some(e) = self.field_mut(id) {
            let s: Vec<char> = e.shown().chars().collect();
            let wd = |n: usize| g.width(&s[..n].iter().collect::<String>(), 14.0, gfx::F::Reg);
            let off = if was || extend { (wd(e.caret) - (r.w - 28.0) + 2.0).max(0.0) } else { 0.0 };
            let want = x - r.x - 14.0 + off;
            let (mut lo, mut hi) = (0, s.len());
            while lo < hi { let m = (lo + hi) / 2; if (wd(m) + wd(m + 1)) / 2.0 < want { lo = m + 1 } else { hi = m } }
            e.caret = lo;
            if !extend { e.anchor = lo; }
        }
        self.gfx = Some(g);
        self.redraw();
    }
    fn select(&mut self, i: usize) {
        self.cfg.selected = i;
        self.cfg.save();
        let s = self.cfg.server().clone();
        self.pin.set(&s.pin);
        if let Some(g) = &mut self.gfx { g.load_logo(&s.host); }
        if let View::Failed(..) = self.view { self.go(View::Disconnected); }
    }
    fn click(&mut self, id: Id) {
        match id {
            Id::Nav(p) => { self.page = p; self.scroll = 0.0; self.chart_x = None; if p == Page::Stats { self.ticks = 0; } }
            Id::Pick => { self.page = Page::Servers; self.scroll = 0.0; }
            Id::Primary => match self.view { View::Disconnected | View::Failed(..) => self.connect(), _ => self.disconnect() },
            Id::External => self.external(),
            Id::UsePaste => { let t = self.paste.value(); self.callback(&t); }
            Id::Server(i) => self.select(i),
            Id::Remove => { let i = self.cfg.selected; if i < self.cfg.servers.len() { let _ = std::fs::remove_file(config::logo_file(&self.cfg.servers[i].host)); self.cfg.servers.remove(i); self.select(0); } }
            Id::PathSel(p) => { let i = self.cfg.selected; self.cfg.servers[i].path = p; self.cfg.save(); }
            Id::Add => { self.adding = true; self.draft_bad = false; self.draft.set(""); self.focus = Some(Id::Draft); self.scroll = 1e5; }
            Id::Save => {
                let t = self.draft.value();
                let h = t.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_lowercase();
                if !proto::valid_host(&h) { self.draft_bad = true; }
                else {
                    let i = self.cfg.servers.iter().position(|s| s.host == h).unwrap_or_else(|| { self.cfg.servers.push(config::Server { host: h, ..Default::default() }); self.cfg.servers.len() - 1 });
                    self.adding = false;
                    self.focus = None;
                    self.select(i);
                    if self.cfg.servers.len() == 1 { self.page = Page::Connect; }
                }
            }
            Id::Toggle(n) => {
                match n { 0 => self.cfg.keep ^= true, 2 => self.cfg.updates ^= true, _ => { self.cfg.boot ^= true; config::set_boot(self.cfg.boot) } }
                self.cfg.save();
                if n == 0 && !self.cfg.keep && self.cfg.known && self.browser.is_none() { browser::forget(); }
            }
            Id::Update => match self.update.clone() {
                update::State::Available(r) => { self.update = update::State::Downloading(r.version.clone()); self.note(format!("Downloading version {}", r.version)); update::install(r, self.h.0 as isize) }
                update::State::Checking | update::State::Downloading(_) | update::State::Approve => {}
                _ => { self.update = update::State::Checking; update::check(true) }
            },
            Id::Forget => if self.browser.is_none() { browser::forget() },
            // Both leave the app in the tray. Only its menu there quits.
            Id::Min | Id::Close => self.hide(),
            Id::Max => unsafe { let _ = ShowWindow(self.h, if IsZoomed(self.h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); },
            Id::Paste | Id::Pin | Id::Draft | Id::Chart | Id::LogBox => {}
        }
        self.redraw();
    }
    fn edited(&mut self) {
        match self.focus {
            Some(Id::Pin) => { let v = self.pin.value(); if v.is_empty() || proto::valid_pin(&v) { let i = self.cfg.selected; if self.cfg.servers[i].pin != v { self.cfg.servers[i].pin = v; self.cfg.save(); } } }
            Some(Id::Draft | Id::Paste) => self.draft_bad = false,
            _ => {}
        }
        self.redraw();
    }
    fn wheel(&mut self, d: f32) {
        let up = if self.page == Page::Log { d } else { -d };
        let s = (self.scroll.min(self.max_scroll) + up).clamp(0.0, self.max_scroll);
        if s != self.scroll { self.scroll = s; self.redraw(); }
    }
    fn key(&mut self, k: VIRTUAL_KEY) {
        if k == VK_TAB {
            let ids: Vec<Id> = self.hits.iter().filter(|h| h.tab).map(|h| h.id).collect();
            if ids.is_empty() { return; }
            let n = ids.len();
            let i = self.focus.and_then(|f| ids.iter().position(|i| *i == f));
            self.focus = Some(ids[match (i, edit::shift()) { (None, false) => 0, (None, true) => n - 1, (Some(i), false) => (i + 1) % n, (Some(i), true) => (i + n - 1) % n }]);
            self.keys = true;
            return self.redraw();
        }
        let h = self.h;
        if let Some(e) = self.field() { if e.key(k, h) { return self.edited(); } }
        match k {
            VK_RETURN => match self.focus { Some(Id::Draft) => self.click(Id::Save), Some(Id::Paste) => self.click(Id::UsePaste), Some(Id::Pin) => {} Some(i) => self.click(i), None => if self.page == Page::Connect && matches!(self.view, View::Disconnected | View::Failed(..)) { self.click(Id::Primary) } },
            VK_SPACE => if let Some(i) = self.focus.filter(|i| !matches!(i, Id::Draft | Id::Paste | Id::Pin)) { self.click(i) },
            VK_ESCAPE => { if self.adding { self.adding = false; } self.focus = None; self.redraw(); }
            VK_UP => self.wheel(40.0),
            VK_DOWN => self.wheel(-40.0),
            VK_PRIOR => self.wheel(300.0),
            VK_NEXT => self.wheel(-300.0),
            _ => {}
        }
    }
}

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
/// The design's easing curve, cubic-bezier(.2, 0, 0, 1)
fn ease(x: f32) -> f32 {
    let (mut a, mut b) = (0f32, 1f32);
    for _ in 0..16 { let t = (a + b) / 2.0; let u = 1.0 - t; if 3.0 * u * u * t * 0.2 + t * t * t < x { a = t } else { b = t } }
    let t = (a + b) / 2.0;
    3.0 * (1.0 - t) * t * t + t * t * t
}
fn icon(id: u16, px: i32) -> HICON {
    unsafe { LoadImageW(Some(GetModuleHandleW(None).unwrap_or_default().into()), PCWSTR(id as usize as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR).map(|h| HICON(h.0)).unwrap_or_default() }
}
/// Gives the default browser a sign-in form that the gateway sent as a page instead of an address.
fn serve_once(page: String) -> Option<String> {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    let url = format!("http://127.0.0.1:{}/", l.local_addr().ok()?.port());
    std::thread::spawn(move || if let Ok((mut c, _)) = l.accept() {
        let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = c.read(&mut [0u8; 4096]);
        let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}", page.len());
    });
    Some(url)
}

fn xy(l: LPARAM) -> (i32, i32) { (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32) }

fn tray_menu() {
    let Some((v, owner)) = with(|a| (a.view.clone(), a.menu)) else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Open"));
        let (id, t) = match v { View::Disconnected | View::Failed(..) => (2, w!("Connect")), View::Disconnecting => (0, w!("Disconnecting")), View::Connected => (3, w!("Disconnect")), _ => (3, w!("Cancel")) };
        let _ = AppendMenuW(m, if id == 0 { MF_STRING | MF_GRAYED } else { MF_STRING }, id, t);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, 4, w!("Quit"));
        let _ = SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // The menu needs an active window to close when you click elsewhere. An invisible one takes that
        // part, so the app itself does not come to the front.
        let _ = SetForegroundWindow(owner);
        // No state is borrowed here: the menu runs its own message loop
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, owner, None).0;
        let _ = DestroyMenu(m);
        with(|a| match c { 1 => a.show(), 2 => a.connect(), 3 => a.disconnect(), 4 => a.quit(), _ => {} });
    }
}

extern "system" fn child_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { DefWindowProcW(h, m, w, l) } }

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let zero = LRESULT(0);
    let dip = |l: LPARAM| { let (x, y) = xy(l); let k = scale(h); (x as f32 / k, y as f32 / k) };
    unsafe {
        match m {
            WM_NCCALCSIZE if w.0 != 0 => {
                // The whole window is ours; a maximised one still hangs over the screen edge by its border
                if IsZoomed(h).as_bool() {
                    let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
                    let d = GetDpiForWindow(h);
                    let b = GetSystemMetricsForDpi(SM_CXSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                    let r = &mut p.rgrc[0];
                    r.left += b; r.right -= b; r.top += b; r.bottom -= b;
                }
                zero
            }
            WM_NCHITTEST => {
                let (x, y) = xy(l);
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                let k = scale(h);
                let e = (6.0 * k) as i32;
                if !IsZoomed(h).as_bool() {
                    let (lf, rt, t, b) = (x < r.left + e, x >= r.right - e, y < r.top + e, y >= r.bottom - e);
                    let c = match (lf, rt, t, b) { (true, _, true, _) => HTTOPLEFT, (_, true, true, _) => HTTOPRIGHT, (true, _, _, true) => HTBOTTOMLEFT, (_, true, _, true) => HTBOTTOMRIGHT, (true, ..) => HTLEFT, (_, true, ..) => HTRIGHT, (_, _, true, _) => HTTOP, (.., true) => HTBOTTOM, _ => 0 };
                    if c != 0 { return LRESULT(c as isize); }
                }
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                let (x, y) = (p.x as f32 / k, p.y as f32 / k);
                match with(|a| a.at(x, y)).flatten() {
                    Some(Id::Max) => LRESULT(HTMAXBUTTON as isize),
                    None if y < 52.0 => LRESULT(HTCAPTION as isize),
                    _ => LRESULT(HTCLIENT as isize),
                }
            }
            WM_NCMOUSEMOVE => { with(|a| a.set_hover((w.0 as u32 == HTMAXBUTTON).then_some(Id::Max))); let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut t); DefWindowProcW(h, m, w, l) }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => { with(|a| { a.set_hover(None); if a.chart_x.take().is_some() { a.redraw(); } }); zero }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 as u32 == HTMAXBUTTON => zero,
            WM_NCLBUTTONUP if w.0 as u32 == HTMAXBUTTON => { with(|a| a.click(Id::Max)); zero }
            // Keeps the glass when another window is active
            WM_NCACTIVATE => DefWindowProcW(h, m, WPARAM(1), LPARAM(-1)),
            WM_GETMINMAXINFO => {
                let i = &mut *(l.0 as *mut MINMAXINFO);
                let k = scale(h);
                i.ptMinTrackSize = POINT { x: (MIN_W.get() * k) as i32, y: (MIN.1 * k) as i32 };
                zero
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let done = with(|a| a.paint(dc)).is_some();
                let _ = EndPaint(h, &ps);
                if !done { let _ = InvalidateRect(Some(h), None, false); }
                zero
            }
            WM_SIZE => { with(|a| { if a.open && a.anim.is_none() { a.layout_child(); } a.redraw(); }); zero }
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                with(|a| { a.gfx = None; if a.open { a.layout_child(); } a.redraw(); });
                zero
            }
            WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => {
                let c = with(|a| match a.hover { Some(Id::Paste | Id::Pin | Id::Draft) => IDC_IBEAM, None | Some(Id::Chart | Id::LogBox | Id::Min | Id::Close) => IDC_ARROW, _ => IDC_HAND }).unwrap_or(IDC_ARROW);
                SetCursor(LoadCursorW(None, c).ok());
                LRESULT(1)
            }
            WM_MOUSEMOVE => {
                let (x, y) = dip(l);
                with(|a| {
                    if let Some(i @ (Id::Paste | Id::Pin | Id::Draft)) = a.down { return a.place(i, x, true); }
                    let id = a.at(x, y);
                    a.set_hover(id);
                    let c = (id == Some(Id::Chart)).then_some(x);
                    if a.chart_x != c { a.chart_x = c; a.redraw(); }
                });
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                zero
            }
            WM_LBUTTONDOWN => {
                let (x, y) = dip(l);
                let _ = SetFocus(Some(h));
                SetCapture(h);
                with(|a| {
                    let id = a.at(x, y);
                    a.down = id;
                    a.keys = false;
                    if let Some(i @ (Id::Paste | Id::Pin | Id::Draft)) = id { a.place(i, x, false); a.focus = id; } else { a.focus = None; }
                    a.redraw();
                });
                zero
            }
            WM_LBUTTONUP => {
                let (x, y) = dip(l);
                // Releasing the capture clears `down`, so it is read first
                let d = with(|a| a.down.take()).flatten();
                let _ = ReleaseCapture();
                with(|a| { if let Some(id) = a.at(x, y).filter(|i| Some(*i) == d) { a.click(id); } a.redraw(); });
                zero
            }
            WM_CAPTURECHANGED => { with(|a| a.down = None); zero }
            WM_MOUSEWHEEL => { with(|a| a.wheel((w.0 >> 16) as i16 as f32 / 120.0 * 60.0)); zero }
            WM_KEYDOWN => { with(|a| a.key(VIRTUAL_KEY(w.0 as u16))); zero }
            WM_CHAR => { if let Some(c) = char::from_u32(w.0 as u32) { with(|a| { if edit::ctrl() && !c.is_alphanumeric() { return; } if !c.is_control() { if let Some(e) = a.field() { e.char(c); a.edited(); } } }); } zero }
            WM_TIMER => {
                with(|a| match w.0 { T_REVEAL => a.reveal(), T_ANIM => a.animate(), T_TICK => a.tick(), T_QUIT => a.end(), T_UPDATE => a.daily(), _ => {} });
                zero
            }
            WM_MSG => {
                let p = l.0 as *mut Msg;
                // Closing the browser can deliver messages early: put them back in the queue
                if APP.with(|a| a.try_borrow_mut().is_err()) { if PostMessageW(Some(h), m, w, l).is_err() { drop(Box::from_raw(p)); } return zero; }
                let msg = *Box::from_raw(p);
                with(|a| a.message(msg));
                zero
            }
            WM_TRAY => {
                match l.0 as u32 { WM_LBUTTONUP | WM_LBUTTONDBLCLK => { with(|a| a.show()); } WM_RBUTTONUP => tray_menu(), _ => {} }
                zero
            }
            WM_SHOW => { with(|a| a.show()); zero }
            WM_LEAVE => { with(|a| a.quit()); zero }
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 1 && c.cbData < 65536 {
                    let s = String::from_utf8_lossy(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize)).into_owned();
                    with(|a| if a.external && a.view == View::Signin { a.callback(&s); a.show(); });
                }
                LRESULT(1)
            }
            WM_CLOSE => { with(|a| a.hide()); zero }
            // The taskbar button and Windows shortcuts minimise this way
            WM_SYSCOMMAND if w.0 & 0xfff0 == SC_MINIMIZE as usize => { with(|a| a.hide()); zero }
            WM_ENDSESSION => { if w.0 != 0 { config::release_links(); } zero }
            WM_DESTROY => { PostQuitMessage(0); zero }
            // Explorer restarted: the tray icon has to be added again
            _ if m == TASKBAR.with(|t| t.get()) && m != 0 => { with(|a| { a.tray_on = None; a.tray(true) }); zero }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
thread_local! { static TASKBAR: Cell<u32> = const { Cell::new(0) }; }

fn main() -> Result<()> {
    unsafe {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let cb = args.iter().find(|a| a.starts_with("globalprotectcallback:"));
        // A separate data folder (used for tests) also means a separate instance
        let name = wide(&std::env::var("VPN_CONNECT_DATA").map_or("VpnConnectWindow".into(), |d| format!("VpnConnectWindow-{}", d.replace(['\\', '/', ':'], "_"))));
        let class = PCWSTR(name.as_ptr());
        let _one = CreateMutexW(None, false, class)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(class, None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                match cb {
                    Some(s) => { let d = COPYDATASTRUCT { dwData: 1, cbData: s.len() as u32, lpData: s.as_ptr() as _ }; SendMessageW(h, WM_COPYDATA, None, Some(LPARAM(&d as *const _ as isize))); }
                    None => { let _ = PostMessageW(Some(h), WM_SHOW, WPARAM(0), LPARAM(0)); }
                }
            }
            return Ok(());
        }
        config::release_links();
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
        let i: HINSTANCE = GetModuleHandleW(None)?.into();
        TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        RegisterClassExW(&WNDCLASSEXW { cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(proc), hInstance: i, lpszClassName: class, hIcon: icon(1, 32), hIconSm: icon(1, 16), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(child_proc), hInstance: i, lpszClassName: w!("VpnConnectPage"), hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0), ..Default::default() });
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("VPN Connect"), WS_OVERLAPPEDWINDOW & !WS_SYSMENU | WS_CLIPCHILDREN, CW_USEDEFAULT, 0, 480, 600, None, None, Some(i), None)?;
        WND.store(h.0 as isize, SeqCst);
        let k = scale(h);
        let wa = work_area(h);
        let (w, ht) = ((MIN.0 * k).round() as i32, ((MIN.1 * k).round() as i32).min(wa.bottom - wa.top));
        SetWindowPos(h, None, wa.left + (wa.right - wa.left - w) / 2, wa.top + (wa.bottom - wa.top - ht) / 2, w, ht, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)?;
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        // Glass, rounded corners, and no system title bar painted behind ours (0xFFFFFFFE means none)
        for (a, v) in [(DWMWA_SYSTEMBACKDROP_TYPE, 3i32), (DWMWA_WINDOW_CORNER_PREFERENCE, 2), (DWMWA_CAPTION_COLOR, -2)] { let _ = DwmSetWindowAttribute(h, a, &v as *const _ as _, 4); }
        let child = CreateWindowExW(WINDOW_EX_STYLE(0), w!("VpnConnectPage"), None, WS_CHILD | WS_CLIPCHILDREN, 0, 0, 10, 10, Some(h), None, Some(i), None)?;
        let menu = CreateWindowExW(WS_EX_TOOLWINDOW, w!("VpnConnectPage"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(i), None)?;
        let cfg = Config::load();
        let mut app = App {
            h, child, menu, gfx: None, page: Page::Connect, view: View::Disconnected, hover: None, down: None, focus: None, keys: false, scroll: 0.0, max_scroll: 0.0,
            paste: Edit { secret: true, ..Default::default() }, pin: Edit::default(), draft: Edit::default(), draft_bad: false, adding: false, external: false, page_host: String::new(),
            base_w: MIN.0, open: false, before: RECT::default(), anim: None, hits: vec![], status: Status::default(), speed: VecDeque::new(), sample: Default::default(), last: None, latency: None, ticks: 0,
            log: VecDeque::new(), chart_x: None, gen: 0, stage: Stage::Gateway, gateway: String::new(), start: None, browser: None, link: None, quitting: false, update: update::State::Unknown, tray_on: None, cfg,
        };
        let pin = app.cfg.server().pin.clone();
        app.pin.set(&pin);
        app.tray(true);
        update::tidy();
        app.timer(T_UPDATE, 8000);
        #[cfg(feature = "demo")]
        demo(&mut app);
        APP.with(|a| *a.borrow_mut() = Some(app));
        if !args.iter().any(|a| a == "--tray") { let _ = ShowWindow(h, SW_SHOWNORMAL); } else { with(|a| a.slim()); }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
        APP.with(|a| *a.borrow_mut() = None);
        Ok(())
    }
}

/// Puts the window into a fixed state for pictures, with made-up figures.
#[cfg(feature = "demo")]
fn demo(a: &mut App) {
    let Ok(d) = std::env::var("VPN_CONNECT_DEMO") else { return };
    if d != "first-run" && a.cfg.servers.is_empty() { a.cfg.servers.push(config::Server { host: "vpn.example.com".into(), ..Default::default() }); }
    a.status = Status { host: a.cfg.server().host.clone(), user: "me@example.com".into(), address: "10.20.30.40".into(), since: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 754, transport: "ESP over UDP".into(), cipher: "AES-256-GCM".into(), ..Default::default() };
    for l in ["POST /ssl-vpn/prelogin.esp: 200, SAML REDIRECT", "Sign-in needs you, window expanded", "Sign-in accepted, status 1", "prelogin-cookie [redacted]", "Browser closed, memory released", "POST /ssl-vpn/login.esp: 512, auth-failed"] { a.log.push_back((0, l.into())); }
    match d.as_str() {
        "checking" => a.view = View::Checking,
        "connecting" => a.view = View::Connecting(1),
        "connected" => a.view = View::Connected,
        "refused" => a.view = View::Failed("Sign-in refused", "Microsoft accepted your sign-in, but the gateway did not. Sign in again to get a new one-time pass.".into()),
        "external" => { a.view = View::Signin; a.external = true; }
        "servers" => a.page = Page::Servers,
        "servers2" => { a.page = Page::Servers; a.adding = true; a.draft_bad = true; a.draft.set("not a host"); a.cfg.servers.push(config::Server { host: "vpn.example.com".into(), ..Default::default() }); }
        "log" => a.page = Page::Log,
        "settings" => { a.page = Page::Settings; a.cfg.known = true; }
        "stats" => {
            a.page = Page::Stats;
            a.view = View::Connected;
            for i in 0..60 { let t = i as f32; a.speed.push_back((22.0 + 14.0 * (t / 7.0).sin() + 6.0 * (t / 2.3).cos(), 5.0 + 3.0 * (t / 5.0).cos())); }
            a.sample = stats::Sample { rx: 412_000_000, tx: 38_000_000, mtu: 1400, dns: Some([10, 20, 0, 53].into()), routes: "14 networks".into() };
            a.latency = Some(Some(18));
        }
        _ => {}
    }
}

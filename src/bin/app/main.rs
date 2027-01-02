//! VPN Connect: the window, the tray icon and what happens when.
#![windows_subsystem = "windows"]
mod browser;
mod config;
mod edit;
mod flow;
mod gfx;
mod history;
mod http;
mod keys;
mod link;
mod motion;
mod net;
mod pop;
mod stats;
mod toast;
mod ui;
mod update;

use browser::Browser;
use config::{Close, Config, Limit};
use edit::Edit;
use flow::{Fail, Ready, Stage};
use gfx::{Gfx, R};
use history::Session;
use motion::{glide, Motion};
use pop::{Act, Look, Pop, Pops};
use std::{cell::{Cell, RefCell}, collections::VecDeque, sync::{atomic::{AtomicIsize, Ordering::SeqCst}, Arc}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use ui::{Hit, Id, Page, P};
use vpn_core::{pipe::Pipe, proto::{self, Event, Failure, Phase, Request, Secret, Status}, saml::{self, Start}, wide};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, Media::Audio::*, System::{Com::*, DataExchange::COPYDATASTRUCT, LibraryLoader::*, Threading::*}, UI::{Controls::{MARGINS, WM_MOUSELEAVE}, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*}}};

/// How much of the design's own colour lies over Windows' blur.
pub const TINT: f32 = 0.7;
const MIN: (f32, f32) = (480.0, 600.0);
const PANEL: f32 = 500.0;
const WM_MSG: u32 = WM_APP;
const WM_TRAY: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
/// Sent by the installer before it replaces or removes files.
const WM_LEAVE: u32 = WM_APP + 3;
/// Setup run by hand asks whether the VPN is wanted (1 yes, 2 no), and afterwards, with w = 1, for it to come back.
const WM_RESUME: u32 = WM_APP + 4;
const T_REVEAL: usize = 1;
const T_ANIM: usize = 2;
const T_TICK: usize = 3;
const T_QUIT: usize = 4;
const T_UPDATE: usize = 5;
const T_RETRY: usize = 6;
const T_WARN: usize = 7;
const T_QUIET: usize = 8;
const T_COUNT: usize = 9;
const T_NET: usize = 10;
const T_POP: usize = 11;
const T_PROBE: usize = 12;

#[derive(Clone, PartialEq, Debug)]
pub enum View { Disconnected, Checking, Signin, Connecting(u8), Connected, Waiting, Disconnecting, Failed(&'static str, String) }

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
    /// For the VPN with this address: what to say if Windows blocks its traffic
    Blocked(String, Option<String>),
    Forgotten(u32, bool),
    Network,
    Checked(bool, std::result::Result<Option<update::Release>, String>),
    Got(f32),
    Approve,
    Installing,
    Updated(std::result::Result<bool, String>),
    /// A notification or its button
    Clicked(String),
}

static WND: AtomicIsize = AtomicIsize::new(0);
/// Hands a result to the window from any thread.
pub fn post(m: Msg) {
    let p = Box::into_raw(Box::new(m));
    let h = HWND(WND.load(SeqCst) as _);
    unsafe { if PostMessageW(Some(h), WM_MSG, WPARAM(0), LPARAM(p as isize)).is_err() { drop(Box::from_raw(p)); } }
}

/// `at` runs from 0 to 1.
struct Anim { from: RECT, to: RECT, last: Option<Instant>, at: f32, open: bool }

/// What is about to be deleted, and the words to ask with
pub struct Doubt { pub id: Id, pub title: &'static str, pub text: String, pub yes: &'static str }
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
    pub motion: Motion,
    /// When the app started, the page changed, the heading changed, anything was said, the chart moved
    pub born: Instant,
    pub turned: Instant,
    pub headed: Instant,
    pub said: Instant,
    pub moved: Instant,
    drawn: Page,
    /// The figures that change every second
    live: R,
    pub sample: stats::Sample,
    last: Option<(Instant, u64, u64)>,
    pub latency: Option<Option<u32>>,
    ticks: u32,
    /// Connected, but Windows lets nothing through: why, in words. And how often that was looked at.
    pub blocked: Option<String>,
    probes: u32,
    /// Each line with the width it was measured for and its height there
    pub log: VecDeque<(Cell<(f32, f32)>, String)>,
    pub chart_x: Option<f32>,
    gen: u32,
    stage: Stage,
    gateway: String,
    start: Option<Start>,
    browser: Option<Browser>,
    /// The sign-in page has loaded
    loaded: bool,
    link: Option<Arc<Pipe>>,
    quitting: bool,
    /// The connection should be up: keep trying until the person says otherwise
    want: bool,
    /// This attempt was not started by the person
    auto: bool,
    tries: u32,
    /// Since when it has been trying, for the limit in Settings
    began: Option<Instant>,
    /// When notifications about a lost connection came, and until when the app keeps quiet by itself
    drops: Vec<u64>,
    hush: u64,
    session: Option<Session>,
    /// Past sessions, only in memory while their page is in use
    pub past: Option<Vec<Session>>,
    pub history: bool,
    pub sure: bool,
    /// Since the connection was last up: is it missing, was it up before, and does the person know
    outage: bool,
    lost: bool,
    told: bool,
    online: bool,
    /// The network the connection runs over, and the one in use now
    base: Option<net::Way>,
    place: Option<net::Way>,
    /// The network was gone for a moment. Then: the old connection is being closed to make a new one.
    cut: bool,
    renewing: bool,
    pub why: String,
    pub next: Option<Instant>,
    /// When the pause before the next attempt began
    rested: Instant,
    /// openconnect rests until then
    pause: Option<Instant>,
    pub update: update::State,
    /// The files are being replaced, so nothing may connect. Then whether the VPN was on before.
    pub updating: bool,
    pub was_on: bool,
    /// When it last looked for an update by itself
    looked: u64,
    tray_on: Option<bool>,
    /// Hidden or minimised, with everything for drawing given back
    asleep: bool,
    pops: Option<Pops>,
    /// A shortcut was pressed, so its outcome is shown whatever the settings say
    asked: bool,
    /// The question before closing (or, with `leaving`, quitting) and its tick
    pub asking: bool,
    pub leaving: bool,
    /// The same question before something is deleted
    pub doubt: Option<Doubt>,
    pub ticked: bool,
    /// The snooze that was chosen, in minutes, and since when
    pub napped: (u32, Instant),
    /// The snooze menu is open
    pub naps: bool,
    pub tab: u8,
    pub tabbed: Instant,
    /// The shortcut that waits for its new keys, which ones another program has, and what is wrong
    pub rec: Option<usize>,
    pub taken: [bool; 3],
    pub key_note: String,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static MIN_W: Cell<f32> = const { Cell::new(MIN.0) };
}
/// Windows calls back into the window during some calls; those nested calls find the state in use and are skipped.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> { APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f))) }

/// Without Windows' own opening and closing animation, one window can replace another unseen.
fn plain_swap(h: HWND, on: bool) { unsafe { let _ = DwmSetWindowAttribute(h, DWMWA_TRANSITIONS_FORCEDISABLED, &(on as i32) as *const _ as _, 4); } }

fn work_area(h: HWND) -> RECT {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m); }
    m.rcWork
}
fn scale(h: HWND) -> f32 { unsafe { GetDpiForWindow(h).max(96) as f32 / 96.0 } }

impl App {
    fn k(&self) -> f32 { scale(self.h) }
    fn redraw(&self) { unsafe { let _ = InvalidateRect(Some(self.h), None, false); } }
    fn redraw_part(&self, a: R) {
        let k = self.k();
        let c = RECT { left: (a.x * k).floor() as i32 - 1, top: (a.y * k).floor() as i32 - 1, right: ((a.x + a.w) * k).ceil() as i32 + 1, bottom: ((a.y + a.h) * k).ceil() as i32 + 1 };
        unsafe { let _ = InvalidateRect(Some(self.h), Some(&c), false); }
    }
    /// Whether the next screen refresh needs a new frame.
    fn moving(&self) -> bool { (self.anim.is_some() || self.motion.moving()) && self.visible() || self.pops.as_ref().is_some_and(|p| p.motion.moving()) }
    fn step(&mut self) {
        if self.pops.as_ref().is_some_and(|p| p.motion.moving()) { self.paint_pops(); }
        if self.anim.is_some() { self.animate(); }
        for a in self.motion.take() { self.redraw_part(a); }
    }
    fn size(&self) -> (f32, f32) { let mut r = RECT::default(); unsafe { let _ = GetClientRect(self.h, &mut r); } let k = self.k(); (r.right as f32 / k, r.bottom as f32 / k) }
    pub fn split(&self) -> bool { self.open || self.anim.is_some() }
    pub fn waiting(&self) -> String {
        if !self.online { return "Waiting for a network connection.".into(); }
        if let Some(b) = &self.blocked { return b.clone(); }
        match self.next {
            Some(_) => {
                let left = match (self.cfg.limit, self.began) {
                    (Limit::Attempts, _) => format!(" This is attempt {} of {}.", self.tries.max(1), self.cfg.attempts),
                    (Limit::Minutes, Some(t)) => format!(" The app stops trying at {}.", history::clock((now() + self.cfg.minutes as u64 * minute()).saturating_sub(t.elapsed().as_secs()))),
                    _ => String::new(),
                };
                format!("{}{left}", self.why)
            }
            _ => self.why.clone(),
        }
    }
    /// The line about the next attempt, whether the app makes it or openconnect.
    pub fn countdown(&self) -> Option<String> {
        if self.view != View::Waiting || !self.online || self.blocked.is_some() { return None; }
        if self.renewing { return Some("Connecting again".into()); }
        let s = self.next.or(self.pause).map_or(0, |t| t.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000));
        Some(if s > 0 { format!("Next attempt in {}:{:02}", s / 60, s % 60) } else { "Trying now".into() })
    }
    /// How much of that pause is over, from 0 to 1
    fn waited(&self) -> f32 {
        let Some(t) = self.next.or(self.pause) else { return 1.0 };
        let all = t.saturating_duration_since(self.rested).as_secs_f32();
        if all <= 0.0 { 1.0 } else { (self.rested.elapsed().as_secs_f32() / all).min(1.0) }
    }
    pub fn uptime(&self) -> String {
        let s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()).saturating_sub(self.status.since);
        format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
    fn note(&mut self, s: impl Into<String>) {
        let s = s.into();
        #[cfg(feature = "demo")]
        { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(config::dir().join("log.txt")) { let _ = writeln!(f, "{:.1} {s}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() % 1000.0); } }
        if self.log.len() >= 500 { self.log.pop_front(); }
        self.log.push_back((Default::default(), proto::redact(&s, &[])));
        if self.page == Page::Log { self.redraw(); }
    }
    fn timer(&self, id: usize, ms: u32) { unsafe { SetTimer(Some(self.h), id, ms, None); } }
    fn stop(&self, id: usize) { unsafe { let _ = KillTimer(Some(self.h), id); } }
    fn visible(&self) -> bool { unsafe { IsWindowVisible(self.h).as_bool() && !IsIconic(self.h).as_bool() } }

    fn go(&mut self, v: View) {
        if self.view == v { return; }
        #[cfg(feature = "demo")]
        self.note(format!("VIEW {v:?}"));
        let old = std::mem::replace(&mut self.view, v);
        self.said = Instant::now();
        if std::mem::discriminant(&old) != std::mem::discriminant(&self.view) && !matches!((&old, &self.view), (View::Signin, View::Checking) | (View::Checking, View::Signin)) { self.headed = self.said; }
        self.stop(T_REVEAL);
        if self.view != View::Waiting { self.stop(T_RETRY); (self.next, self.pause) = (None, None); }
        if !matches!(self.view, View::Connected | View::Waiting) { self.blocked = None; self.stop(T_PROBE); }
        if self.view == View::Connected {
            self.want = self.cfg.retry;
            self.auto = false;
            self.speed.clear();
            self.last = None;
            self.latency = None;
            self.ticks = 0;
            self.sample = Default::default();
            self.enter();
            self.probes = 0;
            self.timer(T_PROBE, 2000);
            if self.visible() { self.timer(T_TICK, 1000); }
        } else { self.stop(T_TICK); }
        self.tell(old);
        self.tray(true);
        #[cfg(feature = "demo")]
        self.note(format!("ICON {}", self.sign().1));
        self.redraw();
    }

    // ---- notifications ----
    fn tell(&mut self, old: View) {
        // What the last one said is over
        if !matches!(self.view, View::Checking | View::Connecting(_) | View::Waiting | View::Disconnecting) { toast::clear("state"); self.unpop(pop::STATE); }
        match self.view.clone() {
            // Whoever heard of the problem also hears that it is over
            View::Connected => { let t = self.told; let _ = self.toast(if self.lost { "Connected again" } else { "Connected" }, &self.status.host.clone(), t); }
            View::Failed(t, d) => { self.toast(t, &d, true); }
            View::Disconnected if matches!(old, View::Connected | View::Disconnecting) => { self.toast("Disconnected", "The VPN is off.", old == View::Connected); }
            View::Disconnected if self.asked => { self.toast("Disconnected", "The VPN is off.", false); }
            View::Disconnected => {}
            View::Waiting if !self.outage => {
                self.outage = true;
                self.lost = old == View::Connected;
                // At startup the network often needs a moment, a change of Wi-Fi takes seconds, and Silent mode leaves out what mends itself
                if self.lost && !self.cfg.silent && !self.renewing { self.warn(); } else { self.timer(T_WARN, 30000); }
                return;
            }
            _ => return,
        }
        self.stop(T_WARN);
        (self.outage, self.lost, self.told, self.asked) = (false, false, false, false);
    }
    fn warn(&mut self) {
        self.stop(T_WARN);
        // Once the quiet is over this comes back, if the VPN is still down
        if !self.outage || self.told || self.quiet() > now() { return; }
        if self.lost {
            let (t, half) = (now(), 30 * minute());
            self.drops.retain(|d| t.saturating_sub(*d) < half);
            self.drops.push(t);
            let n = self.drops.len();
            if n >= 3 && self.toast("VPN keeps dropping", &format!("{n} times in half an hour. The app keeps reconnecting, but says nothing more about it until {}.", history::clock(t + half)), true) {
                self.drops.clear();
                self.hush = t + half;
                return self.arm();
            }
        }
        self.told = true;
        let why = if self.online { self.why.clone() } else { "There is no network.".into() };
        self.toast(if self.lost { "VPN connection lost" } else { "VPN not connected yet" }, &format!("{why} The app keeps trying to connect."), true);
    }
    /// Looks whether Windows lets anything into the VPN. Another VPN's kill switch blocks everything but itself, and then
    /// this one is connected but useless.
    fn probe(&mut self) {
        self.stop(T_PROBE);
        if self.link.is_none() || self.renewing || !matches!(self.view, View::Connected | View::Waiting) { return; }
        let a = self.status.address.clone();
        std::thread::spawn(move || { let b = stats::blocked(&a); post(Msg::Blocked(a, b)); });
    }
    fn probed(&mut self, address: String, now: Option<String>) {
        if self.link.is_none() || self.renewing || address != self.status.address || !matches!(self.view, View::Connected | View::Waiting) { return; }
        self.probes += 1;
        // A kill switch may take a few seconds to notice a new VPN. After that only a change of network is a reason to look again.
        if now.is_some() { self.timer(T_PROBE, 5000); } else if self.probes < 4 { self.timer(T_PROBE, 6000); }
        if now == self.blocked { return; }
        let was = std::mem::replace(&mut self.blocked, now).is_some();
        self.said = Instant::now();
        match self.blocked.clone() {
            Some(t) => {
                self.note(format!("Traffic is blocked. {t}"));
                if !was && self.quiet() <= crate::now() { self.toast("VPN traffic is blocked", &t, true); self.told |= self.outage; }
            }
            None => {
                self.note("Windows lets traffic into the VPN again");
                if self.view == View::Connected { toast::clear("state"); self.unpop(pop::STATE); let h = self.status.host.clone(); self.toast("Connected again", &h, true); }
            }
        }
        if !was || self.blocked.is_none() { self.headed = self.said; }
        self.tray(true);
        self.redraw();
    }
    fn front(&self) -> bool { self.visible() && unsafe { GetForegroundWindow() } == self.h }
    /// Nothing is shown while the app itself is in front, because it says the same.
    fn toast(&mut self, title: &str, text: &str, problem: bool) -> bool {
        if self.quitting || self.updating || self.front() { return false; }
        // Snoozing holds back everything but the end of the attempts, which needs someone
        if !self.asked && (!self.cfg.notify || self.cfg.silent && !problem || self.quiet() > now() && !matches!(self.view, View::Failed(..))) { return false; }
        #[cfg(feature = "demo")]
        self.note(format!("TOAST {title} | {text}"));
        #[cfg(feature = "demo")]
        if std::env::var_os("VPN_CONNECT_TOAST").is_none() { return true; }
        let update = title == "Update available";
        let trouble = problem && (self.blocked.is_some() || matches!(self.view, View::Failed(..) | View::Waiting));
        // What matters also goes into Windows' own list, for whoever is away or has Do Not Disturb on
        if update { toast::keep("update", title, text, Some(("Update", "update"))); }
        else if trouble {
            toast::keep("state", title, text, match self.view {
                View::Failed("Sign-in needed", _) => Some(("Sign in", "connect")),
                View::Failed(..) => Some(("Try again", "connect")),
                View::Connected => None,
                _ => Some(("Snooze for 1 hour", "snooze")),
            });
        }
        if pop::held() && !self.asked { return true; }
        let usual = pop::usual();
        let mut p = Pop::new(if update { pop::UPDATE } else { pop::STATE }, Look::Good, title, text, usual);
        match self.view {
            _ if update => { p.look = Look::News; p.acts = vec![("Update", Act::Update), ("Later", Act::Later)]; p.stay(3.0 * usual); }
            View::Failed("Sign-in needed", _) => { p.look = Look::Key; p.acts = vec![("Sign in", Act::Connect), ("Later", Act::Later)]; p.stay(4.0 * usual); }
            View::Failed(..) => { p.look = Look::Bad; p.acts = vec![("Try again", Act::Connect)]; p.stay(4.0 * usual); }
            View::Waiting => {
                p.look = Look::Bad;
                p.live = title != "VPN keeps dropping" && self.blocked.is_none();
                p.acts = vec![("Reconnect", Act::Hurry)];
                if p.live || self.blocked.is_some() { p.acts.push(("Snooze", Act::Snooze)); }
                p.stay(3.0 * usual);
            }
            View::Connected => if self.blocked.is_some() { p.look = Look::Bad; p.stay(4.0 * usual); },
            _ => p.look = Look::Off,
        }
        self.pop(p);
        if trouble { unsafe { let _ = PlaySoundW(w!("Notification.Default"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT); } }
        true
    }
    /// The answer to a shortcut. It shows even while notifications are off, because someone waits for it.
    fn answer(&mut self, look: Look, title: &str, text: &str) {
        if self.front() { return; }
        #[cfg(feature = "demo")]
        self.note(format!("ANSWER {title} | {text}"));
        #[cfg(feature = "demo")]
        if std::env::var_os("VPN_CONNECT_TOAST").is_none() { return; }
        // Until the outcome takes its place
        let secs = if look == Look::Busy { 60.0 } else { pop::usual() };
        self.pop(Pop::new(pop::STATE, look, title, text, secs));
    }
    fn pop_timer(&self, ms: u32) { self.timer(T_POP, ms); }
    /// The last notification is gone.
    fn trim(&mut self) {
        self.stop(T_POP);
        if self.asleep && self.browser.is_none() { unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); } }
    }
    fn nap(&mut self, minutes: u32) { let t = now() + minutes as u64 * minute(); self.snooze(t); self.napped.0 = minutes; }
    /// The snooze going on now, in minutes. 0 if there is none, or it was not chosen by length.
    pub fn chosen(&self) -> u32 { if self.snoozed().is_some() { self.napped.0 } else { 0 } }

    // ---- shortcuts ----
    /// Asks Windows for the shortcuts, or gives them back.
    fn bind(&mut self, on: bool) {
        for (i, k) in self.cfg.keys.iter().enumerate() {
            unsafe {
                let _ = UnregisterHotKey(Some(self.h), i as i32 + 1);
                self.taken[i] = on && self.cfg.shortcuts && RegisterHotKey(Some(self.h), i as i32 + 1, HOT_KEY_MODIFIERS(k.with) | MOD_NOREPEAT, k.key).is_err();
            }
        }
    }
    /// While new keys are being chosen, the old ones must reach the window like any other.
    fn record(&mut self, i: Option<usize>) {
        if self.rec == i { return; }
        self.rec = i;
        self.key_note.clear();
        self.bind(i.is_none());
        self.redraw();
    }
    fn choose(&mut self, k: VIRTUAL_KEY) {
        let Some(i) = self.rec else { return };
        let Some(new) = keys::pressed(k) else { return };
        if k == VK_ESCAPE && new.with == 0 { return self.record(None); }
        let others: Vec<_> = ["Connect", "Disconnect", "Quit"].into_iter().enumerate().filter(|o| o.0 != i).map(|(n, t)| (self.cfg.keys[n], t)).collect();
        if let Some(why) = keys::refuse(new, &others) { self.key_note = why; return self.redraw(); }
        let old = std::mem::replace(&mut self.cfg.keys[i], new);
        self.bind(true);
        if self.taken[i] {
            self.cfg.keys[i] = old;
            self.bind(false);
            self.key_note = format!("Another program uses {}. Choose other keys.", keys::names(new).join("+"));
        } else {
            self.cfg.save();
            self.rec = None;
            self.key_note.clear();
        }
        self.redraw();
    }
    fn shortcut(&mut self, n: usize) {
        self.note(format!("Shortcut: {}", ["connect", "disconnect", "quit"][n.min(2)]));
        let host = self.cfg.server().host.clone();
        if n >= 2 { return self.leaving(); }
        if self.updating { return self.answer(Look::Busy, "Updating", "This takes a few seconds."); }
        if self.view == View::Disconnecting { return self.answer(Look::Busy, "Disconnecting", &host); }
        if n == 1 {
            if !self.wanted() { return self.answer(Look::Off, "Not connected", "The VPN is off."); }
            self.asked = true;
            self.disconnect();
            if self.view == View::Disconnecting { self.answer(Look::Busy, "Disconnecting", &host); }
            return;
        }
        match self.view {
            View::Connected => { let t = format!("{host}, since {}", history::clock(self.status.since)); return self.answer(Look::Good, "Already connected", &t); }
            View::Signin => return self.show(),
            View::Waiting => self.hurry(),
            View::Disconnected | View::Failed(..) => { self.connect(); if self.cfg.servers.is_empty() { return; } }
            _ => {}
        }
        self.asked = true;
        self.answer(Look::Busy, "Connecting", &host);
    }

    // ---- closing ----
    /// The window's X, Alt+F4 or the taskbar's own menu.
    fn shut(&mut self) {
        if self.asking { return; }
        match self.cfg.close {
            Close::Tray => self.hide(),
            Close::Quit => self.leaving(),
            Close::Ask => { if !self.visible() { self.show(); } self.question(false); }
        }
    }
    /// Quit was chosen: ask first, unless that was switched off.
    fn leaving(&mut self) {
        if self.quitting || self.updating { return; }
        if !self.cfg.ask { return self.quit(); }
        self.show();
        self.question(true);
    }
    fn question(&mut self, leaving: bool) {
        (self.asking, self.leaving, self.ticked, self.doubt) = (true, leaving, !leaving, None);
        (self.focus, self.keys, self.naps) = (None, false, false);
        self.record(None);
        self.redraw();
    }
    /// Asks before deleting. The words stay as they are while the question fades out.
    fn doubt(&mut self, id: Id) {
        let s = self.cfg.server();
        let (title, text, yes) = match id {
            Id::Forget | Id::Toggle(_) => {
                let n = self.cfg.saved().len();
                let whose = if n > 1 { format!("This deletes the saved sign-ins of {n} accounts. ") } else { String::new() };
                let more: &str = if id == Id::Forget { "You will sign in to Microsoft again the next time you connect." } else { "You will sign in to Microsoft every time you connect." };
                (if n > 1 { "Forget your sign-ins?" } else { "Forget your sign-in?" }, whose + more, if id == Id::Forget { "Forget" } else { "Switch off" })
            }
            Id::Remove => ("Remove this server?", format!("{} leaves your list{}.", s.host, if s.accounts.iter().any(|a| a.id != 0) { ", with the saved sign-ins of its other accounts" } else { "" }), "Remove"),
            Id::DropAccount(n) => {
                let Some(a) = s.accounts.get(n) else { return };
                let shared = self.cfg.servers.iter().flat_map(|s| &s.accounts).filter(|b| b.id == a.id).count() > 1;
                ("Remove this account?", format!("{} leaves this server{}.", a.name(), if shared { "" } else { ", and its saved sign-in is deleted" }), "Remove")
            }
            _ => ("Clear history?", "This deletes the list of past sessions for good.".into(), "Clear"),
        };
        self.question(true);
        self.doubt = Some(Doubt { id, title, text, yes });
    }
    /// Until when notifications are held back, by the person or by the app itself.
    pub fn quiet(&self) -> u64 { self.cfg.snooze.max(self.hush) }
    pub fn snoozed(&self) -> Option<u64> { Some(self.quiet()).filter(|t| *t > now()) }
    fn arm(&self) { if let Some(t) = self.snoozed() { self.timer(T_QUIET, ((t - now()).min(86400 * 2) * 1000 + 500) as u32); } }
    fn snooze(&mut self, until: u64) {
        (self.cfg.snooze, self.hush) = (until, 0);
        self.napped = (0, Instant::now());
        self.cfg.save();
        self.note(if until > 0 { format!("Notifications snoozed until {}", history::clock(until)) } else { "Notifications are on again".into() });
        if until > 0 { self.arm(); } else { self.awake(); }
        self.redraw();
    }
    /// The quiet is over.
    fn awake(&mut self) {
        self.stop(T_QUIET);
        if self.snoozed().is_some() { return self.arm(); }
        if self.outage { self.warn(); }
        self.redraw();
    }
    fn fail(&mut self, t: &'static str, d: impl Into<String>) {
        let d = d.into();
        self.close_browser();
        self.leave(&d, true);
        self.note(format!("{t}: {d}"));
        // The service stops for the new version
        if self.updating { return self.go(View::Disconnected); }
        if self.want && !self.quitting && !matches!(t, "Sign-in refused" | "Sign-in needed") { return self.again(d); }
        self.halt(t, d);
    }
    fn halt(&mut self, t: &'static str, d: String) {
        self.want = false;
        self.auto = false;
        self.page = Page::Connect;
        self.go(View::Failed(t, d));
    }

    // ---- history ----
    /// The connection is up: a new session, unless a short interruption just ended.
    fn enter(&mut self) {
        if self.session.is_some() { return; }
        let start = if self.status.since > 0 { self.status.since } else { now() };
        let s = Session { server: self.cfg.server().host.clone(), user: self.status.user.clone(), start, end: now(), day: history::day(start), ..Default::default() };
        history::keep(&s);
        self.session = Some(s);
        self.timer(T_COUNT, 2000);
    }
    /// Windows forgets the figures together with the adapter, so they are noted as it goes.
    fn count(&mut self) {
        self.timer(T_COUNT, 30000);
        let Some(s) = &mut self.session else { return self.stop(T_COUNT) };
        if let Some(n) = stats::sample(&self.status.address, &self.sample, false) {
            (s.rx, s.tx) = (s.rx.max(n.rx), s.tx.max(n.tx));
            self.sample = n;
        }
        let t = now();
        // Written every five minutes, in case the PC loses power
        if t.saturating_sub(s.end) >= 300 { s.end = t; history::keep(s); }
    }
    fn leave(&mut self, how: &str, lost: bool) {
        if self.session.is_none() { return; }
        self.count();
        self.stop(T_COUNT);
        let Some(mut s) = self.session.take() else { return };
        (s.end, s.how, s.lost) = (now(), how.into(), lost);
        history::add(&s);
        if let Some(v) = &mut self.past { v.push(s); }
    }
    /// The session under way, up to this moment.
    pub fn current(&self) -> Option<Session> {
        self.session.clone().map(|s| Session { end: now(), rx: s.rx.max(self.sample.rx), tx: s.tx.max(self.sample.tx), how: if self.view == View::Connected { "Connected now" } else { "Interrupted, reconnecting" }.into(), ..s })
    }
    fn recall(&mut self) { if self.page == Page::Stats && self.history && self.past.is_none() { self.past = Some(history::load()); } }

    // ---- staying connected ----
    /// A connection that broke right away counts as a failed attempt, or the attempts would never slow down or end.
    fn broke(&mut self) {
        if self.view == View::Connected && now().saturating_sub(self.status.since) > 60 { (self.tries, self.began) = (0, None); }
        self.began.get_or_insert_with(Instant::now);
    }
    /// A changed situation is worth a fresh round of attempts.
    fn fresh(&mut self) { (self.tries, self.began) = (1, Some(Instant::now())); }
    /// Plans the next automatic attempt: soon at first, then every minute, later every five.
    fn again(&mut self, why: String) {
        self.broke();
        let mut secs = match self.tries { 0 => 1, 1 => 5, 2 => 10, 3 => 20, 4 => 30, 5..=15 => 60, _ => 300 };
        // Without a network there is nothing to try, so no limit runs out
        if self.online {
            let whole = self.cfg.minutes as u64 * minute();
            let left = whole.saturating_sub(self.began.map_or(0, |t| t.elapsed().as_secs()));
            let done = match self.cfg.limit {
                Limit::Always => None,
                Limit::Attempts => (self.tries >= self.cfg.attempts).then(|| format!("{} attempts", self.cfg.attempts)),
                Limit::Minutes => { secs = secs.min(left.max(1)); (left == 0).then(|| amount(Limit::Minutes, self.cfg.minutes)) }
            };
            if let Some(n) = done {
                self.note(format!("Stopped trying after {n}"));
                return self.halt(if self.lost { "Could not reconnect" } else { "Could not connect" }, format!("{why} The app stopped trying after {n}."));
            }
        }
        self.tries += 1;
        self.why = why;
        self.wait(if self.online { secs } else { 30 });
    }
    fn wait(&mut self, secs: u64) {
        self.rested = Instant::now();
        self.next = Some(self.rested + Duration::from_secs(secs));
        self.go(View::Waiting);
        self.retry();
    }
    fn retry(&mut self) {
        let Some(t) = self.next.filter(|_| self.view == View::Waiting) else {
            if self.pause.is_some_and(|t| t > Instant::now()) && self.view == View::Waiting && self.visible() { self.timer(T_RETRY, 1000); } else { self.stop(T_RETRY); }
            return self.redraw();
        };
        let left = t.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.auto = true;
            return self.begin();
        }
        // The countdown only runs while someone can see it
        self.timer(T_RETRY, if self.visible() { left.as_millis().min(1000) } else { left.as_millis() } as u32 + 10);
        self.redraw();
    }
    fn wanted(&self) -> bool { matches!(self.view, View::Checking | View::Signin | View::Connecting(_) | View::Connected | View::Waiting) }
    /// The VPN was on when an update interrupted it.
    fn resume(&mut self) {
        if self.updating || self.view != View::Disconnected || self.cfg.servers.is_empty() { return; }
        self.note("Connecting again after the update");
        self.fresh();
        self.want = true;
        self.why = "Connecting again after the update.".into();
        self.wait(0);
    }
    /// The person does not want to wait for the countdown.
    fn hurry(&mut self) {
        if !self.waits() { return; }
        if self.link.is_some() { return self.renew("The network was interrupted."); }
        self.fresh();
        self.next = Some(Instant::now());
        self.retry();
    }
    /// Whether there is something to hurry: the countdown, or openconnect's own attempts.
    pub fn waits(&self) -> bool { self.view == View::Waiting && !self.renewing && (self.next.is_some() || self.link.is_some()) }
    fn network(&mut self) {
        let was = std::mem::replace(&mut self.online, net::online());
        if was != self.online { self.note(if self.online { "Network is back" } else { "No network" }); }
        let ways = net::ways();
        let new = ways.first().is_some_and(|w| self.place.is_none_or(|p| !p.same(w)));
        if new { self.place = ways.first().copied(); }
        if self.link.is_some() {
            self.probes = self.probes.min(2);
            self.timer(T_PROBE, 3000);
            self.cut |= !self.stands(&ways);
            // Several of these come at once, and a new network needs a moment before names resolve
            if self.cut { self.timer(T_NET, 1500); }
            return;
        }
        if self.view != View::Waiting { return; }
        if self.online && (!was || new) { self.fresh(); self.wait(2); }
        self.redraw();
    }
    /// Whether the network the connection was made over is still there. Another one next to it does no harm.
    fn stands(&self, ways: &[net::Way]) -> bool { self.base.is_none_or(|b| ways.iter().any(|w| w.same(&b))) }
    /// The network has settled after a change. openconnect would only notice later, then pause up to half a minute between attempts.
    fn settled(&mut self) {
        self.stop(T_NET);
        if self.link.is_none() || self.renewing || !self.cfg.retry || !matches!(self.view, View::Connecting(_) | View::Connected | View::Waiting) { return; }
        let ways = net::ways();
        if ways.is_empty() { return self.timer(T_NET, 2000); }
        self.cut = false;
        if !self.stands(&ways) { self.renew("The network changed."); }
        // The same network is back. A connection that got through this stays as it is.
        else if self.view == View::Waiting { self.renew("The network was interrupted."); }
    }
    /// Closes a connection that lost its network and makes a new one.
    fn renew(&mut self, why: &str) {
        self.note(format!("{why} Connecting again"));
        self.leave(why, true);
        self.renewing = true;
        self.blocked = None;
        self.why = why.into();
        self.go(View::Waiting);
        if let Some(p) = &self.link { let _ = p.send(&Request::Drop); }
        self.redraw();
    }
    fn wake(&mut self) {
        self.note("PC woke up");
        self.online = net::online();
        if self.view == View::Waiting && self.link.is_none() { self.fresh(); self.wait(3); }
        else if self.link.is_some() { self.cut = true; self.timer(T_NET, 3000); }
    }

    // ---- connecting ----
    fn connect(&mut self) {
        if self.updating || !matches!(self.view, View::Disconnected | View::Failed(..)) { return; }
        self.want = false;
        self.auto = false;
        (self.tries, self.began, self.hush) = (0, None, 0);
        self.drops.clear();
        self.page = Page::Connect;
        self.scroll = 0.0;
        self.begin();
    }
    fn begin(&mut self) {
        if self.cfg.servers.is_empty() { self.page = Page::Servers; self.click(Id::Add); return self.show(); }
        self.gen += 1;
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
                self.loaded = false;
                self.go(View::Checking);
                self.layout_child();
                let pin = self.pin_for(&r.host);
                self.browser = Some(Browser::open(self.child, self.cfg.server().id(), self.gen, r.host, r.start, pin));
                self.timer(T_REVEAL, 15000);
            }
        }
    }
    /// The page needs the user: widen the window and show it.
    fn reveal(&mut self) {
        self.stop(T_REVEAL);
        if self.view != View::Checking || self.browser.is_none() { return; }
        // After a sleep the network is often not quite there. That is no reason to ask for a sign-in.
        if self.auto && !self.loaded { return self.fail("Could not connect", "The sign-in page did not load."); }
        // Nobody asked for a window just now: say so in the tray instead of opening one
        if self.auto && !self.visible() { return self.fail("Sign-in needed", "Microsoft asks you to sign in again before the VPN can connect."); }
        self.note("Sign-in needs you, window expanded");
        self.page = Page::Connect;
        self.go(View::Signin);
        if !self.auto { self.show(); }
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
                if embedded { self.remember(&a.user); }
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
    fn remember(&mut self, user: &str) {
        let id = self.cfg.server().id();
        let i = self.cfg.selected;
        if let Some(a) = self.cfg.servers.get_mut(i).and_then(|s| s.accounts.get_mut(s.account)) { a.user = user.into(); }
        if self.cfg.keep { self.cfg.set_known(id, true); } else { browser::forget(id); }
        self.cfg.save();
    }
    fn tunnel(&mut self, host: String, user: String, secret: String, kind: Secret) {
        self.status = Status { host: host.clone(), user: user.clone(), ..Default::default() };
        self.base = net::ways().first().copied();
        (self.place, self.cut) = (self.base, false);
        self.go(View::Connecting(0));
        let pin = self.pin_for(&host);
        link::start(Request::Connect { host, user, secret, kind, pin });
    }
    fn send_stop(&self) { if let Some(p) = &self.link { let _ = p.send(&Request::Disconnect); } }
    fn disconnect(&mut self) {
        self.leave(if self.updating { "Interrupted by an update." } else if self.quitting { "The app was closed." } else { "You disconnected." }, false);
        self.want = false;
        self.auto = false;
        self.renewing = false;
        match self.view {
            View::Waiting if self.link.is_none() => { self.note("Stopped trying"); self.go(View::Disconnected); }
            View::Checking | View::Signin => { self.gen += 1; self.note("Cancelled"); self.close_browser(); self.go(View::Disconnected); }
            View::Connecting(_) | View::Connected | View::Waiting => { self.go(View::Disconnecting); self.send_stop(); }
            _ => {}
        }
    }
    fn service(&mut self, e: Event) {
        let s = match e { Event::Log { line } => {
                // "sleep 10s, remaining timeout 60s"
                if let Some(n) = line.strip_prefix("sleep ").and_then(|r| r.split('s').next()).and_then(|n| n.parse::<u64>().ok()).filter(|n| *n < 600) {
                    self.rested = Instant::now();
                    self.pause = Some(self.rested + Duration::from_secs(n));
                    self.retry();
                }
                return self.note(line);
            }
            Event::Status(s) => s,
        };
        let stopping = self.view == View::Disconnecting;
        self.status = s.clone();
        if self.renewing {
            // Whatever the old connection still says no longer matters, only that it is gone
            if s.phase != Phase::Idle { return; }
            self.renewing = false;
            self.link = None;
            self.fresh();
            self.auto = true;
            return self.begin();
        }
        match s.phase {
            // Cancel was pressed before the service had started: repeat it now
            Phase::Connecting | Phase::Connected if stopping => self.send_stop(),
            Phase::Connecting => self.go(View::Connecting(s.step)),
            Phase::Connected if s.retrying => { self.broke(); self.why = "The network was interrupted.".into(); self.go(View::Waiting); }
            Phase::Connected => { self.go(View::Connected); self.redraw(); }
            // Not asked for here: the service gives up on this connection, or still closes the one before it. The reason follows.
            Phase::Disconnecting => if stopping { self.redraw() },
            Phase::Idle => {
                self.link = None;
                match s.failure {
                    _ if stopping => self.go(View::Disconnected),
                    // The one before it is gone now, so this one can start
                    None if matches!(self.view, View::Connecting(_)) => self.again("The previous connection was still closing.".into()),
                    None => self.fail("Connection lost", "The background service closed the connection."),
                    Some(Failure::Refused) => self.fail("Sign-in refused", "Microsoft accepted your sign-in, but the gateway did not. Sign in again to get a new one-time pass."),
                    Some(Failure::Certificate(p)) => self.fail("Certificate not trusted", if p.is_empty() { "The gateway's certificate is not trusted.".into() } else { format!("The gateway presented {p}. Add it under Servers only if your IT team confirms it.") }),
                    Some(Failure::Dropped(t)) => self.fail("Connection lost", plain(t)),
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
            Msg::PageBusy(g) if g == self.gen && self.view == View::Checking => { self.loaded = false; self.timer(T_REVEAL, 15000) }
            Msg::PageReady(g, ok) if g == self.gen && self.view == View::Checking => { self.loaded = ok; if !ok { self.note("The sign-in page did not load completely"); } self.timer(T_REVEAL, 1200) }
            Msg::PageHost(g, h) if g == self.gen && !h.is_empty() => { self.page_host = h; self.redraw(); }
            Msg::Checked(asked, r) => {
                if r.is_ok() { self.cfg.checked = now(); self.cfg.save(); }
                self.update = match r {
                    Ok(Some(r)) => {
                        self.note(format!("Version {} is available", r.version));
                        // The notice in the app stays, the one from Windows comes once
                        if self.cfg.offered != r.version && self.snoozed().is_none() {
                            self.cfg.offered = r.version.clone();
                            self.cfg.save();
                            self.toast("Update available", &format!("Open VPN Connect to install version {}.", r.version), false);
                        }
                        update::State::Available(r)
                    }
                    Ok(None) => update::State::Latest,
                    Err(e) => { self.note(format!("Update check: {e}")); if asked { update::State::Failed(e) } else { update::State::Unknown } }
                };
                self.redraw();
            }
            Msg::Got(k) => { if let update::State::Downloading(_, p) = &mut self.update { *p = k; } self.redraw(); }
            Msg::Installing => {
                self.note("Installer started");
                self.update = update::State::Installing;
                self.was_on = self.wanted();
                self.updating = true;
                self.disconnect();
                self.redraw();
            }
            Msg::Approve => { self.update = update::State::Approve; self.redraw(); }
            Msg::Updated(r) => {
                // This window keeps saying "Updating" until the new one covers it
                if r == Ok(true) { return self.hand_over(); }
                self.updating = false;
                self.update = match r {
                    Ok(true) => return,
                    Ok(false) => update::State::Failed("Update cancelled.".into()),
                    Err(e) => { self.note(format!("Update: {e}")); update::State::Failed(e) }
                };
                // The old version is still in place and works
                if std::mem::take(&mut self.was_on) { self.resume(); }
                self.redraw();
            }
            Msg::LinkUp(p) => { self.link = Some(p); }
            Msg::LinkDown(e) => {
                let had = self.link.take().is_some();
                self.renewing = false;
                if matches!(self.view, View::Connecting(_) | View::Connected | View::Disconnecting) || had && self.view == View::Waiting {
                    match e { Some(e) => self.fail("Could not connect", e), None => self.fail("Connection lost", "The background service stopped.") }
                    if self.quitting { self.end(); }
                }
            }
            Msg::Service(e) => self.service(e),
            Msg::Clicked(what) => self.clicked(&what),
            Msg::Latency(l) => { self.latency = Some(l); self.redraw(); }
            Msg::Blocked(a, b) => self.probed(a, b),
            Msg::Network => self.network(),
            Msg::Forgotten(id, ok) => {
                self.cfg.set_known(id, !ok);
                self.cfg.save();
                self.note(if ok { "Saved Microsoft sign-in deleted" } else { "The saved Microsoft sign-in could not be deleted, its files are in use" });
                self.redraw();
            }
            _ => {}
        }
    }

    /// A notification, its button, or the same in Windows' list
    fn clicked(&mut self, what: &str) {
        self.note(format!("Notification clicked: {what}"));
        match what {
            // The window opens by itself if Microsoft asks for something
            "connect" => self.connect(),
            "hurry" => self.hurry(),
            "snooze" => if self.snoozed().is_none() { self.nap(60) },
            "update" => { self.show(); self.click(Id::News) }
            _ => { self.show(); if matches!(self.view, View::Failed("Sign-in needed", _)) { self.connect(); } }
        }
    }

    /// Looks for an update, unless the last look was less than so many seconds ago. The app can stay open for weeks.
    fn look(&mut self, secs: u64) -> bool {
        let idle = matches!(self.update, update::State::Unknown | update::State::Latest | update::State::Updated | update::State::Failed(_));
        if !self.cfg.updates || !idle || now().saturating_sub(self.looked) < secs { return false; }
        self.looked = now();
        update::check(false);
        true
    }

    /// The files are in place. The new version opens exactly where this one is and then closes it.
    fn hand_over(&mut self) {
        let mut at = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let mut r = RECT::default();
        let mut args = vec![format!("--from={}", self.h.0 as isize), format!("--page={}", self.page as u8)];
        unsafe {
            let _ = GetWindowPlacement(self.h, &mut at);
            let _ = GetWindowRect(self.h, &mut r);
            if IsIconic(self.h).as_bool() { r = at.rcNormalPosition; }
            args.push(format!("--at={},{},{},{}", r.left, r.top, r.right - r.left, r.bottom - r.top));
            if !IsWindowVisible(self.h).as_bool() { args.push("--tray".into()); }
            if self.was_on { args.push("--vpn-was-on".into()); }
            plain_swap(self.h, true);
        }
        // The new version asks Windows for the same keys
        self.bind(false);
        match std::process::Command::new(config::exe()).args(args).spawn() {
            Ok(p) => { self.note("New version started"); unsafe { let _ = AllowSetForegroundWindow(p.id()); } }
            Err(e) => { self.updating = false; self.bind(true); self.note(format!("Update: {e}")); self.update = update::State::Failed("The new version is installed. Quit and open VPN Connect again to use it.".into()); self.redraw(); }
        }
    }

    // ---- window ----
    fn build(&mut self) {
        let mut g = match Gfx::new(self.k()) { Ok(g) => g, Err(_) => return };
        g.load_logo(&self.cfg.server().host);
        self.gfx = Some(g);
    }
    fn paint(&mut self, dc: HDC, parts: &[RECT]) {
        #[cfg(feature = "demo")]
        let t0 = Instant::now();
        if self.gfx.is_none() { self.build(); }
        if self.drawn != self.page { self.drawn = self.page; self.turned = Instant::now(); self.redraw(); return; }
        let (w, h) = self.size();
        let Some(g) = &self.gfx else { return };
        if parts.is_empty() { return; }
        // While the sign-in panel is out, the glass on the left stays exactly as it was
        let glow = if self.split() && self.before.right > 0 { self.base_w } else { w };
        self.motion.begin();
        let mut p = P { g, a: self, hits: vec![], w, h, max_scroll: 0.0, live: R::default(), base: (1.0, 0.0), drop: None };
        let mut ok = Ok(());
        for c in parts {
            p.hits.clear();
            p.drop = None;
            ok = ok.and(g.frame(dc, (c.left, c.top, c.right - c.left, c.bottom - c.top), (w, h), glow, TINT, |_| p.all()));
        }
        let (hits, max, live) = (p.hits, p.max_scroll, p.live);
        self.motion.end();
        self.hits = hits;
        self.max_scroll = max;
        self.live = live;
        // The page got shorter, or was asked to jump to its end
        if self.scroll > max { self.scroll = max; self.redraw(); }
        // A lost drawing surface is rebuilt on the next frame
        if ok.is_err() { self.gfx = None; }
        #[cfg(feature = "demo")]
        perf(t0, parts);
    }
    fn show(&mut self) {
        unsafe {
            let _ = ShowWindow(self.h, if IsIconic(self.h).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.h);
            // Windows sometimes refuses that. Then the window at least comes to the top.
            if GetForegroundWindow() != self.h { self.lift(); }
        }
        // The window says it all now
        for k in [pop::STATE, pop::UPDATE] { self.unpop(k); }
        self.seen();
    }
    fn lift(&self) { unsafe { for z in [HWND_TOPMOST, HWND_NOTOPMOST] { let _ = SetWindowPos(self.h, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } } }
    /// Someone looks at the window again.
    fn seen(&mut self) {
        self.asleep = false;
        if self.view == View::Connected { self.timer(T_TICK, 1000); self.tick(); }
        if self.view == View::Waiting { self.retry(); }
        // The first look is a few seconds after the start
        if self.looked > 0 { self.look(hour()); }
        self.recall();
        self.redraw();
    }
    fn hide(&mut self) {
        unsafe { let _ = ShowWindow(self.h, SW_HIDE); }
        self.slim();
    }
    /// Drops the drawing objects and hands unused memory back while nobody is looking.
    fn slim(&mut self) {
        self.asleep = true;
        self.naps = false;
        self.record(None);
        self.gfx = None;
        self.past = None;
        self.motion.clear();
        self.stop(T_TICK);
        self.speed.clear();
        self.last = None;
        if self.browser.is_none() { unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); } }
    }
    fn end(&mut self) { toast::clear("state"); toast::clear("update"); self.leave("The app was closed.", false); config::release_links(); self.tray(false); self.pops = None; unsafe { let _ = DestroyWindow(self.h); } }
    fn quit(&mut self) {
        self.quitting = true;
        match self.view {
            View::Waiting if self.link.is_none() => self.end(),
            View::Connecting(_) | View::Connected | View::Waiting => { self.disconnect(); self.timer(T_QUIT, 25000); }
            View::Disconnecting => self.timer(T_QUIT, 25000),
            _ => { self.browser = None; self.end() }
        }
    }

    fn panel(&mut self, open: bool) {
        if self.open == open { return; }
        self.open = open;
        let k = self.k();
        let mut now = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.h, &mut now);
            // A minimised window is parked far outside the screen
            if IsIconic(self.h).as_bool() { now = self.placement().rcNormalPosition; }
        }
        let from = self.anim.take().map_or(now, |_| now);
        let to = if open {
            let w = self.size().0;
            if w >= MIN.0 + PANEL { self.base_w = MIN.0; self.before = RECT::default(); now }
            else {
                self.before = now;
                self.base_w = w;
                let wa = work_area(self.h);
                let width = ((w + PANEL) * k).round().min((wa.right - wa.left) as f32) as i32;
                let left = now.left.min(wa.right - width).max(wa.left);
                RECT { left, right: left + width, ..now }
            }
        } else if self.before.right > 0 {
            // Back to the old size, wherever the window is now
            let w = self.before.right - self.before.left;
            let left = if now.left < self.before.left && now.right - now.left > w { self.before.left.min(now.right - w) } else { now.left };
            RECT { left, right: left + w, ..now }
        } else { now };
        MIN_W.set(MIN.0);
        let still = to == from || !self.motion.allowed() || !self.visible();
        self.anim = Some(Anim { from, to, last: None, at: if still { 1.0 } else { 0.0 }, open });
        if still { self.animate(); } else if let Some(g) = &self.gfx { g.reserve((to.right - to.left).max(from.right - from.left), to.bottom - to.top); }
    }
    fn placement(&self) -> WINDOWPLACEMENT {
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        unsafe { let _ = GetWindowPlacement(self.h, &mut p); }
        p
    }
    /// Windows can turn animation effects off for everyone.
    fn taste(&self) {
        let mut on = BOOL(1);
        unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default()); }
        self.motion.allow(on.as_bool());
    }
    fn animate(&mut self) {
        let was = self.size().0;
        let Some(a) = &mut self.anim else { return };
        // A late frame makes it a little longer instead of making it leap
        let n = Instant::now();
        if let Some(l) = a.last.replace(n) { a.at = (a.at + (n - l).as_secs_f32().min(0.02) / 0.4).min(1.0); }
        let t = a.at;
        let e = glide(t);
        let mix = |a: i32, b: i32| a + ((b - a) as f32 * e).round() as i32;
        let (l, r, open) = (mix(a.from.left, a.to.left), mix(a.from.right, a.to.right), a.open);
        let (from, to) = (a.from, a.to);
        if from != to { unsafe {
            if IsIconic(self.h).as_bool() { let p = WINDOWPLACEMENT { rcNormalPosition: RECT { left: l, right: r, ..to }, showCmd: SW_SHOWMINNOACTIVE.0 as u32, ..self.placement() }; let _ = SetWindowPlacement(self.h, &p); }
            else { let _ = SetWindowPos(self.h, None, l, to.top, r - l, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE); }
        } }
        if t >= 1.0 {
            self.anim = None;
            if open && self.browser.is_some() {
                MIN_W.set(self.base_w + 380.0);
                self.layout_child();
                unsafe { let _ = ShowWindow(self.child, SW_SHOWNA); }
                if let Some(b) = &self.browser { b.show(); }
            } else { self.before = RECT::default(); }
            return self.redraw();
        }
        // Everything but the moving edge, with the window buttons on it, is already there
        let now = self.size();
        let x = was.min(now.0) - 132.0;
        self.redraw_part(gfx::r(x, 0.0, now.0 - x, now.1));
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
        // DNS and routes hardly ever change and only the Stats page shows them
        let full = self.page == Page::Stats && self.ticks % 5 == 0;
        if let Some(s) = stats::sample(&self.status.address, &self.sample, full) {
            if let Some((t, rx, tx)) = self.last {
                let f = 8e-6 / t.elapsed().as_secs_f32().max(0.05);
                self.speed.push_back((s.rx.saturating_sub(rx) as f32 * f, s.tx.saturating_sub(tx) as f32 * f));
                if self.speed.len() > 60 { self.speed.pop_front(); }
                self.moved = Instant::now();
            }
            self.last = Some((Instant::now(), s.rx, s.tx));
            if full { if let Some(d) = s.dns { std::thread::spawn(move || post(Msg::Latency(stats::ping(d)))); } }
            self.ticks = self.ticks.wrapping_add(1);
            self.sample = s;
        }
        match self.page { Page::Connect => self.redraw_part(self.live), Page::Stats => self.redraw(), _ => {} }
    }

    /// The tray icon: green dot, red, orange, or grey while the VPN is off
    fn sign(&self) -> (u16, &'static str) {
        match self.view { View::Connected | View::Waiting if self.blocked.is_some() => (3, "problem"), View::Connected => (2, "connected"), View::Failed(..) => (3, "problem"), View::Disconnected => (4, "off"), _ => (5, "busy") }
    }
    fn tray(&mut self, on: bool) {
        let lit = self.view == View::Connected;
        unsafe {
            let mut n = self.nid();
            if !on { let _ = Shell_NotifyIconW(NIM_DELETE, &n); self.tray_on = None; return; }
            n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            n.uCallbackMessage = WM_TRAY;
            n.hIcon = icon(self.sign().0, GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(self.h)));
            let tip = match &self.view { View::Connected | View::Waiting if self.blocked.is_some() => "VPN Connect: traffic is blocked".into(), View::Connected => format!("VPN Connect: connected to {}", self.status.host), View::Failed(t, _) => format!("VPN Connect: {}", t.to_lowercase()), View::Disconnected => "VPN Connect: disconnected".into(), View::Waiting => "VPN Connect: reconnecting".into(), _ => "VPN Connect: working".into() };
            for (d, s) in n.szTip.iter_mut().take(127).zip(tip.encode_utf16()) { *d = s; }
            if self.tray_on.is_none() || !Shell_NotifyIconW(NIM_MODIFY, &n).as_bool() { let _ = Shell_NotifyIconW(NIM_ADD, &n); }
            let _ = DestroyIcon(n.hIcon);
            self.tray_on = Some(lit);
        }
    }
    fn nid(&self) -> NOTIFYICONDATAW { NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.h, uID: 1, ..Default::default() } }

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
        let sure = std::mem::take(&mut self.sure);
        let naps = std::mem::take(&mut self.naps);
        if !matches!(id, Id::Key(_)) { self.record(None); }
        // Whatever deletes something asks first
        let deletes = match id { Id::Forget | Id::Remove | Id::DropAccount(_) | Id::Wipe => true, Id::Toggle(0) => self.cfg.keep && !self.cfg.saved().is_empty(), _ => false };
        if deletes && !sure { return self.doubt(id); }
        match id {
            Id::Nav(p) => { self.page = p; self.scroll = 0.0; self.chart_x = None; if p == Page::Stats { self.ticks = 0; } if p == Page::Settings && self.look(minute()) { self.update = update::State::Checking; } }
            Id::Pick => { self.page = Page::Servers; self.scroll = 0.0; }
            Id::Primary => match self.view { View::Disconnected | View::Failed(..) => self.connect(), _ => self.disconnect() },
            Id::Now => self.hurry(),
            Id::Tab(h) => { self.history = h; self.scroll = 0.0; self.chart_x = None; self.ticks = 0; self.turned = Instant::now(); }
            Id::Wipe => { history::clear(); self.past = Some(vec![]); self.scroll = 0.0; self.note("History deleted"); }
            Id::Snooze => self.naps = !naps,
            Id::Nap(0) => self.snooze(0),
            Id::Nap(n) => self.nap(n),
            Id::Set(n) => if self.tab != n { self.tab = n; self.tabbed = Instant::now(); self.scroll = 0.0; },
            Id::Closing(c) => { self.cfg.close = c; self.cfg.save(); }
            Id::Key(i) => { let i = i as usize; self.record(if self.rec == Some(i) { None } else { Some(i) }) }
            Id::Example => { let mut p = Pop::new(pop::STATE, Look::Good, "This is a notification", "It closes by itself after a few seconds.", pop::usual()); p.acts = vec![("Got it", Act::Later)]; self.pop(p); }
            Id::Quit => self.leaving(),
            Id::Icon => { self.note("Opening the taskbar page of Windows Settings"); #[cfg(not(feature = "demo"))] unsafe { ShellExecuteW(None, w!("open"), w!("ms-settings:taskbar"), None, None, SW_SHOWNORMAL); } }
            Id::Tick => { self.ticked ^= true; }
            Id::Stay => {
                self.asking = false;
                if !self.leaving {
                    if self.ticked { self.cfg.close = Close::Tray; self.cfg.save(); }
                    return self.hide();
                }
            }
            Id::Leave => {
                self.asking = false;
                if let Some(id) = self.doubt.as_ref().map(|d| d.id) {
                    // A connection may have started meanwhile, and then these are fixed
                    if matches!(id, Id::Remove | Id::DropAccount(_)) && !matches!(self.view, View::Disconnected | View::Failed(..)) { return self.redraw(); }
                    self.sure = true;
                    return self.click(id);
                }
                if self.ticked { if self.leaving { self.cfg.ask = false; } else { self.cfg.close = Close::Quit; } self.cfg.save(); }
                return self.quit();
            }
            Id::Limit(l) => { self.cfg.limit = l; self.cfg.save(); }
            Id::Less | Id::More => {
                let up = id == Id::More;
                let (v, all): (&mut u32, &[u32]) = if self.cfg.limit == Limit::Minutes { (&mut self.cfg.minutes, &[5, 10, 15, 30, 60, 120, 240, 480]) } else { (&mut self.cfg.attempts, &[3, 5, 10, 20, 50, 100]) };
                let next = if up { all.iter().find(|n| **n > *v) } else { all.iter().rev().find(|n| **n < *v) };
                if let Some(n) = next { *v = *n; self.cfg.save(); }
            }
            Id::External => self.external(),
            Id::UsePaste => { let t = self.paste.value(); self.callback(&t); }
            Id::Server(i) => self.select(i),
            Id::Remove => { let i = self.cfg.selected; if i < self.cfg.servers.len() {
                let _ = std::fs::remove_file(config::logo_file(&self.cfg.servers[i].host));
                let s = self.cfg.servers.remove(i);
                self.select(0);
                for a in s.accounts.iter().filter(|a| a.id != 0) { browser::forget(a.id); }
            } }
            Id::PathSel(p) => { let i = self.cfg.selected; self.cfg.servers[i].path = p; self.cfg.save(); }
            Id::Account(n) => { let i = self.cfg.selected; self.cfg.servers[i].account = n; self.cfg.save(); if let View::Failed(..) = self.view { self.go(View::Disconnected); } }
            Id::AddAccount => { let (i, id) = (self.cfg.selected, self.cfg.new_id()); let s = &mut self.cfg.servers[i]; s.accounts.push(config::Account { id, ..Default::default() }); s.account = s.accounts.len() - 1; self.cfg.save(); }
            Id::DropAccount(n) => {
                let i = self.cfg.selected;
                let s = &mut self.cfg.servers[i];
                if s.accounts.len() < 2 || n >= s.accounts.len() { return; }
                let a = s.accounts.remove(n);
                if s.account >= n { s.account = s.account.saturating_sub(1); }
                self.cfg.save();
                // The shared sign-in stays while another server uses it
                if !self.cfg.servers.iter().flat_map(|s| &s.accounts).any(|b| b.id == a.id) { browser::forget(a.id); }
            }
            Id::Add => { self.adding = true; self.draft_bad = false; self.draft.set(""); self.focus = Some(Id::Draft); self.scroll = 1e5; }
            Id::Save => {
                let t = self.draft.value();
                let h = t.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("").to_lowercase();
                if !proto::valid_host(&h) { self.draft_bad = true; }
                else {
                    let i = self.cfg.servers.iter().position(|s| s.host == h).unwrap_or_else(|| { self.cfg.servers.push(config::Server::new(h)); self.cfg.servers.len() - 1 });
                    self.adding = false;
                    self.focus = None;
                    self.select(i);
                    if self.cfg.servers.len() == 1 { self.page = Page::Connect; }
                }
            }
            Id::Toggle(n) => {
                match n { 0 => self.cfg.keep ^= true, 1 => { self.cfg.boot ^= true; config::set_boot(self.cfg.boot) } 2 => self.cfg.auto ^= true, 3 => { self.cfg.retry ^= true; if self.view == View::Connected { self.want = self.cfg.retry; } } 4 => self.cfg.updates ^= true, 5 => self.cfg.silent ^= true, 7 => self.cfg.notify ^= true, 8 => self.cfg.ask ^= true, _ => { self.cfg.shortcuts ^= true; self.bind(true); } }
                self.cfg.save();
                if n == 0 && !self.cfg.keep && self.browser.is_none() { for id in self.cfg.saved() { browser::forget(id); } }
            }
            Id::News => {
                self.click(Id::Nav(Page::Settings));
                if matches!(self.update, update::State::Available(_)) { self.click(Id::Update); }
            }
            Id::Update => match self.update.clone() {
                update::State::Available(r) => { self.update = update::State::Downloading(r.version.clone(), 0.0); self.note(format!("Downloading version {}", r.version)); update::install(r, self.h.0 as isize) }
                update::State::Checking | update::State::Downloading(..) | update::State::Approve | update::State::Installing => {}
                _ => { self.update = update::State::Checking; update::check(true) }
            },
            Id::Forget => if self.browser.is_none() { for id in self.cfg.saved() { browser::forget(id); } },
            Id::Min => { unsafe { let _ = ShowWindow(self.h, SW_MINIMIZE); } return self.slim(); }
            Id::Close => self.shut(),
            Id::Paste | Id::Pin | Id::Draft | Id::Chart | Id::LogBox | Id::Pop(..) => {}
        }
        self.recall();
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
        if self.rec.is_some() { return self.choose(k); }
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
            VK_RETURN => match self.focus { Some(Id::Draft) => self.click(Id::Save), Some(Id::Paste) => self.click(Id::UsePaste), Some(Id::Pin) => {} Some(i) => self.click(i), None if self.asking => self.click(if self.leaving && self.doubt.is_none() { Id::Leave } else { Id::Stay }), None => if self.page == Page::Connect && matches!(self.view, View::Disconnected | View::Failed(..)) { self.click(Id::Primary) } },
            VK_SPACE => if let Some(i) = self.focus.filter(|i| !matches!(i, Id::Draft | Id::Paste | Id::Pin)) { self.click(i) },
            VK_ESCAPE => { (self.asking, self.naps) = (false, false); if self.adding { self.adding = false; } self.focus = None; self.redraw(); }
            VK_UP => self.wheel(40.0),
            VK_DOWN => self.wheel(-40.0),
            VK_PRIOR => self.wheel(300.0),
            VK_NEXT => self.wheel(-300.0),
            _ => {}
        }
    }
}

/// openconnect's last words in terms a person can use. The log keeps the original.
fn plain(t: String) -> String {
    let has = |l: &[&str]| l.iter().any(|x| t.contains(x));
    if t.is_empty() || has(&["GPST connect failed", "Reconnect failed", "ead peer", "Failed to reconnect", "Failed to connect", "remaining timeout"]) { "The network was interrupted.".into() }
    else if has(&["ookie", "session expired"]) { "The VPN session had expired.".into() }
    else if has(&["erminated by server", "terminated connection"]) { "The server ended the session.".into() }
    else { t }
}
/// Asks Windows for a fast processor core while something moves, and gives that up right after.
fn hurry(on: bool) {
    unsafe {
        let t = GetCurrentThread();
        let p = THREAD_POWER_THROTTLING_STATE { Version: 1, ControlMask: if on { THREAD_POWER_THROTTLING_EXECUTION_SPEED } else { 0 }, StateMask: 0 };
        let _ = SetThreadInformation(t, ThreadPowerThrottling, &p as *const _ as _, size_of::<THREAD_POWER_THROTTLING_STATE>() as u32);
        let _ = SetThreadPriority(t, if on { THREAD_PRIORITY_ABOVE_NORMAL } else { THREAD_PRIORITY_NORMAL });
    }
}
/// Shorter in tests.
fn minute() -> u64 {
    #[cfg(feature = "demo")]
    if let Some(n) = std::env::var("VPN_CONNECT_MINUTE").ok().and_then(|v| v.parse().ok()) { return n; }
    60
}
fn hour() -> u64 {
    #[cfg(feature = "demo")]
    if let Some(n) = std::env::var("VPN_CONNECT_HOUR").ok().and_then(|v| v.parse().ok()) { return n; }
    3600
}
pub fn amount(l: Limit, n: u32) -> String {
    match l { Limit::Attempts => format!("{n} attempts"), _ if n == 60 => "1 hour".into(), _ if n > 60 => format!("{} hours", n / 60), _ => format!("{n} minutes") }
}
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
#[cfg(feature = "demo")]
fn perf(t0: Instant, c: &[RECT]) {
    use std::io::Write;
    static T: std::sync::OnceLock<Option<(Instant, std::sync::Mutex<std::fs::File>)>> = std::sync::OnceLock::new();
    if let Some((z, f)) = T.get_or_init(|| std::env::var_os("VPN_CONNECT_PERF").and_then(|p| std::fs::File::create(p).ok()).map(|f| (t0, std::sync::Mutex::new(f)))) {
        let _ = writeln!(f.lock().unwrap(), "{:.2} {:.2} {} {} {}", z.elapsed().as_secs_f64() * 1e3, t0.elapsed().as_secs_f64() * 1e3, c.iter().map(|c| c.right).max().unwrap_or(0), c.iter().map(|c| c.bottom).max().unwrap_or(0), c.iter().map(|c| (c.right - c.left) * (c.bottom - c.top)).sum::<i32>());
    }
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
    let Some((v, owner, waits, quiet)) = with(|a| (a.view.clone(), a.menu, a.waits(), a.snoozed())) else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, 1, w!("Open"));
        if waits { let _ = AppendMenuW(m, MF_STRING, 5, w!("Reconnect now")); }
        let (id, t) = match v { View::Disconnected | View::Failed(..) => (2, w!("Connect")), View::Disconnecting => (0, w!("Disconnecting")), View::Connected => (3, w!("Disconnect")), _ => (3, w!("Cancel")) };
        let _ = AppendMenuW(m, if id == 0 { MF_STRING | MF_GRAYED } else { MF_STRING }, id, t);
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        if let Some(t) = quiet { let _ = AppendMenuW(m, MF_STRING, 10, PCWSTR(wide(&format!("Notifications are snoozed until {}. Turn on", history::clock(t))).as_ptr())); }
        else if let Ok(s) = CreatePopupMenu() {
            for (id, t) in [(6, w!("For 15 minutes")), (7, w!("For 30 minutes")), (8, w!("For 45 minutes")), (11, w!("For 1 hour")), (12, w!("For 4 hours")), (9, w!("Until tomorrow morning"))] { let _ = AppendMenuW(s, MF_STRING, id, t); }
            let _ = AppendMenuW(m, MF_POPUP, s.0 as usize, w!("Snooze notifications"));
        }
        let _ = AppendMenuW(m, MF_STRING, 4, w!("Quit"));
        let _ = SetMenuDefaultItem(m, 1, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // The menu needs an active window to close when you click elsewhere. An invisible one takes that
        // part, so the app itself does not come to the front.
        let _ = SetForegroundWindow(owner);
        // No state is borrowed here: the menu runs its own message loop
        let h = HWND(WND.load(SeqCst) as _);
        SetTimer(Some(h), T_ANIM, 15, None);
        let c = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, owner, None).0;
        let _ = KillTimer(Some(h), T_ANIM);
        let _ = DestroyMenu(m);
        with(|a| match c { 1 => a.show(), 2 => a.connect(), 3 => a.disconnect(), 4 => a.leaving(), 5 => a.hurry(), 6 => a.nap(15), 7 => a.nap(30), 8 => a.nap(45), 11 => a.nap(60), 12 => a.nap(240), 9 => a.snooze(history::morning(now())), 10 => a.snooze(0), _ => {} });
    }
}

/// The separate parts of the window that need drawing. Windows cuts them into bands, so bands that nearly
/// fill the box around them are drawn as that box: every part has a cost of its own.
fn parts(h: HWND) -> Vec<RECT> {
    unsafe {
        let g = CreateRectRgn(0, 0, 0, 0);
        GetUpdateRgn(h, g, false);
        let mut b = [0u64; 40];
        let mut all = RECT::default();
        GetRgnBox(g, &mut all);
        let mut v = vec![all];
        if GetRegionData(g, size_of_val(&b) as u32, Some(b.as_mut_ptr() as _)) > 0 {
            let d = &*(b.as_ptr() as *const RGNDATA);
            v = std::slice::from_raw_parts(d.Buffer.as_ptr() as *const RECT, d.rdh.nCount as usize).to_vec();
        }
        let _ = DeleteObject(g.into());
        v.retain(|r| r.right > r.left && r.bottom > r.top);
        let area = |r: &RECT| (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
        let join = |a: &RECT, b: &RECT| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) };
        let mut i = 0;
        while i < v.len() {
            // Worth it when the box adds less than a tenth of a megapixel, which takes less time than another part
            match (i + 1..v.len()).find(|&k| area(&join(&v[i], &v[k])) - area(&v[i]) - area(&v[k]) < 90_000) {
                Some(k) => { let o = v.swap_remove(k); v[i] = join(&v[i], &o); i = 0; }
                None => i += 1,
            }
        }
        v
    }
}
extern "system" fn child_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { DefWindowProcW(h, m, w, l) } }

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let zero = LRESULT(0);
    let dip = |l: LPARAM| { let (x, y) = xy(l); let k = scale(h); (x as f32 / k, y as f32 / k) };
    unsafe {
        match m {
            WM_NCCALCSIZE if w.0 != 0 => {
                // The whole window is ours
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
                    None if y < 52.0 => LRESULT(HTCAPTION as isize),
                    _ => LRESULT(HTCLIENT as isize),
                }
            }
            WM_NCMOUSEMOVE => { with(|a| a.set_hover(None)); let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut t); DefWindowProcW(h, m, w, l) }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => { with(|a| { a.set_hover(None); if a.chart_x.take().is_some() { a.redraw(); } }); zero }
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
                let parts = parts(h);
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let done = with(|a| a.paint(dc, &parts)).is_some();
                let _ = EndPaint(h, &ps);
                if !done { let _ = InvalidateRect(Some(h), None, false); }
                zero
            }
            // The pages are made for a small window, so it never fills the screen, whoever asks for it
            WM_SIZE if w.0 == SIZE_MAXIMIZED as usize => { let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0)); zero }
            // Minimised from the taskbar or a Windows shortcut, and back
            WM_SIZE if w.0 == SIZE_MINIMIZED as usize => { with(|a| a.slim()); zero }
            WM_SIZE => { with(|a| if a.asleep && a.visible() { a.seen(); }); with(|a| if a.anim.is_none() { if a.open { a.layout_child(); } a.redraw(); }); zero }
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
                    // A click next to the open menu closes it
                    if id.is_none() { a.naps = false; }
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
            WM_SYSKEYDOWN if with(|a| a.rec.is_some()) == Some(true) => { with(|a| a.key(VIRTUAL_KEY(w.0 as u16))); zero }
            WM_KILLFOCUS => { with(|a| a.record(None)); zero }
            WM_HOTKEY => { with(|a| a.shortcut(w.0.wrapping_sub(1))); zero }
            WM_KEYDOWN => { with(|a| a.key(VIRTUAL_KEY(w.0 as u16))); zero }
            WM_CHAR => { if let Some(c) = char::from_u32(w.0 as u32) { with(|a| { if edit::ctrl() && !c.is_alphanumeric() { return; } if !c.is_control() { if let Some(e) = a.field() { e.char(c); a.edited(); } } }); } zero }
            // While a window is dragged or a menu is open, Windows runs its own loop and ours stands still
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => { SetTimer(Some(h), T_ANIM, 15, None); zero }
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => { let _ = KillTimer(Some(h), T_ANIM); zero }
            WM_TIMER if w.0 == T_ANIM => { if with(|a| { let m = a.moving(); if m { a.step(); } m }) == Some(true) { let _ = UpdateWindow(h); } zero }
            WM_SETTINGCHANGE => { with(|a| a.taste()); DefWindowProcW(h, m, w, l) }
            WM_TIMER => {
                with(|a| match w.0 { T_REVEAL => a.reveal(), T_TICK => a.tick(), T_QUIT => a.end(), T_UPDATE => { a.timer(T_UPDATE, (hour() * 1000) as u32); a.look(3 * hour()); }, T_RETRY => a.retry(), T_WARN => a.warn(), T_QUIET => a.awake(), T_COUNT => a.count(), T_NET => a.settled(), T_PROBE => a.probe(), T_POP => a.paint_pops(), _ => {} });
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
            #[cfg(feature = "demo")]
            m if m == WM_APP + 9 => { with(|a| a.message(Msg::Clicked(["open", "connect", "snooze", "update"][w.0.min(3)].into()))); zero }
            #[cfg(feature = "demo")]
            m if m == WM_APP + 10 => { post(Msg::Network); zero }
            WM_TRAY => {
                match l.0 as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => { with(|a| a.show()); }
                    WM_RBUTTONUP => tray_menu(),
                    _ => {}
                }
                zero
            }
            WM_SHOW => { with(|a| a.show()); zero }
            WM_LEAVE => { with(|a| a.quit()); zero }
            WM_RESUME => LRESULT(with(|a| if w.0 == 1 { a.resume(); 1 } else if a.wanted() { 1 } else { 2 }).unwrap_or(0)),
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.dwData == 1 && c.cbData < 65536 {
                    let s = String::from_utf8_lossy(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize)).into_owned();
                    with(|a| if a.external && a.view == View::Signin { a.callback(&s); a.show(); });
                }
                LRESULT(1)
            }
            WM_POWERBROADCAST => { if w.0 as u32 == PBT_APMRESUMEAUTOMATIC { with(|a| a.wake()); } LRESULT(1) }
            WM_CLOSE => { with(|a| a.shut()); zero }
            WM_ENDSESSION => { if w.0 != 0 { config::release_links(); with(|a| a.leave("Windows shut down or signed out.", false)); } zero }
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
        let has = |a: &str| args.iter().any(|x| x == a);
        let of = |k: &str| args.iter().find_map(|a| a.strip_prefix(k));
        // The version before this one, still open and waiting to be replaced
        let from = of("--from=").and_then(|v| v.parse::<isize>().ok()).map(|v| HWND(v as _));
        config::exe();
        // A separate data folder (used for tests) also means a separate instance
        let name = wide(&std::env::var("VPN_CONNECT_DATA").map_or("VpnConnectWindow".into(), |d| format!("VpnConnectWindow-{}", d.replace(['\\', '/', ':'], "_"))));
        let class = PCWSTR(name.as_ptr());
        let _one = CreateMutexW(None, false, class)?;
        if GetLastError() == ERROR_ALREADY_EXISTS && from.is_none() {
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
        pop::register(i);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(child_proc), hInstance: i, lpszClassName: w!("VpnConnectPage"), hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0), ..Default::default() });
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("VPN Connect"), WS_OVERLAPPEDWINDOW & !WS_SYSMENU & !WS_MAXIMIZEBOX | WS_CLIPCHILDREN, CW_USEDEFAULT, 0, 480, 600, None, None, Some(i), None)?;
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
            base_w: MIN.0, open: false, before: RECT::default(), anim: None, hits: vec![], status: Status::default(), speed: VecDeque::new(), motion: Motion::new(), born: Instant::now(), turned: Instant::now(), headed: Instant::now(), said: Instant::now(), moved: Instant::now(), drawn: Page::Connect, live: R::default(), sample: Default::default(), last: None, latency: None, ticks: 0, blocked: None, probes: 0,
            log: VecDeque::new(), chart_x: None, gen: 0, stage: Stage::Gateway, gateway: String::new(), start: None, browser: None, loaded: false, link: None, quitting: false, want: false, auto: false, tries: 0, began: None, drops: vec![], hush: 0, session: None, past: None, history: false, sure: false, outage: false, lost: false, told: false, online: true, base: None, place: None, cut: false, renewing: false, why: String::new(), next: None, pause: None, update: update::State::Unknown, updating: false, was_on: false, looked: 0, tray_on: None, rested: Instant::now(), asleep: false, pops: None, asked: false, asking: false, leaving: false, doubt: None, ticked: false, napped: (0, Instant::now()), naps: false, tab: 0, tabbed: Instant::now(), rec: None, taken: [false; 3], key_note: String::new(), cfg,
        };
        let pin = app.cfg.server().pin.clone();
        app.pin.set(&pin);
        app.tray(true);
        update::tidy();
        history::tidy();
        toast::register();
        app.arm();
        app.bind(true);
        app.timer(T_UPDATE, 8000);
        app.online = net::watch();
        if app.cfg.auto && !app.cfg.servers.is_empty() { app.want = true; app.why = "Connecting as it opened.".into(); app.fresh(); app.wait(0); }
        #[cfg(feature = "demo")]
        demo(&mut app);
        app.taste();
        app.drawn = app.page;
        for t in [&mut app.turned, &mut app.headed, &mut app.said, &mut app.moved, &mut app.tabbed] { *t = Instant::now() - Duration::from_secs(9); }
        APP.with(|a| *a.borrow_mut() = Some(app));
        if from.is_some() {
            if let [x, y, w, t] = of("--at=").unwrap_or("").split(',').filter_map(|n| n.parse::<i32>().ok()).collect::<Vec<_>>()[..] { let _ = SetWindowPos(h, None, x, y, w, t, SWP_NOZORDER | SWP_NOACTIVATE); }
            with(|a| {
                if let Some(p) = [Page::Connect, Page::Servers, Page::Stats, Page::Log, Page::Settings].into_iter().find(|p| of("--page=") == Some(&(*p as u8).to_string())) { a.page = p; a.drawn = p; }
                a.update = update::State::Updated;
                a.note(format!("Updated to version {}", update::version()));
                if has("--vpn-was-on") { a.resume(); }
            });
            plain_swap(h, true);
        }
        if has("--tray") { with(|a| a.slim()); }
        else {
            let _ = ShowWindow(h, SW_SHOWNORMAL);
            // Windows' permission prompt took the focus away, so this would open behind other windows. Whoever asked for the update wants to see it.
            if from.is_some() { with(|a| a.lift()); }
        }
        if let Some(old) = from {
            // Fully drawn first, so that nothing flickers when the old window goes
            let _ = UpdateWindow(h);
            for _ in 0..3 { let _ = DwmFlush(); }
            let mut n = [0u16; 256];
            let len = GetClassNameW(old, &mut n) as usize;
            if n[..len] == name[..name.len() - 1] { let _ = PostMessageW(Some(old), WM_LEAVE, WPARAM(0), LPARAM(0)); }
            plain_swap(h, false);
        }
        let mut m = MSG::default();
        let mut last = Instant::now();
        let mut quick = false;
        loop {
            let moving = with(|a| a.moving()) == Some(true);
            if moving != quick { quick = moving; hurry(quick); }
            if !moving {
                with(|a| if let Some(g) = &a.gfx { g.rest() });
                if !GetMessageW(&mut m, None, 0, 0).as_bool() { break; }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
                continue;
            }
            // Something moves: one frame per screen refresh. Painting waits for the step, so no frame is drawn twice.
            let input = PEEK_MESSAGE_REMOVE_TYPE(PM_REMOVE.0 | PM_QS_INPUT.0 | PM_QS_POSTMESSAGE.0 | PM_QS_SENDMESSAGE.0);
            while PeekMessageW(&mut m, None, 0, 0, input).as_bool() {
                if m.message == WM_QUIT { break; }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            if m.message == WM_QUIT { break; }
            with(|a| a.step());
            let _ = UpdateWindow(h);
            let _ = UpdateWindow(child);
            let _ = DwmFlush();
            // With the screen off or locked that returns at once
            if last.elapsed() < Duration::from_millis(2) { std::thread::sleep(Duration::from_millis(8)); }
            last = Instant::now();
        }
        APP.with(|a| *a.borrow_mut() = None);
        Ok(())
    }
}

/// Puts the window into a fixed state for pictures, with made-up figures.
#[cfg(feature = "demo")]
fn demo(a: &mut App) {
    let Ok(d) = std::env::var("VPN_CONNECT_DEMO") else { return };
    if d != "first-run" && a.cfg.servers.is_empty() { a.cfg.servers.push(config::Server::new("vpn.example.com".into())); }
    a.status = Status { host: a.cfg.server().host.clone(), user: "me@example.com".into(), address: "10.20.30.40".into(), since: SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() - 754, transport: "ESP over UDP".into(), cipher: "AES-256-GCM".into(), ..Default::default() };
    for l in ["POST /ssl-vpn/prelogin.esp: 200, SAML REDIRECT", "Sign-in needs you, window expanded", "Sign-in accepted, status 1", "prelogin-cookie [redacted]", "Browser closed, memory released", "POST /ssl-vpn/login.esp: 512, auth-failed"] { a.log.push_back((Default::default(), l.into())); }
    match d.as_str() {
        "checking" => a.view = View::Checking,
        "connecting" => a.view = View::Connecting(1),
        "connected" => a.view = View::Connected,
        "blocked" | "blocked-waiting" => { a.view = if d == "blocked" { View::Connected } else { a.outage = true; View::Waiting }; a.blocked = Some(stats::advice(Some("OtherVPN"))); }
        "refused" => a.view = View::Failed("Sign-in refused", "Microsoft accepted your sign-in, but the gateway did not. Sign in again to get a new one-time pass.".into()),
        "external" => { a.view = View::Signin; a.external = true; }
        "servers" => a.page = Page::Servers,
        "servers2" => { a.page = Page::Servers; a.adding = true; a.draft_bad = true; a.draft.set("not a host"); a.cfg.servers.push(config::Server::new("vpn.example.com".into())); }
        "accounts" => { a.page = Page::Servers; let s = &mut a.cfg.servers[0]; s.accounts = ["me@example.com", "admin@example.com", ""].iter().enumerate().map(|(i, u)| config::Account { id: i as u32, user: u.to_string(), known: true }).collect(); s.account = 1; }
        "news" => a.update = update::sample(),
        "news-on" => { a.view = View::Connected; a.update = update::sample(); }
        "news-busy" => { a.page = Page::Stats; a.update = update::State::Downloading("0.5.0".into(), 0.43); }
        "servers-on" => { a.page = Page::Servers; a.view = View::Connected; a.cfg.servers[0].accounts[0].user = "firstname.lastname@example.com".into(); }
        "waiting" => { a.view = View::Waiting; a.why = "The server could not be reached.".into(); a.next = Some(Instant::now() + Duration::from_secs(20)); }
        "interrupted" => { a.view = View::Waiting; a.outage = true; a.why = "The network was interrupted.".into(); a.pause = Some(Instant::now() + Duration::from_secs(20)); a.retry(); }
        "offline" => { a.view = View::Waiting; a.online = false; a.next = Some(Instant::now() + Duration::from_secs(20)); }
        "snoozed" => { a.view = View::Waiting; a.outage = true; a.why = "The server ended the session.".into(); a.next = Some(Instant::now() + Duration::from_secs(20)); a.cfg.limit = Limit::Attempts; a.tries = 4; a.cfg.snooze = now() + 1800; a.napped.0 = 30; }
        "limited" => { a.view = View::Waiting; a.outage = true; a.why = "The server could not be reached.".into(); a.next = Some(Instant::now() + Duration::from_secs(20)); a.cfg.limit = Limit::Minutes; a.began = Some(Instant::now()); }
        "gave-up" => a.view = View::Failed("Could not reconnect", "The server could not be reached. The app stopped trying after 30 minutes.".into()),
        "limits" => { a.page = Page::Settings; a.tab = 1; a.cfg.known = true; a.cfg.limit = Limit::Minutes; a.update = update::sample(); }
        "notices" => { a.page = Page::Settings; a.tab = 2; }
        "notices-off" => { a.page = Page::Settings; a.tab = 2; a.cfg.notify = false; }
        "notices-snoozed" => { a.page = Page::Settings; a.tab = 2; a.cfg.snooze = now() + 1800; a.napped.0 = 30; }
        "snoozed-naps" => { a.view = View::Waiting; a.outage = true; a.why = "The server ended the session.".into(); a.next = Some(Instant::now() + Duration::from_secs(20)); a.cfg.snooze = now() + 1800; a.napped.0 = 30; a.naps = true; }
        "shortcuts" => { a.page = Page::Settings; a.tab = 3; a.cfg.shortcuts = true; }
        "shortcuts-off" => { a.page = Page::Settings; a.tab = 3; }
        "shortcuts-new" => { a.page = Page::Settings; a.tab = 3; a.cfg.shortcuts = true; a.rec = Some(1); a.taken[2] = true; }
        "ask-close" => { a.view = View::Connected; a.question(false); }
        "ask-quit" => { a.view = View::Connected; a.question(true); }
        "ask-idle" => a.question(true),
        "ask-forget" => { a.page = Page::Settings; a.tab = 1; a.cfg.known = true; a.doubt(Id::Forget); }
        "ask-remove" => { a.page = Page::Servers; a.doubt(Id::Remove); }
        "ask-clear" => { a.page = Page::Stats; a.history = true; a.doubt(Id::Wipe); }
        "naps" => { a.view = View::Waiting; a.outage = true; a.why = "The server could not be reached.".into(); a.next = Some(Instant::now() + Duration::from_secs(20)); a.naps = true; }
        "history-none" => { a.page = Page::Stats; a.history = true; a.past = Some(vec![]); }
        "history" | "history-end" | "history-two" => {
            a.page = Page::Stats;
            a.history = true;
            a.scroll = if d == "history-end" { 1e5 } else { 0.0 };
            let t = now();
            a.past = Some([(400, 9, 120, 9, 0), (76, 8, 2210, 190, 1), (53, 3, 640, 51, 0), (50, 1, 90, 8, 2), (29, 7, 3120, 260, 0), (6, 2, 412, 38, 1)].iter().map(|(ago, h, rx, tx, how)| {
                let (start, two) = (t - ago * 3600, d == "history-two" && *how == 0);
                Session { server: "vpn.example.com".into(), user: if two { "admin@example.com" } else { "me@example.com" }.into(), start, end: start + h * 3300, rx: rx * 1_000_000, tx: tx * 1_000_000, how: ["You disconnected.", "The server ended the session.", "Interrupted by an update."][*how].into(), lost: *how == 1, day: history::day(start) }
            }).collect());
            a.view = View::Connected;
            a.session = Some(Session { server: "vpn.example.com".into(), user: "me@example.com".into(), start: t - 754, rx: 38_000_000, tx: 4_000_000, day: history::day(t - 754), ..Default::default() });
        }
        "log" => a.page = Page::Log,
        "settings" => { a.page = Page::Settings; a.cfg.known = true; }
        "stats" => {
            a.page = Page::Stats;
            a.view = View::Connected;
            for i in 0..60 { let t = i as f32; a.speed.push_back((22.0 + 14.0 * (t / 7.0).sin() + 6.0 * (t / 2.3).cos(), 5.0 + 3.0 * (t / 5.0).cos())); }
            a.sample = stats::Sample { rx: 412_000_000, tx: 38_000_000, mtu: 1400, dns: Some([10, 20, 0, 53].into()), routes: "14 networks".into(), ..Default::default() };
            a.latency = Some(Some(18));
        }
        _ => {}
    }
}

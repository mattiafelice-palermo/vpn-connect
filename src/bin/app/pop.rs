//! The app's own notifications: small cards above the taskbar, in the look of the window.
use crate::{gfx::*, motion::{Motion, ALL, K}, ui::{self, Id, DEEP, INK2, PRI}, App};
use std::time::{Duration, Instant};
use windows::{core::*, Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::*, UI::{Accessibility::NotifyWinEvent, Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*}}};
#[cfg(not(feature = "demo"))]
use windows::Win32::UI::Shell::*;

/// What a notification is about. A new one takes the place of the one before it.
pub const STATE: u8 = 0;
pub const UPDATE: u8 = 1;
const WIDTH: f32 = 380.0;
/// Room around the cards for their shadow
const EDGE: f32 = 24.0;
/// Room for the menu, which opens upwards and can be taller than its card
const HEAD: f32 = 84.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look { Good, Bad, Off, Busy, Key, News }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act { Connect, Hurry, Snooze, Update, Later }

pub struct Pop {
    pub kind: u8,
    pub look: Look,
    pub title: String,
    pub text: String,
    pub acts: Vec<(&'static str, Act)>,
    /// Shows the countdown to the next attempt
    pub live: bool,
    born: Instant,
    said: Instant,
    until: Instant,
    gone: Option<Instant>,
    /// Snoozed: it says for how long, then closes even under the pointer
    done: bool,
}
impl Pop {
    pub fn new(kind: u8, look: Look, title: &str, text: &str, secs: f32) -> Pop {
        let n = Instant::now();
        Pop { kind, look, title: title.into(), text: text.into(), acts: vec![], live: false, born: n, said: n, until: n + Duration::from_secs_f32(secs), gone: None, done: false }
    }
    pub fn stay(&mut self, secs: f32) { self.until = self.born + Duration::from_secs_f32(secs); }
}

pub struct Pops {
    h: HWND,
    gfx: Gfx,
    pub motion: Motion,
    all: Vec<Pop>,
    hits: Vec<(Id, R)>,
    hot: Option<Id>,
    down: Option<Id>,
    over: bool,
    menu: bool,
    tall: f32,
}
impl Drop for Pops { fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.h); } } }

/// How long Windows is set to show notifications.
pub fn usual() -> f32 {
    let mut s = 5u32;
    unsafe { let _ = SystemParametersInfoW(SPI_GETMESSAGEDURATION, 0, Some(&mut s as *mut _ as _), Default::default()); }
    s.clamp(5, 300) as f32
}

/// Whether Windows would hold a notification back now: Do Not Disturb, a full-screen program or a presentation.
pub fn held() -> bool {
    #[cfg(feature = "demo")]
    return std::env::var("VPN_CONNECT_DND").is_ok_and(|v| v == "1");
    #[cfg(not(feature = "demo"))]
    unsafe {
        quiet_hours() || SHQueryUserNotificationState().is_ok_and(|s| matches!(s, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE))
    }
}
/// Windows has no documented way to ask about Do Not Disturb. If this one ever goes away, notifications simply show.
#[cfg_attr(feature = "demo", allow(dead_code))]
fn quiet_hours() -> bool {
    type Query = unsafe extern "system" fn(*const u64, *const u8, *const u8, *mut u32, *mut u32, *mut u32) -> i32;
    const PROFILE: u64 = 0x0D83063EA3BF1C75;
    unsafe {
        let Some(f) = GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| GetProcAddress(m, s!("NtQueryWnfStateData"))) else { return false };
        let f: Query = std::mem::transmute(f);
        let (mut stamp, mut v, mut n) = (0u32, 0u32, 4u32);
        f(&PROFILE, std::ptr::null(), std::ptr::null(), &mut stamp, &mut v, &mut n) >= 0 && n == 4 && matches!(v, 1 | 2)
    }
}

pub fn register(i: HINSTANCE) {
    unsafe { RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: i, lpszClassName: w!("VpnConnectPopup"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() }); }
}

impl Pops {
    fn new() -> Result<Pops> {
        unsafe {
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("VpnConnectPopup"), w!("VPN Connect notification"), WS_POPUP, 0, 0, 0, 0, None, None, Some(GetModuleHandleW(None)?.into()), None)?;
            let gfx = match Gfx::new(screen().1) { Ok(g) => g, Err(e) => { let _ = DestroyWindow(h); return Err(e); } };
            Ok(Pops { h, gfx, motion: Motion::new(), all: vec![], hits: vec![], hot: None, down: None, over: false, menu: false, tall: 0.0 })
        }
    }
    fn at(&self, l: LPARAM) -> Option<Id> {
        let (x, y) = ((l.0 as i16) as f32 / self.gfx.scale, ((l.0 >> 16) as i16) as f32 / self.gfx.scale);
        self.hits.iter().rev().find(|h| h.1.has(x, y)).map(|h| h.0)
    }
}
/// The main screen's free area and its scale
fn screen() -> (RECT, f32) {
    unsafe {
        let m = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (i.rcWork, x.max(96) as f32 / 96.0)
    }
}

impl App {
    /// Shows a notification, or gives the one of the same kind its new content.
    pub fn pop(&mut self, p: Pop) {
        if self.pops.is_none() { self.pops = Pops::new().ok(); }
        let allowed = self.motion.allowed();
        let Some(s) = &mut self.pops else { return };
        s.motion.allow(allowed);
        s.menu &= p.live;
        let name = format!("{}. {}", p.title, p.text);
        match s.all.iter_mut().find(|o| o.kind == p.kind && o.gone.is_none()) { Some(o) => *o = Pop { born: o.born, ..p }, None => { s.all.retain(|o| o.kind != p.kind); s.all.push(p) } }
        s.all.sort_by_key(|o| o.kind);
        let h = s.h;
        self.paint_pops();
        // Read out by screen readers
        unsafe { let _ = SetWindowTextW(h, &HSTRING::from(name)); NotifyWinEvent(EVENT_SYSTEM_ALERT, h, OBJID_WINDOW.0, 0); }
    }
    pub fn unpop(&mut self, kind: u8) {
        let Some(s) = &mut self.pops else { return };
        for p in s.all.iter_mut().filter(|p| p.kind == kind && p.gone.is_none()) { p.gone = Some(Instant::now()); s.menu &= !p.live; }
        self.paint_pops();
    }
    /// Text of a card, and how far the countdown is.
    fn words(&self, p: &Pop) -> (String, Option<f32>) {
        if !p.live { return (p.text.clone(), None); }
        match self.countdown() {
            None if self.view == crate::View::Waiting => ("There is no network. The app connects as soon as it is back.".into(), None),
            None => ("Connecting again.".into(), Some(1.0)),
            Some(c) => (format!("{}\n{c}", self.why), Some(self.waited())),
        }
    }
    pub fn paint_pops(&mut self) {
        let Some(mut s) = self.pops.take() else { return };
        let now = Instant::now();
        for p in &mut s.all { if p.gone.is_none() && now >= p.until && if p.done { !s.menu } else { !s.over } { p.gone = Some(now); s.menu &= !p.live; } }
        s.all.retain(|p| p.gone.is_none_or(|t| s.motion.allowed() && now - t < Duration::from_millis(200)));
        if s.all.is_empty() { drop(s); return self.trim(); }
        let (area, k) = screen();
        if k != s.gfx.scale { match Gfx::new(k) { Ok(g) => s.gfx = g, Err(_) => return self.trim() } }
        s.motion.begin();
        // Heights first: the window grows upwards from the taskbar
        let mut cards = vec![];
        for p in &s.all {
            let (text, bar) = self.words(p);
            let h = 16.0 + 20.0 + s.gfx.para(&text, 0.0, 0.0, WIDTH - 98.0, 14.0, 20.0, F::Reg, None, Al::L) + if p.live { 14.0 } else { 0.0 } + if p.acts.is_empty() { 16.0 } else { 64.0 };
            let h = h.max(72.0);
            cards.push((s.motion.num(K::Height, Some(Id::Pop(p.kind, 0)), h, 220.0, ALL), h, text, bar));
        }
        let chosen = self.chosen();
        let gap = 12.0;
        let need = cards.iter().map(|c| c.0.max(c.1) + gap).sum::<f32>() - gap + 2.0 * EDGE + HEAD;
        s.tall = if s.motion.moving() { s.tall.max(need) } else { need };
        let (w, h) = (((WIDTH + 2.0 * EDGE) * k).ceil() as i32, (s.tall * k).ceil() as i32);
        let at = (area.right - ((WIDTH + 12.0 + EDGE) * k) as i32, area.bottom - ((s.tall - EDGE + 12.0) * k) as i32, w, h);
        let mut hits = vec![];
        let ok = s.gfx.layer(s.h, at, |g| {
            let (x, mut y) = (EDGE, s.tall - EDGE);
            let mut open = None;
            for (p, (h, _, text, bar)) in s.all.iter().zip(&cards) {
                y -= h;
                let (y0, m) = (s.gfx.snap(y), &s.motion);
                let come = m.since(p.born, 280.0, ALL);
                let left = p.gone.map_or(1.0, |t| 1.0 - m.since(t, 180.0, ALL));
                let words = m.since(p.said, 220.0, ALL);
                // In from the edge of the screen, out where it stands
                let x = x + g.snap((1.0 - come) * 60.0);
                g.enter(come * left, 0.0);
                let b = r(x, y0, WIDTH, *h);
                g.sheet(b, 12.0, 0xD9EFFA, 0xA9CFE1, true);
                let hot = |id: Id, a: R, rad: f32| {
                    let on = |v: bool| if v { 1.0 } else { 0.0 };
                    let k = 0.06 * m.num(K::Hover, Some(id), on(s.hot == Some(id)), 140.0, ALL) + 0.08 * m.num(K::Press, Some(id), on(s.hot == Some(id) && s.down == Some(id)), 90.0, ALL);
                    g.fill(a, rad, C(0x00283C, k));
                };
                let mut hit = |id: Id, a: R| if p.gone.is_none() { hits.push((id, a)) };
                hit(Id::Pop(p.kind, 0), b);
                let (bg, ink, d) = match p.look {
                    Look::Good => (0xC2EACB, 0x0C4A28, "M4 11.5l4.5 4.5L18 6.5"),
                    Look::Bad => (0xF6D3CF, 0x8C1010, "M11 5v7M11 16h.01"),
                    Look::Off => (0xDCE4E9, 0x2C343A, "M11 3v8M6.2 6.2a7 7 0 1 0 9.6 0"),
                    Look::Busy => (0xBFE2F4, 0x00344B, "M5 11h.01M11 11h.01M17 11h.01"),
                    Look::Key => (0xBFE2F4, 0x00344B, "M10.6 11a3.6 3.6 0 1 0 -7.2 0a3.6 3.6 0 1 0 7.2 0M10.6 11H19M16 11v3.4"),
                    Look::News => (0xBFE2F4, 0x00344B, "M11 4v10M6.5 10L11 14.5L15.5 10M4 18h14"),
                };
                g.fill(r(x + 16.0, y0 + 16.0, 40.0, 40.0), 10.0, m.color(K::Tile, Some(Id::Pop(p.kind, 0)), rgb(bg), 260.0, ALL));
                g.push(b);
                g.enter(come * left * words, 0.0);
                g.svg(d, x + 25.0, y0 + 25.0, 1.0, if p.look == Look::Busy { 3.0 } else { 2.0 }, rgb(ink));
                g.text(&p.title, r(x + 70.0, y0 + 16.0, WIDTH - 114.0, 20.0), 15.0, F::Med, rgb(0x00344B), Al::L);
                let th = g.para(text, x + 70.0, y0 + 36.0, WIDTH - 98.0, 14.0, 20.0, F::Reg, Some(INK2), Al::L);
                g.enter(come * left, 0.0);
                if p.live {
                    let bar_at = r(x + 70.0, y0 + 36.0 + th + 8.0, WIDTH - 86.0, 4.0);
                    g.fill(bar_at, 2.0, C(0x004F71, 0.22));
                    let k = m.chase(K::Bar, Some(Id::Pop(p.kind, 0)), 0.0, bar.unwrap_or(0.0), 0.12, 0.002, ALL);
                    if k > 0.0 { g.fill(r(bar_at.x, bar_at.y, (bar_at.w * k).max(4.0), 4.0), 2.0, PRI); }
                    // The bar runs on by itself while the time does
                    if bar.is_some_and(|b| b < 1.0) && m.allowed() { m.again(ALL); }
                }
                let mut bx = x + 70.0;
                for (i, (label, act)) in p.acts.iter().enumerate() {
                    let id = Id::Pop(p.kind, 2 + i as u8);
                    let more = *act == Act::Snooze;
                    let label = match (more, chosen) { (false, _) => label.to_string(), (_, 0) if self.snoozed().is_some() => "Snoozed".into(), (_, 0) => label.to_string(), (_, n) => format!("Snoozed for {}", ui::nap(n, true)) };
                    let tw = g.width(&label, 14.0, F::Med).ceil();
                    let bw = tw + if more { 52.0 } else { 32.0 };
                    let a = r(bx, y0 + h - 52.0, if more { m.num(K::Split, Some(id), bw, 200.0, ALL) } else { bw }, 36.0);
                    g.fill(a, 8.0, if i == 0 { PRI } else { white(0.72) });
                    hot(id, a, 8.0);
                    let ink = if i == 0 { rgb(0xFFFFFF) } else { DEEP };
                    if more { ui::chevron(g, a, ink); g.push(a.inset(4.0)); g.text(&label, r(a.x + 16.0, a.y, tw + 1.0, a.h), 14.0, F::Med, ink, Al::L); g.pop(); open = Some((a, come * left)); }
                    else { g.text(&label, a, 14.0, F::Med, ink, Al::Ce); }
                    hit(id, a);
                    bx += a.w + 8.0;
                }
                g.pop();
                let c = r(x + WIDTH - 40.0, y0 + 8.0, 32.0, 32.0);
                hot(Id::Pop(p.kind, 1), c, 8.0);
                g.svg("M2 2l10 10M12 2l-10 10", c.x + 9.0, c.y + 9.0, 1.0, 1.4, rgb(0x2C343A));
                hit(Id::Pop(p.kind, 1), c);
                y -= gap;
            }
            let k = s.motion.num(K::Drop, None, if s.menu && open.is_some() { 1.0 } else { 0.0 }, 160.0, ALL);
            if let Some((a, seen)) = open.filter(|_| k > 0.0) {
                let b = ui::menu_at(a, 0.0, 4);
                g.enter(seen * k, (1.0 - k) * 8.0);
                for (id, a) in ui::menu(g, b, 4, chosen, |id| s.motion.num(K::Hover, Some(id), if s.hot == Some(id) { 1.0 } else { 0.0 }, 120.0, ALL)) { if s.menu { hits.push((id, a)); } }
            }
        });
        s.motion.end();
        s.hits = hits;
        if ok.is_err() { return self.trim(); }
        #[cfg(feature = "demo")]
        s.gfx.dump(&crate::config::dir().join("popup.bin"));
        unsafe { if !IsWindowVisible(s.h).as_bool() { let _ = ShowWindow(s.h, SW_SHOWNOACTIVATE); } }
        // The next thing to happen without anyone doing anything
        let mut ms = s.all.iter().map(|p| if p.gone.is_some() { 20 } else if s.over && !p.done { 1000 } else { p.until.saturating_duration_since(now).as_millis() }).min().unwrap_or(1000);
        if s.all.iter().any(|p| p.live) { ms = ms.min(500); }
        self.pops = Some(s);
        self.pop_timer(ms as u32 + 10);
    }
    fn pop_input(&mut self, m: u32, l: LPARAM) {
        let Some(s) = &mut self.pops else { return };
        let id = if m == WM_MOUSELEAVE { None } else { s.at(l) };
        let mut go = None;
        match m {
            WM_LBUTTONDOWN => s.down = id,
            WM_LBUTTONUP => { go = s.down.take().filter(|d| Some(*d) == id); }
            WM_MOUSELEAVE => { s.over = false; let t = Instant::now() + Duration::from_secs(3); for p in s.all.iter_mut().filter(|p| !p.done) { p.until = p.until.max(t); } }
            _ => {}
        }
        if m != WM_MOUSELEAVE { s.over = true; }
        if s.hot == id && m == WM_MOUSEMOVE { return; }
        s.hot = id;
        match go {
            Some(Id::Nap(n)) => {
                s.menu = false;
                for p in s.all.iter_mut().filter(|p| p.live) { p.done = true; p.until = Instant::now() + Duration::from_millis(2500); }
                self.nap(n);
            }
            Some(Id::Pop(kind, what)) => {
                let act = s.all.iter().find(|p| p.kind == kind).and_then(|p| p.acts.get(what.wrapping_sub(2) as usize)).map(|a| a.1);
                if act == Some(Act::Snooze) { s.menu ^= true; return self.paint_pops(); }
                self.unpop(kind);
                match (what, act) {
                    (0, _) => self.clicked(if kind == UPDATE { "update" } else { "open" }),
                    (_, Some(Act::Connect)) => self.clicked("connect"),
                    (_, Some(Act::Hurry)) => self.clicked("hurry"),
                    (_, Some(Act::Update)) => self.clicked("update"),
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        self.paint_pops();
    }
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSELEAVE => {
                if m != WM_MOUSELEAVE { let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut t); }
                crate::with(|a| a.pop_input(m, l));
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hand = crate::with(|a| a.pops.as_ref().is_some_and(|s| s.hot.is_some())) == Some(true);
                SetCursor(LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }).ok());
                LRESULT(1)
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

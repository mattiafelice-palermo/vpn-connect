//! All pages. Sizes and colours are the design's own numbers.
use crate::{amount, history, update::State, config::{Close, Limit, Path}, edit::Edit, gfx::*, motion::{Motion, ALL, K}, App, View};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page { Connect, Servers, Stats, Log, Settings }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Id { Nav(Page), Min, Icon, Close, Primary, Now, Pick, External, Paste, UsePaste, Server(usize), Remove, Account(usize), DropAccount(usize), AddAccount, PathSel(Path), Pin, Draft, Save, Add, Toggle(u8), Forget, Update, News, Chart, LogBox, Tab(bool), Wipe, Snooze, Nap(u32), Limit(Limit), Less, More, Set(u8), Closing(Close), Quit, Example, Key(u8), Stay, Leave, Tick, Pop(u8, u8) }
pub struct Hit { pub id: Id, pub r: R, pub tab: bool }

const INK: C = rgb(0x171C20);
pub const INK2: C = rgb(0x26313A);
const MUTED: C = rgb(0x3B454C);
pub const PRI: C = rgb(0x00658E);
pub const DEEP: C = rgb(0x003F5A);
/// For what ends or deletes something
/// Words on buttons that end or delete something, and the fill of the last step before it happens
const BERRY: C = rgb(0x9A2B3A);
const DANGER: C = rgb(0x9A3A48);
const WINE: C = rgb(0x8C1010);
const NONE: C = C(0, 0.0);
const CARD: f32 = 0.62;

pub struct P<'a> { pub g: &'a Gfx, pub a: &'a App, pub hits: Vec<Hit>, pub w: f32, pub h: f32, pub max_scroll: f32, pub live: R, pub base: (f32, f32), pub drop: Option<R> }

fn over(a: R, m: f32) -> R { a.inset(-m) }
fn blend(a: C, b: C, k: f32) -> C {
    let f = |s: u32| { let (x, y) = ((a.0 >> s & 255) as f32, (b.0 >> s & 255) as f32); ((x + (y - x) * k).round() as u32) << s };
    C(f(16) | f(8) | f(0), a.1 + (b.1 - a.1) * k)
}

/// How long notifications can be snoozed, in minutes. 0 ends it, which only makes sense while it lasts.
const NAPS: [(u32, &str); 5] = [(15, "15 minutes"), (30, "30 minutes"), (45, "45 minutes"), (60, "1 hour"), (0, "Turn on again")];
/// How many of them a menu has
pub fn naps(quiet: bool) -> usize { if quiet { 5 } else { 4 } }
/// The time that was chosen, in words
pub fn nap(minutes: u32, short: bool) -> String {
    match minutes { 60 => "1 hour".into(), n if n % 60 == 0 => format!("{} hours", n / 60), n => format!("{n} {}", if short { "min" } else { "minutes" }) }
}
/// Where a menu opens: below its button, or above it if it would go past `bottom`.
pub fn menu_at(a: R, bottom: f32, n: usize) -> R {
    let h = n as f32 * 38.0 + 8.0;
    r(a.x, if a.y + a.h + 4.0 + h <= bottom { a.y + a.h + 4.0 } else { a.y - 4.0 - h }, a.w.max(148.0), h)
}
pub fn menu(g: &Gfx, b: R, n: usize, chosen: u32, hot: impl Fn(Id) -> f32) -> Vec<(Id, R)> {
    g.sheet(b, 10.0, 0xFFFFFF, 0xF1F8FC, false);
    NAPS[..n].iter().enumerate().map(|(i, (n, t))| {
        let a = r(b.x + 4.0, b.y + 4.0 + i as f32 * 38.0, b.w - 8.0, 38.0);
        g.fill(a, 7.0, C(0xBFE2F4, hot(Id::Nap(*n))));
        g.text(t, r(a.x + 12.0, a.y, a.w - 16.0, a.h), 14.0, F::Reg, INK, Al::L);
        if *n > 0 && *n == chosen { g.svg("M1 5.5l4 4L13 1", a.x + a.w - 26.0, a.y + a.h / 2.0 - 5.0, 1.0, 1.8, PRI); }
        (Id::Nap(*n), a)
    }).collect()
}
pub fn chevron(g: &Gfx, a: R, ink: C) { g.svg("M1 1l4.5 4.5L10 1", a.x + a.w - 27.0, a.y + a.h / 2.0 - 2.5, 1.0, 1.7, ink); }

impl P<'_> {
    /// Everything on a page is drawn on top of how far the page itself has faded in.
    fn dim(&self, k: f32) { self.g.enter(self.base.0 * k, self.base.1); }
    fn hit(&mut self, id: Id, r: R, tab: bool) { self.hits.push(Hit { id, r, tab }); }
    fn m(&self) -> &Motion { &self.a.motion }
    fn hot(&self, id: Id, r: R) -> f32 { self.m().num(K::Hover, Some(id), if self.a.hover == Some(id) { 1.0 } else { 0.0 }, 140.0, over(r, 4.0)) }
    /// 0 to 1 as something is chosen or switched on.
    fn on(&self, id: Id, on: bool, r: R) -> f32 { self.m().num(K::On, Some(id), if on { 1.0 } else { 0.0 }, 220.0, over(r, 4.0)) }
    /// Hover and press shading plus the keyboard focus ring.
    fn state(&self, id: Id, r: R, rad: f32) {
        let hot = self.hot(id, r);
        let on = self.m().num(K::Press, Some(id), if self.a.hover == Some(id) && self.a.down == Some(id) { 1.0 } else { 0.0 }, 90.0, over(r, 4.0));
        self.g.fill(r, rad, C(0x00283C, 0.06 * hot + 0.08 * on));
        if self.a.focus == Some(id) && self.a.keys { self.g.ring(r.inset(-3.0), rad + 3.0, 2.0, DEEP); }
    }
    fn button(&mut self, id: Id, r: R, bg: C, ink: C, label: &str, size: f32) {
        self.g.fill(r, 8.0, bg);
        self.state(id, r, 8.0);
        self.g.text(label, r, size, F::Med, ink, Al::Ce);
        self.hit(id, r, true);
    }
    fn small(&mut self, id: Id, x: f32, y: f32, label: &str, red: bool) {
        let b = r(x, y, self.g.width(label, 14.0, F::Med).ceil() + 32.0, 44.0);
        self.button(id, b, white(0.7), if red { BERRY } else { DEEP }, label, 14.0);
    }
    fn field(&mut self, id: Id, b: R, e: &Edit, hint: &str, bg: C) {
        self.g.fill(b, 8.0, bg);
        let on = self.a.focus == Some(id);
        let lit = self.on(id, on, b);
        self.g.ring(b, 8.0, 2.0, C(PRI.0, lit));
        let t = r(b.x + 14.0, b.y, b.w - 28.0, b.h);
        let s = e.shown();
        let at = |n: usize| self.g.width(&s.chars().take(n).collect::<String>(), 14.0, F::Reg);
        let cx = if on { at(e.caret) } else { 0.0 };
        let off = (cx - t.w + 2.0).max(0.0);
        self.g.clip(r(t.x - 1.0, t.y, t.w + 2.0, t.h), || {
            if on { let (a, z) = e.range(); if a != z { self.g.fill(r(t.x - off + at(a), t.y + 12.0, at(z) - at(a), 20.0), 2.0, rgb(0xBFE2F4)); } }
            if s.is_empty() { self.g.text(hint, t, 14.0, F::Reg, rgb(0x5B666E), Al::L); }
            else { self.g.text(&s, r(t.x - off, t.y, if on { 20000.0 } else { t.w }, t.h), 14.0, F::Reg, INK, Al::L); }
            if on { self.g.fill(r(t.x - off + cx, t.y + 13.0, 1.4, 18.0), 0.0, INK); }
        });
        self.hit(id, b, true);
    }
    fn title(&self, x: f32, w: f32, s: &str) { self.g.text(s, r(x, 52.0, w, 34.0), 26.0, F::Reg, INK, Al::L); }

    pub fn all(&mut self) {
        // The sidebar's lighter layer over the tinted glass
        self.g.fill(r(0.0, 0.0, 84.0, self.h), 0.0, white(0.34));
        self.rail();
        self.caption();
        self.news();
        let main = if self.a.split() { self.a.base_w } else { self.w };
        // A new page rises into place
        let e = self.m().since(self.a.turned, 260.0, r(84.0, 44.0, main - 84.0, self.h));
        self.base = (e, (1.0 - e) * 14.0);
        self.dim(1.0);
        match self.a.page {
            Page::Connect => self.connect(main, e),
            p => {
                let w = (main - 84.0 - 48.0).min(640.0);
                let x = 84.0 + (main - 84.0 - w) / 2.0;
                match p { Page::Servers => self.servers(x, w, e), Page::Stats => self.stats(x, w), Page::Log => self.log(x, w), _ => self.settings(x, w) }
            }
        }
        self.g.enter(1.0, 0.0);
        if self.a.split() { self.panel(); }
        let k = self.m().num(K::Drop, None, if self.a.naps && self.drop.is_some() { 1.0 } else { 0.0 }, 160.0, ALL);
        if let Some(a) = self.drop.filter(|_| k > 0.0) {
            self.g.enter(k, (k - 1.0) * 8.0);
            let n = naps(self.a.snoozed().is_some());
            let v = menu(self.g, menu_at(a, self.h - 8.0, n), n, self.a.chosen(), |id| self.hot(id, ALL));
            if self.a.naps { for (id, b) in v { self.hit(id, b, true); } }
            self.g.enter(1.0, 0.0);
        }
        self.ask(main);
    }

    /// The question before closing or quitting. Nothing below it can be clicked meanwhile.
    fn ask(&mut self, main: f32) {
        let k = self.m().num(K::Ask, None, if self.a.asking { 1.0 } else { 0.0 }, 200.0, ALL);
        if k == 0.0 { return; }
        if self.a.asking { self.hits.clear(); }
        let on = self.a.wanted();
        let host = &self.a.cfg.server().host;
        let mut quit = if on { "Disconnect and quit" } else { "Quit" };
        let (title, text, tick, stay) = if let Some(d) = &self.a.doubt { quit = d.yes; (d.title, d.text.clone(), "", "Cancel") } else if self.a.leaving { (
            "Quit VPN Connect?",
            match self.a.view { View::Connected => format!("This disconnects you from {host}."), _ if on => format!("This stops connecting to {host}."), _ => "Your shortcuts stop working until you open it.".into() },
            "Don\u{2019}t ask again", "Cancel",
        ) } else { (
            "Keep VPN Connect running?",
            format!("It stays next to the clock{}. Click its icon there to open it again.", if on { " and your VPN stays connected" } else { ", ready to connect" }),
            "Remember my choice", "Keep running",
        ) };
        self.g.enter(k, 0.0);
        self.g.fill(r(0.0, 0.0, self.w, self.h), 0.0, C(0x0B2A3A, 0.42));
        self.g.enter(k, (1.0 - k) * 16.0);
        let w = 372.0;
        let th = self.g.para(&text, 0.0, 0.0, w - 48.0, 14.0, 20.0, F::Reg, None, Al::L);
        let gap = if tick.is_empty() { 24.0 } else { 64.0 };
        let h = 24.0 + 28.0 + 8.0 + th + gap + 44.0 + 20.0;
        let (x, y) = (self.g.snap((main - w) / 2.0), self.g.snap((self.h - h) / 2.0));
        self.g.sheet(r(x, y, w, h), 16.0, 0xF1F8FC, 0xDCEAF2, false);
        self.g.text(title, r(x + 24.0, y + 24.0, w - 48.0, 28.0), 22.0, F::Reg, rgb(0x00344B), Al::L);
        self.g.para(&text, x + 24.0, y + 60.0, w - 48.0, 14.0, 20.0, F::Reg, Some(INK2), Al::L);
        let ty = y + 70.0 + th;
        let mut hits = vec![];
        if !tick.is_empty() {
            let b = r(x + 14.0, ty, self.g.width(tick, 14.0, F::Reg).ceil() + 54.0, 44.0);
            self.state(Id::Tick, b, 8.0);
            let t = self.on(Id::Tick, self.a.ticked, b);
            let q = r(x + 24.0, ty + 12.0, 20.0, 20.0);
            self.g.fill(q, 4.0, C(PRI.0, t));
            self.g.ring(q, 4.0, 2.0, blend(rgb(0x56646E), PRI, t));
            self.g.svg("M3 8l3.5 3.5L13 5", q.x + 2.0, q.y + 2.0, 1.0, 2.0, C(0xFFFFFF, t));
            self.g.text(tick, r(x + 54.0, ty, w - 78.0, 44.0), 14.0, F::Reg, INK, Al::L);
            hits.push((Id::Tick, b));
        }
        // The safe answer stands out only when it is the usual one
        let mut bx = x + w - 24.0;
        let mut all = [(Id::Stay, stay, if self.a.leaving { white(0.95) } else { PRI }, if self.a.leaving { DEEP } else { rgb(0xFFFFFF) }), (Id::Leave, quit, if self.a.leaving { DANGER } else { white(0.95) }, if self.a.leaving { rgb(0xFFFFFF) } else { BERRY })];
        if self.a.leaving { all.reverse(); }
        for (id, name, bg, ink) in all {
            let bw = self.g.width(name, 14.0, F::Med).ceil() + 32.0;
            bx -= bw;
            let b = r(bx, y + 60.0 + th + gap, bw, 44.0);
            self.button(id, b, bg, ink, name, 14.0);
            hits.push((id, b));
            bx -= 10.0;
        }
        if self.a.asking { self.hits.clear(); for (id, b) in hits { self.hit(id, b, true); } }
        self.g.enter(1.0, 0.0);
    }

    fn rail(&mut self) {
        for x in [31.0, 53.0] { self.g.circle(x, 28.0, 4.5, 2.6, rgb(0x004F71)); }
        self.g.line((37.0, 28.0), (47.0, 28.0), 2.6, rgb(0x004F71));
        let bottom = self.h - 76.0;
        // The marker glides to the chosen page. Settings stays at the bottom, whatever the window's height.
        let slot = match self.a.page { Page::Connect => 54.0, Page::Servers => 124.0, Page::Stats => 194.0, Page::Log => 264.0, Page::Settings => bottom };
        let away = self.m().num(K::Nav, None, slot, 260.0, r(0.0, 48.0, 84.0, self.h));
        self.g.fill(r(14.0, away + 6.0, 56.0, 32.0), 8.0, rgb(0xBFE2F4));
        for (p, y, name) in [(Page::Connect, 54.0, "Connect"), (Page::Servers, 124.0, "Servers"), (Page::Stats, 194.0, "Stats"), (Page::Log, 264.0, "Log"), (Page::Settings, bottom, "Settings")] {
            let (cur, pill) = (self.a.page == p, r(14.0, y + 6.0, 56.0, 32.0));
            let ink = if cur { rgb(0x00344B) } else { rgb(0x2C343A) };
            self.state(Id::Nav(p), pill, 8.0);
            let (x, iy) = (31.0, y + 11.0);
            let s = |d| self.g.svg(d, x, iy, 1.0, 1.8, ink);
            match p {
                Page::Connect => s("M11 3v8M6.2 6.2a7 7 0 1 0 9.6 0"),
                Page::Servers => { for t in [4.0, 12.0] { self.g.ring(r(x + 2.1, iy + t - 0.9, 17.8, 7.8), 2.4, 1.8, ink); } s("M6.5 7h.01M6.5 15h.01") }
                Page::Stats => s("M3 18h16M4 14l4-5 4 3 6-8"),
                Page::Log => s("M4 6h14M4 11h14M4 16h9"),
                Page::Settings => { s("M3 7h7M16 7h3M3 15h3M12 15h7"); self.g.circle(x + 13.0, iy + 7.0, 2.5, 1.8, ink); self.g.circle(x + 9.0, iy + 15.0, 2.5, 1.8, ink) }
            }
            self.g.text(name, r(0.0, y + 42.0, 84.0, 16.0), 12.0, F::Med, ink, Al::Ce);
            if p == Page::Connect {
                let c = match self.a.view { View::Connected | View::Waiting if self.a.blocked.is_some() => Some(0xA31515), View::Connected => Some(0x17663A), View::Failed(..) => Some(0xA31515), _ => None };
                if let Some(c) = c { self.g.circle(61.0, y + 13.0, 5.0, 0.0, rgb(c)); }
            }
            if p == Page::Settings && matches!(self.a.update, State::Available(_)) { self.g.circle(61.0, y + 13.0, 5.0, 0.0, PRI); }
            self.hit(Id::Nav(p), r(0.0, y, 84.0, 64.0), true);
        }
    }

    fn caption(&mut self) {
        let x = self.w - 128.0;
        for (id, cx, d) in [(Id::Min, 62.0, "M56.5 22h11"), (Id::Close, 104.0, "M99 17l10 10M109 17L99 27")] {
            let b = r(x + cx - 20.0, 8.0, 40.0, 36.0);
            let hot = self.hot(id, b);
            self.g.fill(b, 8.0, if id == Id::Close { C(0xC42B1C, hot) } else { C(0x00283C, 0.08 * hot) });
            self.g.svg(d, x, 4.0, 1.0, 1.3, if id == Id::Close { blend(rgb(0x2C343A), rgb(0xFFFFFF), hot) } else { rgb(0x2C343A) });
            self.hit(id, b, false);
        }
    }

    /// A new version, on every page but Settings, whose own card says the same.
    fn news(&mut self) {
        let (text, act) = match &self.a.update {
            State::Available(r) => (format!("Version {} is available", r.version), "Update"),
            State::Downloading(_, k) => (format!("Downloading the update, {:.0}%", k * 100.0), ""),
            State::Approve => ("Windows asks for your permission".into(), ""),
            State::Installing => ("Installing the update".into(), ""),
            _ => return,
        };
        let aw = if act.is_empty() { 0.0 } else { self.g.width(act, 13.0, F::Med).ceil() + 12.0 };
        let room = self.w - 86.0 - 8.0 - 96.0 - 24.0 - aw;
        let text = if self.g.width(&text, 13.0, F::Reg) > room { "New version".to_string() } else { text };
        let tw = self.g.width(&text, 13.0, F::Reg).ceil();
        let b = r(96.0, 10.0, tw + aw + 24.0, 32.0);
        let show = self.a.page != Page::Settings;
        let k = self.on(Id::News, show, r(84.0, 0.0, self.w - 212.0, 52.0));
        if k == 0.0 { return; }
        self.g.enter(k, (k - 1.0) * 10.0);
        self.g.fill(b, 8.0, rgb(0xBFE2F4));
        self.state(Id::News, b, 8.0);
        self.g.text(&text, r(b.x + 12.0, b.y, tw + 1.0, b.h), 13.0, F::Reg, rgb(0x00344B), Al::L);
        self.g.text(act, r(b.x + 24.0 + tw, b.y, aw, b.h), 13.0, F::Med, DEEP, Al::L);
        if show { self.hit(Id::News, b, true); }
        self.g.enter(1.0, 0.0);
    }

    fn connect(&mut self, main: f32, shown: f32) {
        let w = (main - 84.0 - 72.0).min(420.0);
        let x = 84.0 + (main - 84.0 - w) / 2.0;
        let cx = x + w / 2.0;
        let v = if self.a.updating { &View::Disconnecting } else { &self.a.view };
        let busy = matches!(v, View::Checking | View::Signin | View::Connecting(_) | View::Waiting);
        let solid = matches!(v, View::Disconnected | View::Failed(..));
        // Connected, but nothing gets through
        let shut = self.a.blocked.as_ref().filter(|_| matches!(v, View::Connected | View::Waiting));
        let (tile, tink, head, line, style) = match v {
            _ if shut.is_some() => (rgb(0xFFDAD6), rgb(0x8C1010), rgb(0x8C1010), rgb(0xA31515), 2),
            View::Connected => (rgb(0xC2EBCD), rgb(0x0E4D2A), rgb(0x0E4D2A), rgb(0x17663A), 0),
            View::Failed(..) => (rgb(0xFFDAD6), rgb(0x8C1010), rgb(0x8C1010), rgb(0xA31515), 2),
            _ if busy => (rgb(0xC7E7F8), DEEP, DEEP, PRI, 1),
            _ => (white(CARD), rgb(0x2C343A), INK, rgb(0x5C6B75), 1),
        };
        let strip = r(x - 8.0, 76.0, w + 16.0, 92.0);
        let tile = self.m().color(K::Tile, None, tile, 320.0, strip);
        let tink = self.m().color(K::TileInk, None, tink, 320.0, strip);
        let line = self.m().color(K::Line, None, line, 320.0, strip);
        let head = self.m().color(K::Head, None, head, 320.0, r(x - 20.0, 184.0, w + 40.0, 48.0));
        // This PC ---- office
        for (tx, d) in [(x, "M6 8h24v16H6zM3 29h30"), (x + w - 76.0, "M7 31V6h14v25M21 14h8v17M4 31h28M12 12h4M12 18h4M12 24h4")] {
            self.g.fill(r(tx, 84.0, 76.0, 76.0), 12.0, tile);
            self.g.svg(d, tx + 19.0, 103.0, 38.0 / 36.0, 2.2, tink);
        }
        // The dashes travel while something is under way. Once connected the line closes up from this PC on.
        let (l0, l1) = (x + 88.0, x + w - 88.0);
        let way = r(l0 - 4.0, 116.0, l1 - l0 + 8.0, 12.0);
        let whole = self.m().num(K::Solid, None, if style == 0 { 1.0 } else { 0.0 }, 520.0, way);
        let going = (self.a.updating || matches!(v, View::Checking | View::Connecting(_))) && self.m().allowed();
        let flow = if going { self.m().again(way); self.m().secs(self.a.born) * 7.0 % 3.0 } else { 0.0 };
        let mid = l0 + (l1 - l0) * whole;
        self.g.hline(l0, mid, 122.0, 4.0, 0, 0.0, line);
        if whole < 1.0 { self.g.clip(r(mid, 110.0, l1 - mid, 24.0), || self.g.hline(l0, l1, 122.0, 4.0, style.max(1), flow, line)); }
        let none = self.a.cfg.servers.is_empty();
        let (h1, detail) = match v {
            View::Disconnected if none => ("Add your server", "Type the VPN address your organisation gave you. It is the same one the GlobalProtect app uses.".into()),
            View::Disconnected => ("Disconnected", self.a.cfg.server().accounts.get(self.a.cfg.server().account).filter(|_| self.a.cfg.server().accounts.len() > 1).map_or(String::new(), |a| if a.user.is_empty() { format!("Signs in with the {}", a.name().to_lowercase()) } else { format!("Signs in as {}", a.user) })),
            View::Checking => ("Signing in", "Checking for a saved sign-in.".into()),
            View::Signin => ("Signing in", if self.a.external { if self.a.draft_bad { "That is not a complete sign-in link. Copy the whole link that starts with globalprotectcallback:" } else { "Finish in your browser. If it does not come back here, paste the sign-in link:" }.into() } else { "Finish on the right.".into() }),
            View::Connecting(s) => ("Connecting", ["Contacting the gateway.", "Starting the tunnel.", "Setting routes and DNS."][(*s).min(2) as usize].into()),
            _ if shut.is_some() => ("Traffic is blocked", shut.cloned().unwrap_or_default()),
            View::Connected => ("Connected", String::new()),
            View::Waiting => ("Reconnecting", self.a.waiting()),
            View::Disconnecting if self.a.updating => ("Updating", if self.a.was_on { "The VPN comes back when the new version is in place." } else { "This takes a few seconds." }.into()),
            View::Disconnecting => ("Disconnecting", "Restoring your routes and DNS.".into()),
            View::Failed(t, d) => (*t, d.clone()),
        };
        // New words fade in, the rest of the page stays
        let words = r(x - 20.0, 184.0, w + 40.0, 48.0);
        self.g.enter(shown * self.m().since(self.a.headed, 260.0, words), (1.0 - shown) * 14.0);
        self.g.text(h1, r(x - 20.0, 188.0, w + 40.0, 40.0), 32.0, F::Reg, head, Al::Ce);
        self.g.enter(shown, (1.0 - shown) * 14.0);
        // Server name
        let host = self.a.cfg.server().host.clone();
        let tw = self.g.width(&host, 15.0, F::Reg).ceil().min(w - 44.0);
        let pw = tw + if solid { 44.0 } else { 24.0 };
        let b = r(cx - pw / 2.0, 232.0, pw, 44.0);
        if solid && !none { self.state(Id::Pick, b, 8.0); self.g.svg("M4 2l4 4-4 4", b.x + 12.0 + tw + 8.0, 248.0, 1.0, 1.8, INK2); self.hit(Id::Pick, b, true); }
        self.g.text(&host, r(b.x + 12.0, 232.0, tw + 1.0, 44.0), 15.0, F::Reg, INK2, Al::L);

        // Middle: logo, message, progress or figures, centred as one block
        let (top, bottom) = (276.0, self.h - 84.0);
        let bar = matches!(v, View::Checking | View::Connecting(_));
        let dh = if detail.is_empty() { 0.0 } else { self.g.para(&detail, 0.0, 0.0, w, 15.0, 22.0, F::Reg, None, Al::Ce) };
        let mut parts = vec![];
        let lh = self.g.logo.as_ref().map_or(0.0, |l| l.h);
        if dh > 0.0 { parts.push(dh); }
        if bar { parts.push(4.0); }
        if *v == View::Signin { parts.push(44.0); }
        if *v == View::Connected { parts.push(134.0); }
        // Only once there is something to snooze
        let hush = *v == View::Waiting && self.a.outage;
        let count = self.a.countdown();
        if count.is_some() { parts.push(28.0); }
        if hush { parts.push(44.0); }
        let rest: f32 = parts.iter().sum::<f32>() + 12.0 * parts.len().saturating_sub(1) as f32;
        let gap = if rest > 0.0 && lh > 0.0 { 20.0 } else { 0.0 };
        let show_logo = lh > 0.0 && lh + gap + rest <= bottom - top - 8.0;
        let total = rest + if show_logo { lh + gap } else { 0.0 };
        let mut y = top + (bottom - top - total) / 2.0;
        let middle = r(x - 20.0, top, w + 40.0, bottom - top);
        if show_logo {
            // Measured from the middle, so that resizing the window does not leave it behind
            let half = top + (bottom - top) / 2.0;
            self.g.draw_logo(cx, half + self.m().num(K::Logo, None, y - half, 320.0, middle));
            y += lh + gap;
        }
        self.g.enter(shown * self.m().since(self.a.said, 260.0, middle), (1.0 - shown) * 14.0);
        if dh > 0.0 { self.g.para(&detail, x, y, w, 15.0, 22.0, F::Reg, Some(INK2), Al::Ce); y += dh + 12.0; }
        if bar {
            let step = match v { View::Connecting(s) => 1 + (*s).min(2) as usize, _ => 0 };
            let (k, next) = ([0.14, 0.34, 0.67, 0.92][step], [0.30, 0.60, 0.88, 0.98][step]);
            // Each step still creeps on while it lasts, so the bar never stands still
            let goal = k + (next - k) * (1.0 - (-self.m().secs(self.a.said) / 5.0).exp());
            let k = self.m().chase(K::Bar, None, 0.0, goal, 0.16, 0.0, r(x - 2.0, y - 2.0, w + 4.0, 8.0));
            self.g.enter(shown, (1.0 - shown) * 14.0);
            self.g.fill(r(x, y, w, 4.0), 2.0, C(0x004F71, 0.22));
            self.g.fill(r(x, y, (w * k).max(4.0), 4.0), 2.0, PRI);
        }
        if *v == View::Signin {
            if self.a.external {
                self.field(Id::Paste, r(x, y, w - 72.0, 44.0), &self.a.paste, "Paste the sign-in link", white(0.7));
                self.button(Id::UsePaste, r(x + w - 64.0, y, 64.0, 44.0), rgb(0xCDE6F4), rgb(0x00344B), "Use", 14.0);
            } else {
                let bw = self.g.width("Use my browser instead", 14.0, F::Med) + 24.0;
                self.button(Id::External, r(cx - bw / 2.0, y, bw, 44.0), NONE, DEEP, "Use my browser instead", 14.0);
            }
        }
        if *v == View::Connected {
            self.live = r(x, y, w, 134.0);
            self.g.fill(r(x, y, w, 134.0), 8.0, white(0.58));
            let (since, now) = (self.a.status.since, crate::now());
            for (i, (k, t)) in [("Address", self.a.status.address.clone()), ("Connected since", format!("{}, {}", history::date(since, now), history::clock(since))), ("Connected for", self.a.uptime()), ("Signed in as", self.a.status.user.clone())].into_iter().enumerate() {
                let ry = y + 12.0 + i as f32 * 30.0;
                self.g.text(k, r(x + 16.0, ry, 116.0, 20.0), 14.0, F::Reg, MUTED, Al::L);
                self.g.text(&t, r(x + 120.0, ry, w - 136.0, 20.0), 14.0, F::Med, INK, Al::Ri);
            }
        }
        if let Some(t) = &count { self.g.text(t, r(x, y, w, 28.0), 20.0, F::Med, DEEP, Al::Ce); y += 40.0; }
        if hush {
            let quiet = self.a.snoozed();
            let t = match (quiet, self.a.chosen()) {
                (None, _) => "Snooze notifications".into(),
                (Some(t), 0) => format!("Snoozed until {}", history::clock(t)),
                (Some(t), n) => format!("Snoozed for {}, until {}", nap(n, false), history::clock(t)),
            };
            let more = 20.0;
            let bw = self.g.width(&t, 14.0, F::Med).ceil() + 24.0 + more;
            let b = r(cx - bw / 2.0, y, bw, 44.0);
            self.button(Id::Snooze, b, NONE, DEEP, "", 14.0);
            // The new words fade in
            self.g.enter(shown * self.m().since(self.a.napped.1, 240.0, over(b, 4.0)), (1.0 - shown) * 14.0);
            self.g.text(&t, r(b.x + 12.0, b.y, bw - 24.0 - more, 44.0), 14.0, F::Med, DEEP, Al::L);
            chevron(self.g, r(b.x, b.y, bw + 4.0, 44.0), DEEP);
            self.g.enter(shown, (1.0 - shown) * 14.0);
            self.drop = Some(b);
        }
        let label = match v { View::Disconnected if none => "Add server", View::Disconnected => "Connect", View::Connected => "Disconnect", View::Disconnecting if self.a.updating => "Updating", View::Disconnecting => "Disconnecting", View::Failed(t, _) if *t == "Sign-in refused" => "Sign in again", View::Failed("Sign-in needed", _) => "Sign in", View::Failed(..) => "Try again", _ => "Cancel" };
        self.g.enter(shown, (1.0 - shown) * 14.0);
        let mut b = r(x, self.h - 76.0, w, 48.0);
        let foot = over(b, 6.0);
        let two = self.a.waits();
        let k = self.m().num(K::Split, None, if two { 1.0 } else { 0.0 }, 260.0, foot);
        let half = (w - 12.0) / 2.0;
        b.w = w - (half + 12.0) * k;
        if two {
            self.g.enter(shown * k, (1.0 - shown) * 14.0);
            self.button(Id::Now, r(x + b.w + 12.0, b.y, half, b.h), PRI, rgb(0xFFFFFF), "Reconnect", 16.0);
            self.g.enter(shown, (1.0 - shown) * 14.0);
        }
        let bg = self.m().color(K::Fill, None, if solid { PRI } else { white(0.7) }, 260.0, foot);
        self.button(Id::Primary, b, bg, if solid { rgb(0xFFFFFF) } else { DEEP }, label, 16.0);
    }

    fn panel(&mut self) {
        let x = self.a.base_w - 2.0;
        let b = r(x, 52.0, self.w - 12.0 - x, self.h - 64.0);
        if b.w < 20.0 { return; }
        self.g.fill(b, 8.0, rgb(0xFFFFFF));
        self.g.fill_corners(r(b.x, b.y, b.w, 36.0), 8.0, [true, true, false, false], rgb(0xE3EEF4));
        self.g.clip(b, || {
            self.g.svg("M1.5 7h11v8h-11zM4 7V4.5a3 3 0 0 1 6 0V7", b.x + 16.0, b.y + 10.0, 1.0, 1.6, rgb(0x2C343A));
            self.g.text(&self.a.page_host, r(b.x + 40.0, b.y + 8.0, (b.w - 56.0).max(10.0), 20.0), 13.0, F::Reg, INK, Al::L);
        });
    }

    fn servers(&mut self, x: f32, w: f32, e: f32) {
        self.title(x, w, "Servers");
        let locked = !matches!(self.a.view, View::Disconnected | View::Failed(..));
        let page = self.roll(Page::Servers, x, w);
        let mut y = page.1;
        for i in 0..self.a.cfg.servers.len() {
            let s = &self.a.cfg.servers[i];
            let on = i == self.a.cfg.selected;
            // While connected the buttons are gone, and so is their room
            let (tail, foot) = if locked { (28.0, 16.0) } else { (44.0, 56.0) };
            let h = if on { 256.0 + s.accounts.len() as f32 * 44.0 + tail + foot } else { 60.0 };
            let h = self.m().num(K::Height, Some(Id::Server(i)), h, 280.0, ALL);
            let sel = self.on(Id::Server(i), on, r(x, y, w, h));
            self.g.fill(r(x, y, w, h), 8.0, white(0.42 + 0.3 * sel));
            if !locked { self.state(Id::Server(i), r(x, y, w, 60.0), 8.0); self.hit(Id::Server(i), r(x, y, w, 60.0), true); }
            self.radio(x + 26.0, y + 30.0, 9.0, sel);
            self.g.text(&s.host, r(x + 50.0, y + 10.0, w - 66.0, 20.0), 14.0, F::Med, INK, Al::L);
            self.g.text(match s.path { Path::Auto => "Automatic sign-in", Path::Gateway => "Gateway sign-in", Path::Portal => "Portal first" }, r(x + 50.0, y + 30.0, w - 66.0, 20.0), 13.0, F::Reg, MUTED, Al::L);
            if on {
                self.g.push(r(x, y, w, h));
                let (ix, iw) = (x + 16.0, w - 32.0);
                let mut iy = y + 60.0;
                // The people of this server hang below it on a line from its own mark
                let (cx, tx) = (x + 62.0, x + 84.0);
                let tw = x + w - 16.0 - tx;
                let last = iy + (s.accounts.len() - 1) as f32 * 44.0 + 22.0;
                let twig = C(0x56646E, 0.38);
                self.g.line((x + 26.0, y + 46.0), (x + 26.0, last), 1.5, twig);
                for (n, a) in s.accounts.iter().enumerate() {
                    let b = r(x + 44.0, iy, w - 52.0, 44.0);
                    let (sel, several) = (n == s.account, s.accounts.len() > 1);
                    if !locked { self.state(Id::Account(n), b, 8.0); self.hit(Id::Account(n), b, true); }
                    let k = self.on(Id::Account(n), sel && several, b);
                    let mid = iy + 22.0;
                    self.g.line((x + 26.0, mid), (x + 44.0, mid), 1.5, twig);
                    self.g.circle(cx, mid, 12.0, 0.0, blend(C(PRI.0, 0.14), PRI, k));
                    // A person, or a tick for the one in use
                    self.g.circle(cx, mid - 3.2, 2.7, 1.5, C(DEEP.0, 1.0 - k));
                    self.g.svg("M0 4.2a4.8 4.2 0 0 1 9.6 0", cx - 4.8, mid + 2.0, 1.0, 1.5, C(DEEP.0, 1.0 - k));
                    self.g.svg("M0 4l3.2 3.2l6-6.6", cx - 4.6, mid - 3.8, 1.0, 1.9, C(0xFFFFFF, k));
                    let tw = if several && !locked { tw - 36.0 } else { tw };
                    self.g.clip(r(tx, iy, tw, 44.0), || self.g.text(a.name(), r(tx, iy, tw, 44.0), 14.0, if sel && several { F::Med } else { F::Reg }, INK, Al::L));
                    if !locked && several {
                        let d = r(x + w - 48.0, iy + 4.0, 36.0, 36.0);
                        self.state(Id::DropAccount(n), d, 8.0);
                        self.g.svg("M2 2l8 8M10 2l-8 8", d.x + 12.0, d.y + 12.0, 1.0, 1.6, INK2);
                        self.hit(Id::DropAccount(n), d, true);
                    }
                    iy += 44.0;
                }
                if locked { self.g.text("Disconnect to change server or account.", r(tx, iy, x + w - 8.0 - tx, 28.0), 13.0, F::Reg, MUTED, Al::L); }
                else {
                    let b = r(x + 44.0, iy, w - 52.0, 44.0);
                    self.state(Id::AddAccount, b, 8.0);
                    self.g.svg("M5 0v10M0 5h10", cx - 5.0, iy + 17.0, 1.0, 1.7, DEEP);
                    self.g.text("Add account", r(tx, iy, tw, 44.0), 14.0, F::Med, DEEP, Al::L);
                    self.hit(Id::AddAccount, b, true);
                }
                iy += tail + 16.0;
                self.g.text("Sign-in path", r(ix, iy, iw, 20.0), 14.0, F::Reg, INK, Al::L);
                iy += 26.0;
                self.segments(r(ix, iy, iw, 44.0), &[(Path::Auto, "Automatic"), (Path::Gateway, "Gateway"), (Path::Portal, "Portal first")].map(|(p, n)| (Id::PathSel(p), n, s.path == p)));
                iy += 50.0;
                self.g.text(match s.path { Path::Auto => "Straight to the gateway, portal only if needed.", Path::Gateway => "Skips the portal. One sign-in.", Path::Portal => "May need a second sign-in." }, r(ix, iy, iw, 20.0), 13.0, F::Reg, INK2, Al::L);
                iy += 34.0;
                let bad = !self.a.pin.text.is_empty() && !vpn_core::proto::valid_pin(&self.a.pin.value());
                self.g.text(if bad { "Trusted certificate: not a valid pin-sha256 value" } else { "Trusted certificate (optional)" }, r(ix, iy, iw, 20.0), 14.0, F::Reg, if bad { rgb(0x8C1010) } else { INK }, Al::L);
                iy += 26.0;
                self.field(Id::Pin, r(ix, iy, iw, 44.0), &self.a.pin, "pin-sha256:…", white(0.8));
                if !locked { let b = r(ix, iy + 52.0, 126.0, 36.0); self.button(Id::Remove, b, white(0.7), BERRY, "Remove server", 14.0); }
                self.g.pop();
            }
            y += h + 8.0;
        }
        y += 8.0;
        // The field for a new server and its button swap places softly
        let swap = over(r(x, y, w, 72.0), 4.0);
        let k = self.m().num(K::Split, Some(Id::Add), if self.a.adding { 1.0 } else { 0.0 }, 240.0, swap);
        self.g.enter(e * if self.a.adding { k } else { 1.0 - k }, (1.0 - e) * 14.0);
        if self.a.adding {
            self.field(Id::Draft, r(x, y, w - 88.0, 44.0), &self.a.draft, "vpn.yourcompany.com", white(0.8));
            self.button(Id::Save, r(x + w - 80.0, y, 80.0, 44.0), PRI, rgb(0xFFFFFF), "Save", 14.0);
        } else { self.small(Id::Add, x, y, "Add server", false); }
        y += 44.0;
        if self.a.adding && self.a.draft_bad { self.g.text("That is not a valid server address.", r(x, y + 4.0, w, 20.0), 13.0, F::Reg, rgb(0x8C1010), Al::L); y += 24.0; }
        self.g.enter(e, (1.0 - e) * 14.0);
        self.rolled(page, y);
    }

    /// One choice out of a few, side by side.
    fn segments(&mut self, a: R, all: &[(Id, &str, bool)]) {
        let n = all.len();
        let seg = (a.w - 2.0 * (n - 1) as f32) / n as f32;
        for (k, (id, name, sel)) in all.iter().enumerate() {
            let b = r(a.x + k as f32 * (seg + 2.0), a.y, seg, a.h);
            let (first, last) = (k == 0, k == n - 1);
            let c = [first, last, last, first];
            let k = self.on(*id, *sel, b);
            self.g.fill_corners(b, 8.0, c, blend(white(0.8), PRI, k));
            let hot = self.hot(*id, b);
            if !sel { self.g.fill_corners(b, 8.0, c, C(0x00283C, 0.06 * hot)); }
            if self.a.focus == Some(*id) && self.a.keys { self.g.ring(b.inset(2.0), 6.0, 2.0, if *sel { rgb(0xFFFFFF) } else { DEEP }); }
            self.g.text(name, b, 14.0, F::Med, blend(INK, rgb(0xFFFFFF), k), Al::Ce);
            self.hit(*id, b, true);
        }
    }
    /// Starts a page that scrolls. Returns what it shows, its first line and the clickable parts before it.
    fn roll(&mut self, p: Page, x: f32, w: f32) -> (R, f32, usize) {
        let view = r(x - 6.0, 94.0, w + 12.0, self.h - 94.0 - 16.0);
        let y = 102.0 - self.g.snap(self.m().chase(K::Scroll, Some(Id::Nav(p)), self.a.scroll, self.a.scroll, 0.06, 0.3, ALL));
        self.g.push(view);
        (view, y, self.hits.len())
    }
    fn rolled(&mut self, (view, top, start): (R, f32, usize), y: f32) {
        self.g.pop();
        self.max_scroll = (y - top - (self.h - 24.0 - 102.0)).max(0.0);
        // Parts scrolled out of view cannot be clicked
        let hits = self.hits.split_off(start);
        self.hits.extend(hits.into_iter().filter(|h| h.r.y + h.r.h > view.y && h.r.y < view.y + view.h));
    }

    fn radio(&self, x: f32, y: f32, rad: f32, on: f32) {
        self.g.circle(x, y, rad, 2.0, blend(rgb(0x56646E), PRI, on));
        if on > 0.0 { self.g.circle(x, y, (rad * 0.56) * on, 0.0, PRI); }
    }

    fn stats(&mut self, x: f32, w: f32) {
        self.title(x, w, "Stats");
        let past = self.a.history;
        self.segments(r(x + w - 186.0, 50.0, 186.0, 36.0), &[(Id::Tab(false), "Now", !past), (Id::Tab(true), "History", past)]);
        if past { return self.history(x, w); }
        if self.a.view != View::Connected {
            self.g.para("Live figures appear here once you connect.", x, 102.0, w, 15.0, 22.0, F::Reg, Some(INK2), Al::L);
            return;
        }
        let (dn, up) = self.a.speed.back().copied().unwrap_or((0.0, 0.0));
        let half = (w - 16.0) / 2.0;
        for (i, (name, v, c)) in [("Download", dn, PRI), ("Upload", up, rgb(0xB4540A))].into_iter().enumerate() {
            let sx = x + i as f32 * (half + 16.0);
            self.g.fill(r(sx, 110.5, 14.0, 3.0), 1.5, c);
            self.g.text(name, r(sx + 22.0, 102.0, half - 22.0, 20.0), 13.0, F::Reg, MUTED, Al::L);
            let t = if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
            self.g.text(&t, r(sx, 122.0, half, 32.0), 24.0, F::Reg, INK, Al::L);
            self.g.text("Mbit/s", r(sx + self.g.width(&t, 24.0, F::Reg) + 6.0, 124.0, 60.0, 32.0), 13.0, F::Reg, MUTED, Al::L);
        }
        // Chart: one axis, last 60 seconds
        let card = r(x, 170.0, w, 155.0);
        self.g.fill(card, 8.0, white(CARD));
        let area = over(card, 2.0);
        let top = nice(self.a.speed.iter().fold(0f32, |m, p| m.max(p.0).max(p.1)));
        let tall = self.m().num(K::Top, None, top, 400.0, area);
        // Each new second slides in from the right
        let slide = 1.0 - self.m().since(self.a.moved, 450.0, area);
        let (gx, gx2, gy, gb) = (x + 40.0, x + w - 16.0, card.y + 20.0, card.y + 108.0);
        for (k, v) in [(0.0, top), (0.5, top / 2.0), (1.0, 0.0)] {
            let ly = gy + (gb - gy) * k;
            self.g.line((gx, ly), (gx2, ly), 1.0, rgb(0xB9CAD3));
            self.g.text(&label(v), r(x + 2.0, ly - 8.0, 32.0, 16.0), 11.0, F::Reg, MUTED, Al::Ri);
        }
        self.g.text("1 min ago", r(gx, gb + 6.0, 80.0, 14.0), 11.0, F::Reg, MUTED, Al::L);
        self.g.text("now", r(gx2 - 60.0, gb + 6.0, 60.0, 14.0), 11.0, F::Reg, MUTED, Al::Ri);
        let n = self.a.speed.len();
        let px = |i: usize| gx + (gx2 - gx) * ((60 - n + i) as f32 + slide) / 59.0;
        let py = |v: f32| gb - (gb - gy) * (v / tall).min(1.0);
        let at = self.a.chart_x.map(|m| ((m - gx) / (gx2 - gx) * 59.0).round().clamp(0.0, 59.0) as usize).filter(|i| *i + n >= 60);
        if let Some(i) = at { let lx = gx + (gx2 - gx) * i as f32 / 59.0; self.g.line((lx, gy), (lx, gb), 1.0, rgb(0x56646E)); }
        self.g.push(r(gx - 1.0, gy - 4.0, gx2 - gx + 3.0, gb - gy + 8.0));
        self.g.poly(&self.a.speed.iter().enumerate().map(|(i, p)| (px(i), py(p.1))).collect::<Vec<_>>(), 2.0, rgb(0xB4540A));
        self.g.poly(&self.a.speed.iter().enumerate().map(|(i, p)| (px(i), py(p.0))).collect::<Vec<_>>(), 2.0, PRI);
        self.g.pop();
        if let Some(i) = at {
            let p = self.a.speed[i + n - 60];
            self.g.text(&format!("{} s ago: {:.1} down, {:.1} up", 59 - i, p.0, p.1), r(x, gb + 24.0, w, 18.0), 12.0, F::Reg, INK2, Al::Ce);
        }
        self.hit(Id::Chart, card, false);
        let s = &self.a.sample;
        let st = &self.a.status;
        let or = |v: String| if v.is_empty() { "Unknown".to_string() } else { v };
        let rows = [
            ("Received / sent", format!("{} / {}", bytes(s.rx), bytes(s.tx))),
            ("Latency", match self.a.latency { Some(Some(ms)) => format!("{ms} ms"), Some(None) => "No reply".into(), None => "Measuring".into() }),
            ("Transport", or(st.transport.clone())),
            ("Cipher (TLS)", or(st.cipher.clone())),
            ("Adapter", format!("Wintun, MTU {}", s.mtu)),
            ("DNS", s.dns.map_or("None".into(), |d| d.to_string())),
            ("Routes", or(s.routes.clone())),
            ("Device check (HIP)", if st.hip_requested { "Requested, not sent" } else { "Not requested" }.into()),
        ];
        for (i, (k, v)) in rows.into_iter().enumerate() {
            let y = 341.0 + i as f32 * 27.0;
            self.g.text(k, r(x, y, 140.0, 20.0), 14.0, F::Reg, MUTED, Al::L);
            self.g.text(&v, r(x + 130.0, y, w - 130.0, 20.0), 14.0, F::Med, INK, Al::Ri);
        }
    }

    fn history(&mut self, x: f32, w: f32) {
        let page = self.roll(Page::Stats, x, w);
        let mut y = page.1;
        let now = crate::now();
        let live = self.a.current();
        let none = vec![];
        let past = self.a.past.as_ref().unwrap_or(&none);
        let all = || live.iter().chain(past.iter().rev());
        if all().next().is_none() {
            self.g.para("Your sessions appear here from now on: when, how long, how much data and how each one ended. They stay on this PC.", x, y, w, 15.0, 22.0, F::Reg, Some(INK2), Al::L);
            return self.rolled(page, y);
        }
        // The last 30 days in short
        let (mut n, mut lost, mut secs, mut rx, mut tx) = (0, 0, 0, 0, 0);
        for s in all().filter(|s| s.end + 30 * 86400 > now) { n += 1; lost += s.lost as u32; secs += s.end.saturating_sub(s.start); rx += s.rx; tx += s.tx; }
        self.g.fill(r(x, y, w, 96.0), 8.0, white(CARD));
        self.g.text("Last 30 days", r(x + 16.0, y + 12.0, w - 32.0, 20.0), 13.0, F::Reg, MUTED, Al::L);
        let t = format!("{n} session{}{}", if n == 1 { "" } else { "s" }, if lost > 0 { format!(", {lost} lost") } else { String::new() });
        self.g.text(&t, r(x + 16.0, y + 12.0, w - 32.0, 20.0), 13.0, F::Reg, MUTED, Al::Ri);
        let mut cx = x + 16.0;
        for (part, v, k) in [(0.42, history::span(secs), "Connected"), (0.31, bytes(rx), "Received"), (0.27, bytes(tx), "Sent")] {
            let col = (w - 32.0) * part;
            self.g.text(&v, r(cx, y + 38.0, col, 24.0), 17.0, F::Med, INK, Al::L);
            self.g.text(k, r(cx, y + 62.0, col, 20.0), 13.0, F::Reg, MUTED, Al::L);
            cx += col;
        }
        y += 96.0;
        // Server and account only where they tell sessions apart
        let first = all().next().map(|s| (&s.server, &s.user));
        let several = all().any(|s| Some((&s.server, &s.user)) != first);
        let h = if several { 100.0 } else { 80.0 };
        let mut day = 0;
        for (i, s) in all().enumerate() {
            if s.day != day {
                day = s.day;
                if y > -40.0 && y < self.h { self.g.text(&history::date(s.start, now), r(x, y + 12.0, w, 28.0), 14.0, F::Med, INK, Al::L); }
                y += 44.0;
            }
            if y > -h && y < self.h {
                let going = i == 0 && live.is_some();
                self.g.fill(r(x, y, w, h), 8.0, white(CARD));
                let (tx, tw) = (x + 16.0, w - 32.0);
                let end = if going { "now".into() } else if history::day(s.end) != s.day { format!("{}, {}", history::date(s.end, now), history::clock(s.end)) } else { history::clock(s.end) };
                self.g.text(&format!("{} to {end}", history::clock(s.start)), r(tx, y + 10.0, tw, 20.0), 14.0, F::Med, INK, Al::L);
                self.g.text(&history::span(s.end.saturating_sub(s.start)), r(tx, y + 10.0, tw, 20.0), 14.0, F::Med, INK, Al::Ri);
                self.g.text(&format!("{} down, {} up", bytes(s.rx), bytes(s.tx)), r(tx, y + 30.0, tw, 20.0), 13.0, F::Reg, INK2, Al::L);
                let ink = if s.lost { rgb(0x8C1010) } else if going { rgb(0x0E4D2A) } else { MUTED };
                self.g.clip(r(tx, y + 50.0, tw, 20.0), || self.g.text(&s.how, r(tx, y + 50.0, tw, 20.0), 13.0, F::Reg, ink, Al::L));
                if several { self.g.clip(r(tx, y + 70.0, tw, 20.0), || self.g.text(&format!("{}, {}", if s.user.is_empty() { "Unknown account" } else { &s.user }, s.server), r(tx, y + 70.0, tw, 20.0), 13.0, F::Reg, MUTED, Al::L)); }
            }
            y += h + 8.0;
        }
        if !past.is_empty() {
            y += 8.0;
            let label = "Clear history";
            let b = r(x, y, self.g.width(label, 14.0, F::Med).ceil() + 32.0, 44.0);
            self.button(Id::Wipe, b, white(0.7), BERRY, label, 14.0);
            y += 44.0;
        }
        self.rolled(page, y);
    }

    fn log(&mut self, x: f32, w: f32) {
        self.title(x, w, "Log");
        let b = r(x, 102.0, w, self.h - 102.0 - 60.0);
        self.g.fill(b, 8.0, white(CARD));
        if self.a.focus == Some(Id::LogBox) && self.a.keys { self.g.ring(b, 8.0, 2.0, DEEP); }
        let inner = r(b.x + 16.0, b.y + 12.0, b.w - 32.0, b.h - 24.0);
        // Lines are measured once per width, not on every frame
        let tall = |l: &(std::cell::Cell<(f32, f32)>, String)| {
            if l.0.get().0 != inner.w { l.0.set((inner.w, self.g.para(&l.1, 0.0, 0.0, inner.w, 12.0, 20.0, F::Mono, None, Al::L) + 4.0)); }
            l.0.get().1
        };
        let total: f32 = self.a.log.iter().map(tall).sum();
        let max = (total - inner.h).max(0.0);
        let from = max - self.a.scroll.min(max);
        let mut y = inner.y - self.g.snap(self.m().chase(K::Scroll, Some(Id::LogBox), from, from, 0.06, 0.3, over(b, 2.0)));
        self.g.push(inner);
        for l in &self.a.log {
            let h = tall(l);
            if y + h > inner.y && y < inner.y + inner.h { self.g.para(&l.1, inner.x, y + 2.0, inner.w, 12.0, 20.0, F::Mono, Some(rgb(0x232B31)), Al::L); }
            y += h;
        }
        self.g.pop();
        self.max_scroll = max;
        self.hit(Id::LogBox, b, true);
        self.g.text("Cookies and sign-in links are never written here.", r(x, self.h - 44.0, w, 20.0), 13.0, F::Reg, INK2, Al::L);
    }

    fn settings(&mut self, x: f32, w: f32) {
        self.title(x, w, "Settings");
        let page = self.roll(Page::Settings, x, w);
        // Version and updates come first, so that a new one is seen at once
        let live = !matches!(self.a.view, View::Disconnected | View::Failed(..));
        let (text, button) = match &self.a.update {
            State::Unknown => (String::new(), "Check now"),
            State::Checking => ("Asking GitHub.".into(), ""),
            State::Latest => ("This is the newest version.".into(), "Check now"),
            State::Available(r) => (format!("Version {} is available.{}", r.version, if live { " Your VPN reconnects afterwards." } else { "" }), "Update"),
            State::Downloading(v, _) => (format!("Downloading version {v}."), ""),
            State::Approve => ("Windows asks for your permission.".into(), ""),
            State::Installing => ("Installing. This takes a few seconds.".into(), ""),
            State::Updated => ("Updated just now.".into(), "Check now"),
            State::Failed(e) => (e.clone(), "Try again"),
        };
        let bw = if button.is_empty() { 0.0 } else { self.g.width(button, 14.0, F::Med).ceil() + 32.0 };
        let tw = w - 32.0 - if bw > 0.0 { bw + 12.0 } else { 0.0 };
        let th = if text.is_empty() { 0.0 } else { self.g.para(&text, 0.0, 0.0, tw, 13.0, 20.0, F::Reg, None, Al::L) };
        // One bar for the whole update: the download is most of it, and the last part creeps on
        let goal = match &self.a.update {
            State::Downloading(_, k) => Some(0.02 + 0.68 * k),
            State::Approve => Some(0.7),
            State::Installing => Some(0.7 + 0.27 * (1.0 - (-self.m().secs(self.a.said) / 4.0).exp())),
            _ => None,
        };
        let room = self.m().num(K::Height, Some(Id::Update), if goal.is_some() { 14.0 } else { 0.0 }, 240.0, ALL);
        // What is below moves along when the text takes more room
        let tall = self.m().num(K::Height, Some(Id::News), (th + 44.0).max(68.0), 240.0, ALL);
        let card = r(x, page.1, w, tall + room);
        self.g.fill(card, 8.0, white(CARD));
        let y = card.y + (card.h - room - 20.0 - th) / 2.0;
        if let Some(goal) = goal {
            let b = r(x + 16.0, card.y + card.h - 20.0, w - 32.0, 4.0);
            let k = self.m().chase(K::Bar, Some(Id::Update), 0.0, goal, 0.16, 0.0, over(b, 2.0));
            self.g.fill(b, 2.0, C(0x004F71, 0.22 * room / 14.0));
            self.g.fill(r(b.x, b.y, (b.w * k).max(4.0), 4.0), 2.0, C(PRI.0, room / 14.0));
        }
        self.g.text(&format!("VPN Connect {}", crate::update::version()), r(x + 16.0, y, tw, 20.0), 14.0, F::Med, INK, Al::L);
        if th > 0.0 { self.g.para(&text, x + 16.0, y + 20.0, tw, 13.0, 20.0, F::Reg, Some(if matches!(self.a.update, State::Failed(_)) { rgb(0x8C1010) } else { INK2 }), Al::L); }
        if bw > 0.0 {
            let go = matches!(self.a.update, State::Available(_));
            self.button(Id::Update, r(x + w - 12.0 - bw, card.y + (card.h - 44.0) / 2.0, bw, 44.0), if go { PRI } else { white(0.7) }, if go { rgb(0xFFFFFF) } else { DEEP }, button, 14.0);
        }
        // The tabs, with a marker that glides to the open one
        let ty = card.y + card.h + 10.0;
        let names = ["General", "Connection", "Notifications", "Shortcuts"];
        let ws = names.map(|n| self.g.width(n, 13.5, F::Med).ceil() + 12.0);
        let gap = ((w - ws.iter().sum::<f32>()) / 3.0).min(28.0);
        self.g.fill(r(x, ty + 38.0, w, 1.0), 0.0, C(0x004F71, 0.2));
        let mut tx = x;
        for (i, n) in names.into_iter().enumerate() {
            let (b, cur) = (r(tx, ty + 1.0, ws[i], 34.0), self.a.tab as usize == i);
            let id = Id::Set(i as u8);
            self.state(id, b, 8.0);
            self.g.text(n, b, 13.5, F::Med, blend(rgb(0x2C343A), rgb(0x004F71), self.on(id, cur, b)), Al::Ce);
            self.hit(id, r(tx - 4.0, ty - 2.0, ws[i] + 8.0, 42.0), true);
            if cur {
                let all = r(x - 4.0, ty + 30.0, w + 8.0, 14.0);
                let (mx, mw) = (self.m().num(K::Tab, None, tx - x + 4.0, 260.0, all), self.m().num(K::Tab, Some(Id::Set(0)), ws[i] - 8.0, 260.0, all));
                self.g.fill_corners(r(x + mx, ty + 36.0, mw, 3.0), 3.0, [true, true, false, false], PRI);
            }
            tx += ws[i] + gap;
        }
        let top = ty + 50.0;
        let e = self.m().since(self.a.tabbed, 220.0, r(x - 6.0, top - 6.0, w + 12.0, self.h));
        let before = self.base;
        self.base = (before.0 * e, before.1 + (1.0 - e) * 10.0);
        self.dim(1.0);
        let end = match self.a.tab { 0 => self.general(x, top, w), 1 => self.connection(x, top, w), 2 => self.notices(x, top, w), _ => self.shortcuts(x, top, w) };
        self.base = before;
        self.dim(1.0);
        self.rolled(page, end);
    }
    /// A switch with its name, and a line below that explains it. Returns where the next row starts.
    fn row(&mut self, n: u8, name: &str, sub: &str, on: bool, live: bool, x: f32, y: f32, w: f32) -> f32 {
        let (id, h) = (Id::Toggle(n), if sub.is_empty() { 46.0 } else { 54.0 });
        self.dim(if live { 1.0 } else { 0.45 });
        self.g.text(name, r(x + 16.0, y + if sub.is_empty() { 13.0 } else { 8.0 }, w - 90.0, 20.0), 14.0, F::Reg, INK, Al::L);
        if !sub.is_empty() { self.g.text(sub, r(x + 16.0, y + 27.0, w - 90.0, 18.0), 12.5, F::Reg, MUTED, Al::L); }
        let t = r(x + w - 64.0, y + (h - 28.0) / 2.0, 48.0, 28.0);
        let k = self.on(id, on, t);
        self.g.fill(t, 14.0, C(PRI.0, k));
        if k < 1.0 { self.g.ring(t, 14.0, 2.0, blend(rgb(0x56646E), PRI, k)); }
        self.g.circle(t.x + 14.0 + 20.0 * k, t.y + 14.0, 8.0, 0.0, blend(rgb(0x56646E), rgb(0xFFFFFF), k));
        if live { self.state(id, t, 14.0); self.hit(id, r(x, y, w, h), true); }
        self.dim(1.0);
        y + h
    }
    fn general(&mut self, x: f32, top: f32, w: f32) -> f32 {
        let c = &self.a.cfg;
        self.g.fill(r(x, top, w, 236.0), 8.0, white(CARD));
        let mut y = self.row(1, "Start with Windows", "", c.boot, true, x, top + 4.0, w);
        y = self.row(4, "Look for updates", "", c.updates, true, x, y, w);
        self.g.text("When I close the window", r(x + 16.0, y, w - 32.0, 38.0), 14.0, F::Reg, INK, Al::L);
        self.segments(r(x + 16.0, y + 38.0, w - 32.0, 40.0), &[(Close::Ask, "Ask"), (Close::Tray, "Keep in tray"), (Close::Quit, "Quit")].map(|(k, n)| (Id::Closing(k), n, c.close == k)));
        self.row(8, "Ask before quitting", "", c.ask, true, x, y + 84.0, w);
        let label = "Keep the icon visible";
        self.small(Id::Icon, x, top + 248.0, label, false);
        self.small(Id::Quit, x + self.g.width(label, 14.0, F::Med).ceil() + 42.0, top + 248.0, "Quit VPN Connect", true);
        top + 292.0
    }
    fn connection(&mut self, x: f32, top: f32, w: f32) -> f32 {
        let c = &self.a.cfg;
        // The limit unfolds below its switch
        let more = if !c.retry { 0.0 } else if c.limit == Limit::Always { 52.0 } else { 96.0 };
        let more = self.m().num(K::Height, Some(Id::Toggle(3)), more, 260.0, ALL);
        self.g.fill(r(x, top, w, 146.0 + more), 8.0, white(CARD));
        let mut y = self.row(0, "Stay signed in to Microsoft", "", c.keep, true, x, top + 4.0, w);
        y = self.row(2, "Connect when the app opens", "", c.auto, true, x, y, w);
        y = self.row(3, "Reconnect automatically", "", c.retry, true, x, y, w);
        if more > 0.0 {
            self.g.push(r(x, y, w, more));
            self.segments(r(x + 16.0, y, w - 32.0, 40.0), &[(Limit::Always, "Always"), (Limit::Minutes, "For a time"), (Limit::Attempts, "A few times")].map(|(l, n)| (Id::Limit(l), n, c.limit == l)));
            if c.limit != Limit::Always {
                let sy = y + 48.0;
                self.g.text("Stop trying after", r(x + 16.0, sy, 130.0, 40.0), 14.0, F::Reg, INK, Al::L);
                let v = amount(c.limit, if c.limit == Limit::Minutes { c.minutes } else { c.attempts });
                for (id, bx, d) in [(Id::Less, x + w - 188.0, "M1 6h10"), (Id::More, x + w - 56.0, "M1 6h10M6 1v10")] {
                    let b = r(bx, sy, 40.0, 40.0);
                    self.g.fill(b, 8.0, white(0.8));
                    self.state(id, b, 8.0);
                    self.g.svg(d, b.x + 14.0, b.y + 14.0, 1.0, 1.7, DEEP);
                    self.hit(id, b, true);
                }
                self.g.text(&v, r(x + w - 148.0, sy, 92.0, 40.0), 14.0, F::Med, INK, Al::Ce);
            }
            self.g.pop();
        }
        let y = top + 158.0 + more;
        let saved = c.saved().len();
        if saved > 0 { self.small(Id::Forget, x, y, if saved > 1 { "Forget saved Microsoft sign-ins" } else { "Forget saved Microsoft sign-in" }, true); }
        else { self.g.text("No saved Microsoft sign-in", r(x, y, w, 44.0), 14.0, F::Reg, INK2, Al::L); }
        y + 44.0
    }
    fn notices(&mut self, x: f32, top: f32, w: f32) -> f32 {
        let (c, quiet) = (&self.a.cfg, self.a.snoozed());
        self.g.fill(r(x, top, w, 200.0), 8.0, white(CARD));
        let mut y = self.row(7, "Show notifications", "", c.notify, true, x, top + 4.0, w);
        y = self.row(5, "Only problems", "A lost connection, a failure or a sign-in", c.silent, c.notify, x, y, w);
        self.dim(if c.notify { 1.0 } else { 0.45 });
        self.g.text(&quiet.map_or("Snooze for".into(), |t| format!("Snoozed until {}", history::clock(t))), r(x + 16.0, y, w - 120.0, 44.0), 14.0, F::Reg, INK, Al::L);
        if quiet.is_some() && c.notify {
            let bw = self.g.width("Turn on", 14.0, F::Med).ceil() + 24.0;
            self.button(Id::Nap(0), r(x + w - 4.0 - bw, y + 4.0, bw, 36.0), NONE, DEEP, "Turn on", 14.0);
        }
        let n = self.hits.len();
        self.segments(r(x + 16.0, y + 44.0, w - 32.0, 40.0), &[(15, "15 min"), (30, "30 min"), (45, "45 min"), (60, "1 hour")].map(|(n, t)| (Id::Nap(n), t, n == self.a.chosen())));
        if !c.notify { self.hits.truncate(n); }
        self.dim(1.0);
        self.small(Id::Example, x, top + 212.0, "Show an example", false);
        top + 256.0
    }
    fn shortcuts(&mut self, x: f32, top: f32, w: f32) -> f32 {
        let c = &self.a.cfg;
        self.g.fill(r(x, top, w, 220.0), 8.0, white(CARD));
        let mut y = self.row(9, "Keyboard shortcuts", "They work in every program", c.shortcuts, true, x, top + 4.0, w);
        for (i, (name, sub)) in [("Connect", "To the server you chose last"), ("Disconnect", ""), ("Quit", "")].into_iter().enumerate() {
            let (id, on, rec) = (Id::Key(i as u8), c.shortcuts, self.a.rec == Some(i));
            let sub = if on && self.a.taken[i] { "Another program uses these keys" } else { sub };
            self.dim(if on { 1.0 } else { 0.45 });
            self.g.text(name, r(x + 16.0, y + if sub.is_empty() { 16.0 } else { 7.0 }, 180.0, 20.0), 14.0, F::Reg, INK, Al::L);
            self.g.text(sub, r(x + 16.0, y + 26.0, 200.0, 18.0), 12.5, F::Reg, if on && self.a.taken[i] { WINE } else { MUTED }, Al::L);
            let keys = if rec { vec!["Press the new keys".to_string()] } else { crate::keys::names(c.keys[i]) };
            let ws: Vec<f32> = keys.iter().map(|k| self.g.width(k, 12.0, F::Med).ceil() + 14.0).collect();
            let all = ws.iter().sum::<f32>() + 4.0 * (ws.len() - 1) as f32;
            let b = r(x + w - 16.0 - all - 6.0, y + 8.0, all + 12.0, 36.0);
            if on { self.state(id, b, 8.0); self.hit(id, b, true); }
            let mut kx = b.x + 6.0;
            for (k, kw) in keys.iter().zip(&ws) {
                let q = r(kx, y + 13.0, *kw, 26.0);
                self.g.fill(r(q.x - 1.0, q.y, q.w + 2.0, q.h + 2.0), 7.0, C(0x004F71, 0.14));
                self.g.fill(q, 6.0, if rec { PRI } else { rgb(0xFFFFFF) });
                self.g.text(k, q, 12.0, F::Med, if rec { rgb(0xFFFFFF) } else { rgb(0x00344B) }, Al::Ce);
                kx += kw + 4.0;
            }
            self.dim(1.0);
            y += 52.0;
        }
        let bad = !self.a.key_note.is_empty();
        let note = if bad { &self.a.key_note } else if self.a.rec.is_some() { "At least two of Ctrl, Alt, Shift and Windows, plus one other key. Esc keeps the old ones." } else { "Click a shortcut to choose other keys." };
        let h = self.g.para(note, x, top + 230.0, w, 13.0, 20.0, F::Reg, Some(if bad { WINE } else { INK2 }), Al::L);
        top + 230.0 + h
    }
}

/// Axis top: 1, 2 or 5 times a power of ten, never below 1 Mbit/s
fn nice(v: f32) -> f32 {
    let v = v.max(1.0);
    let p = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * p).find(|t| *t >= v * 0.999).unwrap_or(10.0 * p)
}
fn label(v: f32) -> String { if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.1}") } }
pub fn bytes(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 { format!("{:.2} GB", f / 1e9) } else if f >= 1e6 { format!("{:.0} MB", f / 1e6) } else { format!("{:.0} KB", f / 1e3) }
}

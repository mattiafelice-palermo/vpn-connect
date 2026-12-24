//! Everything that moves. A page asks for "this value, on its way to that one" while it draws. What has not
//! arrived yet marks its part of the window for the next frame, and frames stop once everything has.
use crate::{gfx::{r, C, R}, ui::Id};
use std::{cell::{Cell, RefCell}, collections::HashMap, time::Instant};

/// The whole window.
pub const ALL: R = r(0.0, 0.0, 1e5, 1e5);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum K { Hover, Press, On, Nav, Tile, TileInk, Head, Line, Solid, Bar, Logo, Split, Fill, Height, Scroll, Top, Tab, Ask, Drop }

struct T { from: [f32; 4], to: [f32; 4], cur: [f32; 4], t0: Instant, seen: u32 }

pub struct Motion { map: RefCell<HashMap<(K, Option<Id>), T>>, now: Cell<Instant>, dt: Cell<f32>, frame: Cell<u32>, next: RefCell<Vec<R>>, on: Cell<bool> }

impl Motion {
    pub fn new() -> Self { Motion { map: Default::default(), now: Cell::new(Instant::now()), dt: Cell::new(0.0), frame: Cell::new(0), next: Default::default(), on: Cell::new(true) } }
    /// Follows Windows' own switch for animation effects.
    pub fn allow(&self, on: bool) { self.on.set(on); }
    pub fn allowed(&self) -> bool { self.on.get() }
    pub fn begin(&self) {
        let n = Instant::now();
        // After a pause things continue from where they were instead of leaping
        self.dt.set((n - self.now.replace(n)).as_secs_f32().min(0.034));
        self.frame.set(self.frame.get().wrapping_add(1));
        self.next.borrow_mut().clear();
    }
    /// What was not drawn this time starts afresh when it comes back.
    pub fn end(&self) { let f = self.frame.get(); self.map.borrow_mut().retain(|_, t| t.seen == f); }
    pub fn clear(&self) { self.map.borrow_mut().clear(); self.next.borrow_mut().clear(); }
    pub fn moving(&self) -> bool { !self.next.borrow().is_empty() }
    /// The parts that need drawing again.
    pub fn take(&self) -> Vec<R> { self.next.take() }
    /// Parts that touch become one, so nothing is drawn twice.
    pub fn again(&self, mut a: R) {
        let mut v = self.next.borrow_mut();
        while let Some(i) = v.iter().position(|b| a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h) {
            let b = v.swap_remove(i);
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            a = r(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y);
        }
        v.push(a);
    }
    fn all4(&self, k: K, id: Option<Id>, to: [f32; 4], ms: f32, area: R) -> [f32; 4] {
        let (mut m, now) = (self.map.borrow_mut(), self.now.get());
        let t = m.entry((k, id)).or_insert(T { from: to, to, cur: to, t0: now, seen: 0 });
        t.seen = self.frame.get();
        if t.to != to { (t.from, t.to, t.t0) = (t.cur, to, now); }
        if t.cur != to {
            let x = (now - t.t0).as_secs_f32() * 1000.0 / ms;
            if x >= 1.0 || !self.on.get() { t.cur = to; }
            else { let e = ease(x); for i in 0..4 { t.cur[i] = t.from[i] + (to[i] - t.from[i]) * e; } self.again(area); }
        }
        t.cur
    }
    /// A number on its way to `v`, arriving after `ms`.
    pub fn num(&self, k: K, id: Option<Id>, v: f32, ms: f32, area: R) -> f32 { self.all4(k, id, [v, 0.0, 0.0, 0.0], ms, area)[0] }
    pub fn color(&self, k: K, id: Option<Id>, c: C, ms: f32, area: R) -> C {
        let f = |s: u32| (c.0 >> s & 255) as f32;
        let v = self.all4(k, id, [f(16), f(8), f(0), c.1], ms, area);
        let b = |x: f32| x.round() as u32;
        C(b(v[0]) << 16 | b(v[1]) << 8 | b(v[2]), v[3])
    }
    /// Follows a goal that itself keeps changing, such as scrolling. `start` is used when it first appears.
    pub fn chase(&self, k: K, id: Option<Id>, start: f32, to: f32, tau: f32, eps: f32, area: R) -> f32 {
        let mut m = self.map.borrow_mut();
        let t = m.entry((k, id)).or_insert(T { from: [0.0; 4], to: [0.0; 4], cur: [start, 0.0, 0.0, 0.0], t0: self.now.get(), seen: 0 });
        // One step per frame, however many parts it is drawn in
        if std::mem::replace(&mut t.seen, self.frame.get()) != self.frame.get() { t.cur[0] += (to - t.cur[0]) * (1.0 - (-self.dt.get() / tau).exp()); }
        if (to - t.cur[0]).abs() < eps || !self.on.get() { t.cur[0] = to; } else { self.again(area); }
        t.cur[0]
    }
    /// 0 to 1 over `ms` since `t0`.
    pub fn since(&self, t0: Instant, ms: f32, area: R) -> f32 {
        let x = self.now.get().saturating_duration_since(t0).as_secs_f32() * 1000.0 / ms;
        if x >= 1.0 || !self.on.get() { 1.0 } else { self.again(area); ease(x) }
    }
    pub fn secs(&self, t0: Instant) -> f32 { self.now.get().saturating_duration_since(t0).as_secs_f32() }
}

/// The design's easing curve: quick off the mark, soft landing
pub fn ease(x: f32) -> f32 { bezier(x, 0.2, 0.0) }
/// For the window itself: starts softly too, because its large steps are easy to see
pub fn glide(x: f32) -> f32 { bezier(x, 0.4, 0.2) }
/// cubic-bezier(p, 0, q, 1)
fn bezier(x: f32, p: f32, q: f32) -> f32 {
    let (mut a, mut b) = (0f32, 1f32);
    for _ in 0..16 { let t = (a + b) / 2.0; let u = 1.0 - t; if 3.0 * u * u * t * p + 3.0 * u * t * t * q + t * t * t < x { a = t } else { b = t } }
    let t = (a + b) / 2.0;
    3.0 * (1.0 - t) * t * t + t * t * t
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    const A: R = r(0.0, 0.0, 10.0, 10.0);

    fn run(m: &Motion, f: impl Fn(&Motion) -> f32) -> Vec<f32> {
        let mut v = vec![];
        for _ in 0..400 {
            m.begin();
            v.push(f(m));
            m.end();
            if !m.moving() { break; }
            std::thread::sleep(Duration::from_millis(2));
        }
        v
    }
    #[test]
    fn arrives_and_stops() {
        let m = Motion::new();
        assert_eq!(run(&m, |m| m.num(K::On, None, 0.0, 60.0, A)), [0.0]);
        let v = run(&m, |m| m.num(K::On, None, 1.0, 60.0, A));
        assert!(v.len() > 5 && v.windows(2).all(|w| w[1] >= w[0]) && *v.last().unwrap() == 1.0);
        let v = run(&m, |m| m.chase(K::Bar, None, 0.0, 0.5, 0.02, 0.01, A));
        assert!(v.len() > 5 && *v.last().unwrap() == 0.5);
    }
    #[test]
    fn switched_off_in_windows() {
        let m = Motion::new();
        m.allow(false);
        run(&m, |m| m.num(K::On, None, 0.0, 60.0, A));
        assert_eq!(run(&m, |m| m.num(K::On, None, 1.0, 60.0, A)), [1.0]);
        assert_eq!(run(&m, |m| m.chase(K::Bar, None, 0.0, 0.5, 0.2, 0.0, A)), [0.5]);
        assert_eq!(run(&m, |m| m.since(Instant::now(), 200.0, A)), [1.0]);
    }
    #[test]
    fn one_step_per_frame_and_parts_that_touch_join() {
        let m = Motion::new();
        m.begin();
        std::thread::sleep(Duration::from_millis(5));
        m.begin();
        let a = m.chase(K::Bar, None, 0.0, 1.0, 0.1, 0.0, A);
        assert_eq!(a, m.chase(K::Bar, None, 0.0, 1.0, 0.1, 0.0, A));
        m.again(r(50.0, 0.0, 10.0, 10.0));
        assert_eq!(m.take().len(), 2);
        m.again(A);
        m.again(r(50.0, 0.0, 10.0, 10.0));
        m.again(r(5.0, 0.0, 50.0, 10.0));
        assert_eq!(m.take(), [r(0.0, 0.0, 60.0, 10.0)]);
    }
    #[test]
    fn curves() { for f in [ease, glide] { assert!(f(0.0) < 0.001 && f(1.0) > 0.999 && (0..100).all(|i| f(i as f32 / 100.0) <= f((i + 1) as f32 / 100.0) + 1e-4)); } }
}

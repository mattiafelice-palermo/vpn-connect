//! One-line text field: typing, selection, clipboard.
use vpn_core::wide;
use windows::Win32::{Foundation::*, System::{DataExchange::*, Memory::*}, UI::Input::KeyboardAndMouse::*};

#[derive(Default)]
pub struct Edit { pub text: Vec<char>, pub caret: usize, pub anchor: usize, pub secret: bool }

pub fn shift() -> bool { unsafe { GetKeyState(VK_SHIFT.0 as i32) < 0 } }
pub fn ctrl() -> bool { unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 } }

impl Edit {
    pub fn set(&mut self, s: &str) { self.text = s.chars().collect(); self.caret = self.text.len(); self.anchor = self.caret; }
    pub fn value(&self) -> String { self.text.iter().collect::<String>().trim().to_string() }
    pub fn shown(&self) -> String { if self.secret { "•".repeat(self.text.len().min(400)) } else { self.text.iter().collect() } }
    pub fn range(&self) -> (usize, usize) { (self.caret.min(self.anchor), self.caret.max(self.anchor)) }
    fn cut(&mut self) -> bool { let (a, b) = self.range(); self.text.drain(a..b); self.caret = a; self.anchor = a; a != b }
    fn insert(&mut self, s: &str) {
        self.cut();
        for c in s.chars().filter(|c| !c.is_control()) { if self.text.len() < 16384 { self.text.insert(self.caret, c); self.caret += 1; } }
        self.anchor = self.caret;
    }
    pub fn char(&mut self, c: char) { if !c.is_control() { self.insert(&c.to_string()); } }
    /// Returns true when the key was used.
    pub fn key(&mut self, k: VIRTUAL_KEY, hwnd: HWND) -> bool {
        let n = self.text.len();
        let to = |s: &mut Edit, p: usize| { s.caret = p; if !shift() { s.anchor = p; } };
        match k {
            VK_LEFT => { let p = if ctrl() { 0 } else { self.caret.saturating_sub(1) }; to(self, p) }
            VK_RIGHT => { let p = if ctrl() { n } else { (self.caret + 1).min(n) }; to(self, p) }
            VK_HOME => to(self, 0),
            VK_END => to(self, n),
            VK_BACK => { if !self.cut() && self.caret > 0 { self.caret -= 1; self.text.remove(self.caret); self.anchor = self.caret; } }
            VK_DELETE => { if !self.cut() && self.caret < n { self.text.remove(self.caret); } }
            VK_A if ctrl() => { self.anchor = 0; self.caret = n; }
            VK_C | VK_X if ctrl() => { let (a, b) = self.range(); if !self.secret && a != b { copy(hwnd, &self.text[a..b].iter().collect::<String>()); if k == VK_X { self.cut(); } } }
            VK_V if ctrl() => if let Some(s) = paste(hwnd) { self.insert(&s) },
            _ => return false,
        }
        true
    }
}

pub fn copy(h: HWND, s: &str) {
    unsafe {
        if OpenClipboard(Some(h)).is_err() { return; }
        let _ = EmptyClipboard();
        let w = wide(s);
        if let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
            let p = GlobalLock(g) as *mut u16;
            if !p.is_null() { std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); let _ = GlobalUnlock(g); let _ = SetClipboardData(13, Some(HANDLE(g.0))); }
        }
        let _ = CloseClipboard();
    }
}
fn paste(h: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(h)).ok()?;
        let r = GetClipboardData(13).ok().and_then(|d| {
            let g = HGLOBAL(d.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() { return None; }
            let max = GlobalSize(g) / 2;
            let n = (0..max).take_while(|i| *p.add(*i) != 0).count();
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(g);
            Some(s)
        });
        let _ = CloseClipboard();
        r
    }
}

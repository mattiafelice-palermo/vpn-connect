//! Past sessions, one line each in a file on this PC, and the words for dates and times.
use crate::config::dir;
use serde::{Deserialize, Serialize};
use std::{io::Write, path::PathBuf};
use windows::Win32::{Foundation::*, Globalization::*, System::Time::*};

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Session {
    pub server: String,
    pub user: String,
    /// Unix seconds
    pub start: u64,
    pub end: u64,
    pub rx: u64,
    pub tx: u64,
    /// How it ended, in a sentence, and whether nobody wanted it to
    pub how: String,
    pub lost: bool,
    /// Year, month and day of the start, worked out once
    #[serde(skip)]
    pub day: u32,
}

const KEEP: usize = 1000;
fn file() -> PathBuf { dir().join("history.jsonl") }
/// The session under way, so that it is not forgotten if the app or the PC stops.
fn open() -> PathBuf { dir().join("session.json") }

fn line(s: &Session) -> Vec<u8> { let mut b = serde_json::to_vec(s).unwrap_or_default(); b.push(b'\n'); b }
fn replace(to: PathBuf, b: &[u8]) {
    let _ = std::fs::create_dir_all(dir());
    let tmp = to.with_extension("tmp");
    if std::fs::write(&tmp, b).is_ok() { let _ = std::fs::rename(tmp, to); }
}

/// Oldest first. A damaged line costs only itself.
pub fn load() -> Vec<Session> {
    let b = std::fs::read(file()).unwrap_or_default();
    let mut v: Vec<Session> = b.split(|c| *c == b'\n').filter_map(|l| serde_json::from_slice(l).ok()).collect();
    if v.len() > KEEP { v.drain(..v.len() - KEEP); }
    for s in &mut v { s.day = day(s.start); }
    v
}
pub fn add(s: &Session) {
    let _ = std::fs::create_dir_all(dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file()) { let _ = f.write_all(&line(s)); }
    let _ = std::fs::remove_file(open());
}
pub fn keep(s: &Session) { replace(open(), &line(s)); }
pub fn clear() { let _ = std::fs::remove_file(file()); }
/// At the start: files a session that never got its end, and drops the oldest ones.
pub fn tidy() {
    if let Some(mut s) = std::fs::read(open()).ok().and_then(|b| serde_json::from_slice::<Session>(&b).ok()) {
        (s.how, s.lost) = ("The app or the PC stopped.".into(), true);
        add(&s);
    }
    let b = std::fs::read(file()).unwrap_or_default();
    if b.iter().filter(|c| **c == b'\n').count() > KEEP + 200 { replace(file(), &load().iter().flat_map(line).collect::<Vec<_>>()); }
}

// ---- words ----
fn local(t: u64) -> SYSTEMTIME {
    let n = (t + 11_644_473_600) * 10_000_000;
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }, &mut u);
        if SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_err() { return u; }
    }
    l
}
pub fn day(t: u64) -> u32 { let l = local(t); l.wYear as u32 * 10000 + l.wMonth as u32 * 100 + l.wDay as u32 }
/// The time of day the way Windows is set to show it.
pub fn clock(t: u64) -> String {
    let mut b = [0u16; 40];
    let n = unsafe { GetTimeFormatEx(None, TIME_NOSECONDS, Some(&local(t)), None, Some(&mut b)) };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}
pub fn date(t: u64, now: u64) -> String {
    let d = day(t);
    if d == day(now) { return "Today".into(); }
    if d == day(now.saturating_sub(86400)) { return "Yesterday".into(); }
    let l = local(t);
    let m = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(l.wMonth.clamp(1, 12) - 1) as usize];
    if l.wYear != local(now).wYear { format!("{} {m} {}", l.wDay, l.wYear) } else { format!("{} {m}", l.wDay) }
}
pub fn span(s: u64) -> String {
    match s { 0..=59 => format!("{s} s"), 60..=3599 => format!("{} min", s / 60), _ => format!("{} h {} min", s / 3600, s / 60 % 60) }
}
/// Eight in the morning after the coming midnight.
pub fn morning(now: u64) -> u64 { let l = local(now); now + 32 * 3600 - (l.wHour as u64 * 3600 + l.wMinute as u64 * 60 + l.wSecond as u64) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words() {
        assert_eq!([span(5), span(60), span(5820), span(180000)], ["5 s", "1 min", "1 h 37 min", "50 h 0 min"]);
        let t = 1_800_000_000;
        assert_eq!((date(t, t), date(t - 86400, t)), ("Today".into(), "Yesterday".into()));
        assert!(date(t - 5 * 86400, t).chars().next().unwrap().is_ascii_digit() && date(t - 400 * 86400, t).contains("202"));
        let m = local(morning(t));
        assert_eq!((m.wMinute, m.wSecond), (0, 0));
        assert!((7..=9).contains(&m.wHour) && !clock(t).is_empty() && !clock(t).contains('\0'));
    }
    #[test]
    fn a_line_from_another_version_still_loads() {
        let s: Session = serde_json::from_str(r#"{"server":"a","start":5,"new":true}"#).unwrap();
        assert_eq!((s.server.as_str(), s.start, s.rx), ("a", 5, 0));
        assert_eq!(serde_json::from_slice::<Session>(&line(&s)).unwrap(), s);
    }
}

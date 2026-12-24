//! Windows' own notification list. The app shows its notifications itself (pop.rs); what matters also stays here,
//! so that it is not missed while Do Not Disturb is on or nobody is looking.
use crate::{config, post, Msg};
use std::sync::Mutex;
use windows::{core::*, Data::Xml::Dom::XmlDocument, Foundation::TypedEventHandler, Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED}, UI::Notifications::*};

/// The newest one of each kind, kept so that its buttons keep working. A new one replaces the one before it.
static LAST: Mutex<Vec<(&'static str, ToastNotification)>> = Mutex::new(vec![]);
const GROUP: &str = "vpn-connect";

/// Test copies use a name of their own, so they never touch the real app's notifications.
fn id() -> HSTRING {
    #[cfg(feature = "demo")]
    return "VPNConnect.Test".into();
    #[cfg(not(feature = "demo"))]
    "VPNConnect".into()
}
/// Name and icon shown on the notifications.
pub fn register() {
    // Windows keeps an icon it has seen, so a new one gets a new name
    let icon = config::dir().join("icon-2.ico");
    let _ = std::fs::remove_file(config::dir().join("icon.ico"));
    if !icon.exists() { let _ = std::fs::create_dir_all(config::dir()); let _ = std::fs::write(&icon, include_bytes!("../../../assets/app.ico")); }
    let key = format!(r"Software\Classes\AppUserModelId\{}", id());
    config::set(&key, "DisplayName", "VPN Connect");
    config::set(&key, "IconUri", &icon.display().to_string());

    // What a run that was cut off left in the list; its buttons no longer work
    std::thread::spawn(|| {
        unsafe { let _ = RoInitialize(RO_INIT_MULTITHREADED); }
        let _ = ToastNotificationManager::History().and_then(|h| h.RemoveGroupWithId(&GROUP.into(), &id()));
    });
}

fn esc(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).flat_map(|c| match c { '&' => "&amp;".chars().collect::<Vec<_>>(), '<' => "&lt;".chars().collect(), '>' => "&gt;".chars().collect(), '"' => "&quot;".chars().collect(), c => vec![c] }).collect()
}
fn xml(title: &str, text: &str, button: Option<(&str, &str)>) -> String {
    let b = button.map_or(String::new(), |(label, act)| format!(r#"<actions><action content="{}" arguments="{}"/></actions>"#, esc(label), esc(act)));
    format!(r#"<toast launch="open"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{b}<audio silent="true"/></toast>"#, esc(title), esc(text))
}
fn send(kind: &'static str, x: &str) -> Result<()> {
    let d = XmlDocument::new()?;
    d.LoadXml(&x.into())?;
    let t = ToastNotification::CreateToastNotification(&d)?;
    t.SetTag(&kind.into())?;
    t.SetGroup(&GROUP.into())?;
    // Only into the list
    t.SetSuppressPopup(true)?;
    t.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(|_, a| {
        let what = a.as_ref().and_then(|a| a.cast::<ToastActivatedEventArgs>().ok()).and_then(|a| a.Arguments().ok()).map_or(String::new(), |s| s.to_string());
        post(Msg::Clicked(what));
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&id())?.Show(&t)?;
    let mut l = LAST.lock().unwrap();
    l.retain(|n| n.0 != kind);
    l.push((kind, t));
    Ok(())
}
/// Sent from a thread of its own, because the first one takes Windows a moment.
pub fn keep(kind: &'static str, title: &str, text: &str, button: Option<(&str, &str)>) {
    let x = xml(title, text, button);
    std::thread::spawn(move || {
        unsafe { let _ = RoInitialize(RO_INIT_MULTITHREADED); }
        if let Err(e) = send(kind, &x) { post(Msg::Log(format!("Windows did not take the notification: {}", e.message()))); }
    });
}
/// Takes back what is no longer true.
pub fn clear(kind: &'static str) {
    let old = { let mut l = LAST.lock().unwrap(); let n = l.len(); l.retain(|t| t.0 != kind); l.len() != n };
    if old { let _ = ToastNotificationManager::History().and_then(|h| h.RemoveGroupedTagWithId(&kind.into(), &GROUP.into(), &id())); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_from_outside_stays_text() {
        let x = xml("A & B", "<b>\"x\"\n</b>", Some(("Snooze", "snooze")));
        assert!(x.contains("A &amp; B") && x.contains("&lt;b&gt;&quot;x&quot;&lt;/b&gt;") && x.contains(r#"arguments="snooze""#));
        unsafe { let _ = RoInitialize(RO_INIT_MULTITHREADED); }
        XmlDocument::new().unwrap().LoadXml(&x.into()).unwrap();
        assert!(!xml("a", "b", None).contains("actions"));
    }
}

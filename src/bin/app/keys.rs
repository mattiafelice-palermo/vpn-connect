//! Keyboard shortcuts that work in every program.
use crate::config::Key;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const WITH: [(u32, &str, VIRTUAL_KEY); 4] = [(2, "Ctrl", VK_CONTROL), (1, "Alt", VK_MENU), (4, "Shift", VK_SHIFT), (8, "Win", VK_LWIN)];

/// The keys as they are written on a keyboard.
pub fn names(k: Key) -> Vec<String> {
    let mut v: Vec<String> = WITH.iter().filter(|w| k.with & w.0 != 0).map(|w| w.1.to_string()).collect();
    v.push(match k.key as u16 {
        n @ 0x70..=0x87 => format!("F{}", n - 0x6F),
        n @ (0x30..=0x39 | 0x41..=0x5A) => (n as u8 as char).to_string(),
        n => {
            let far = matches!(VIRTUAL_KEY(n), VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE | VK_DIVIDE | VK_NUMLOCK);
            let mut b = [0u16; 32];
            let l = unsafe { GetKeyNameTextW(((MapVirtualKeyW(n as u32, MAPVK_VK_TO_VSC) | (far as u32) << 8) << 16) as i32, &mut b) };
            if l > 0 { String::from_utf16_lossy(&b[..l as usize]) } else { format!("Key {n}") }
        }
    });
    v
}
/// The shortcut being pressed right now. Nothing while only Ctrl, Alt and the like are down.
pub fn pressed(k: VIRTUAL_KEY) -> Option<Key> {
    if matches!(k, VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_PROCESSKEY) { return None; }
    let down = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) < 0 };
    let with = WITH.iter().filter(|w| down(w.2) || w.2 == VK_LWIN && down(VK_RWIN)).map(|w| w.0).sum();
    Some(Key { with, key: k.0 as u32 })
}
/// Why these keys cannot be a shortcut. `others` are the other two.
pub fn refuse(k: Key, others: &[(Key, &str)]) -> Option<String> {
    if k.with.count_ones() < 2 { return Some("Hold at least two of Ctrl, Alt, Shift and Windows, so that no other program's keys stop working.".into()); }
    if let Some(c) = typed(k) { return Some(format!("These keys type {c} on your keyboard. Choose others.")); }
    others.iter().find(|o| o.0 == k).map(|o| format!("{} already has these keys.", o.1))
}
/// Ctrl and Alt together are the AltGr key, which types characters such as the euro sign on many keyboards.
fn typed(k: Key) -> Option<char> {
    if k.with & 3 != 3 || k.with & 8 != 0 { return None; }
    let mut s = [0u8; 256];
    for (w, _, v) in WITH { if k.with & w != 0 { s[v.0 as usize] = 0x80; } }
    let mut b = [0u16; 8];
    // 4 leaves the keyboard's own state alone
    let n = unsafe { ToUnicodeEx(k.key, MapVirtualKeyW(k.key, MAPVK_VK_TO_VSC), &s, &mut b, 4, Some(GetKeyboardLayout(0))) };
    if n == 0 { return None; }
    char::from_u32(b[0] as u32).filter(|c| !c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let k = |with, key| Key { with, key };
        assert_eq!(names(k(3, 0x78)), ["Ctrl", "Alt", "F9"]);
        assert_eq!(names(k(14, 0x56)), ["Ctrl", "Shift", "Win", "V"]);
        assert!(!names(k(3, VK_HOME.0 as u32))[2].is_empty());
        // Ctrl+C or F5 alone would be lost for every other program
        assert!(refuse(k(2, 0x43), &[]).is_some() && refuse(k(0, 0x74), &[]).is_some() && refuse(k(4, 0x41), &[]).is_some());
        assert!(refuse(k(3, 0x78), &[]).is_none() && refuse(k(6, 0x78), &[]).is_none());
        assert_eq!(refuse(k(3, 0x78), &[(k(3, 0x78), "Quit")]).unwrap(), "Quit already has these keys.");
        assert!(pressed(VK_CONTROL).is_none());
    }
}

//! Keyboard: xkb key symbols to the text Slint expects in key events.

use slint::platform::Key;
use smithay_client_toolkit::seat::keyboard::Keysym;

/// The text for a key event. Special keys (arrows, F-keys, modifiers) map to
/// Slint's private-use characters; anything else to the character the key
/// types. With Ctrl held the typed text is a control character, so the key's
/// own character is used instead, as Slint's shortcuts expect.
pub fn text(sym: Keysym, utf8: Option<&str>) -> Option<slint::SharedString> {
    if let Some(k) = special(sym) {
        return Some(k.into());
    }
    if let Some(t) = utf8 {
        if !t.is_empty() && !t.chars().any(|c| c.is_control()) {
            return Some(t.into());
        }
    }
    let c = sym.key_char()?;
    if c.is_control() {
        return None;
    }
    Some(c.to_string().into())
}

fn special(sym: Keysym) -> Option<Key> {
    Some(match sym {
        Keysym::BackSpace => Key::Backspace,
        Keysym::Tab => Key::Tab,
        Keysym::ISO_Left_Tab => Key::Backtab,
        Keysym::Return | Keysym::KP_Enter => Key::Return,
        Keysym::Escape => Key::Escape,
        Keysym::Delete | Keysym::KP_Delete => Key::Delete,
        Keysym::Shift_L => Key::Shift,
        Keysym::Shift_R => Key::ShiftR,
        Keysym::Control_L => Key::Control,
        Keysym::Control_R => Key::ControlR,
        Keysym::Alt_L => Key::Alt,
        Keysym::Alt_R => Key::AltGr,
        Keysym::ISO_Level3_Shift => Key::AltGr,
        Keysym::Caps_Lock => Key::CapsLock,
        Keysym::Super_L => Key::Meta,
        Keysym::Super_R => Key::MetaR,
        Keysym::Up | Keysym::KP_Up => Key::UpArrow,
        Keysym::Down | Keysym::KP_Down => Key::DownArrow,
        Keysym::Left | Keysym::KP_Left => Key::LeftArrow,
        Keysym::Right | Keysym::KP_Right => Key::RightArrow,
        Keysym::Insert | Keysym::KP_Insert => Key::Insert,
        Keysym::Home | Keysym::KP_Home => Key::Home,
        Keysym::End | Keysym::KP_End => Key::End,
        Keysym::Page_Up | Keysym::KP_Page_Up => Key::PageUp,
        Keysym::Page_Down | Keysym::KP_Page_Down => Key::PageDown,
        Keysym::Scroll_Lock => Key::ScrollLock,
        Keysym::Pause => Key::Pause,
        Keysym::Sys_Req | Keysym::Print => Key::SysReq,
        Keysym::Menu => Key::Menu,
        Keysym::F1 => Key::F1,
        Keysym::F2 => Key::F2,
        Keysym::F3 => Key::F3,
        Keysym::F4 => Key::F4,
        Keysym::F5 => Key::F5,
        Keysym::F6 => Key::F6,
        Keysym::F7 => Key::F7,
        Keysym::F8 => Key::F8,
        Keysym::F9 => Key::F9,
        Keysym::F10 => Key::F10,
        Keysym::F11 => Key::F11,
        Keysym::F12 => Key::F12,
        _ => return None,
    })
}

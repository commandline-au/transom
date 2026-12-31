//! `transom diag focus`: where the keyboard goes, for a "keys stopped"
//! moment looked at while it lasts (the maintainer's Starsworn, 2026-11-26;
//! no tool on the system showed the X11 focus). Three views that should
//! agree: the compositor's keyboard focus (its transom-focus.ini, written at
//! each change), XWayland's input focus, and the window manager's active
//! window (_NET_ACTIVE_WINDOW). A Windows program whose window is focused in
//! the first but not the other two gets no keys.

use crate::Fail;
use std::path::Path;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, Window};

pub fn focus() -> Result<(), Fail> {
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| Fail::Error("no desktop session here (XDG_RUNTIME_DIR isn't set)".into()))?;
    let path = Path::new(&dir).join("transom-focus.ini");
    match transom_ini::Document::load(&path) {
        Ok(doc) => {
            let sec = doc.sections().iter().find(|s| s.name == "keyboard");
            let v = |k: &str| sec.and_then(|s| s.value(k)).unwrap_or("").to_string();
            println!("The desktop's keyboard focus (change {}, {} s after start):", v("changes"), v("since"));
            match v("kind").as_str() {
                "none" => println!("  nothing: keys go nowhere"),
                "x11 window" => println!("  X11 window 0x{} \"{}\" ({}), process {}", v("x11_window").trim_start_matches("0x"), v("title"), v("app"), v("pid")),
                "wayland window" => println!("  window \"{}\" ({})", v("title"), v("app")),
                "layer surface" => println!("  desktop part ({})", v("namespace")),
                k => println!("  {k}"),
            }
        }
        Err(_) => println!("The desktop's keyboard focus: not known (no desktop session for you, or one older than the tenth update)"),
    }
    println!();
    match x11() {
        Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
        Err(e) => println!("XWayland: {e}"),
    }
    Ok(())
}

/// XWayland's input focus and active window, with their names.
fn x11() -> Result<Vec<String>, String> {
    let display = std::env::var("DISPLAY").map_err(|_| "DISPLAY isn't set (run this in the desktop's Terminal)".to_string())?;
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("can't reach {display}: {e}"))?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom);
    let (active_atom, net_name, utf8, pid_atom) = (atom(b"_NET_ACTIVE_WINDOW"), atom(b"_NET_WM_NAME"), atom(b"UTF8_STRING"), atom(b"_NET_WM_PID"));
    // A window's name: its own, or its nearest named parent's (focus often
    // sits on a program's inner window).
    let name = |mut w: Window| -> String {
        for _ in 0..6 {
            if w == 0 || w == root {
                break;
            }
            let mut found = None;
            if let (Some(n), Some(u)) = (net_name, utf8) {
                found = conn.get_property(false, w, n, u, 0, 256).ok().and_then(|c| c.reply().ok()).filter(|r| !r.value.is_empty()).map(|r| String::from_utf8_lossy(&r.value).into_owned());
            }
            if found.is_none() {
                found = conn.get_property(false, w, AtomEnum::WM_NAME, AtomEnum::STRING, 0, 256).ok().and_then(|c| c.reply().ok()).filter(|r| !r.value.is_empty()).map(|r| String::from_utf8_lossy(&r.value).into_owned());
            }
            if let Some(n) = found {
                let pid = pid_atom.and_then(|a| conn.get_property(false, w, a, AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok()?.value32()?.next());
                return match pid {
                    Some(p) => format!("\"{n}\" (process {p})"),
                    None => format!("\"{n}\""),
                };
            }
            match conn.query_tree(w).ok().and_then(|c| c.reply().ok()) {
                Some(t) => w = t.parent,
                None => break,
            }
        }
        "(no name)".into()
    };
    let mut out = vec![format!("XWayland ({display}):")];
    let f = conn.get_input_focus().map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?;
    out.push(match f.focus {
        0 => "  input focus: none (keys go nowhere)".into(),
        1 => "  input focus: follows the pointer (PointerRoot)".into(),
        w => format!("  input focus: 0x{w:x} {}", name(w)),
    });
    let active = active_atom.and_then(|a| conn.get_property(false, root, a, AtomEnum::WINDOW, 0, 1).ok()?.reply().ok()?.value32()?.next());
    out.push(match active {
        Some(0) | None => "  active window (_NET_ACTIVE_WINDOW): none".into(),
        Some(w) if w == root => "  active window (_NET_ACTIVE_WINDOW): the root (no X11 window has the keyboard; Windows programs are inactive)".into(),
        Some(w) => format!("  active window (_NET_ACTIVE_WINDOW): 0x{w:x} {}", name(w)),
    });
    Ok(out)
}

//! The keyboard for X11 windows that ask for none in the usual ways: no
//! input hint and no WM_TAKE_FOCUS (ICCCM's "no input" model). Smithay
//! gives such a window nothing: it doesn't set the X server's focus to it
//! and drops its keys. Wine makes windows like that (the maintainer's Starsworn,
//! a game whose main window is made like a pop-up), so the game's keys went
//! nowhere and, never activated, it ignored the clicks that did arrive.
//! For those windows the compositor sets the X focus itself, over a
//! connection of its own, and hands the keyboard straight to the window's
//! surface (XWayland then delivers the keys to the X focus).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, InputFocus};
use x11rb::rust_connection::RustConnection;

static DISPLAY: AtomicU32 = AtomicU32::new(u32::MAX);
/// Our connection and the WM_PROTOCOLS and WM_TAKE_FOCUS atoms.
static CONN: Mutex<Option<(RustConnection, u32, u32)>> = Mutex::new(None);
/// Per window: whether it lists WM_TAKE_FOCUS (read once).
static TAKES_FOCUS: Mutex<Option<HashMap<u32, bool>>> = Mutex::new(None);

/// The X11 window the desktop's keyboard is on, 0 for none (a Wayland
/// window, the shell, or nothing): set by the compositor at each change,
/// named the active window after that pass's events (name_active).
pub static KEYBOARD_X: AtomicU32 = AtomicU32::new(0);

/// Names the window the desktop's keyboard is on in the root window's
/// `_NET_ACTIVE_WINDOW`, which Wine follows: its window is activated, or,
/// with the keyboard on no X11 window, the root is named, which Wine takes
/// as its desktop having become the foreground, so its windows are
/// deactivated, as on Windows when Alt+Tab goes elsewhere (named none,
/// Wine kept a game in front and active, and a full-screen game didn't
/// minimise itself: R14, EVE Online, tests/vm/win-game-away.ini).
/// Only the compositor writes it, after the keyboard has moved. Smithay's
/// window manager wrote it at every X focus change with the window the
/// event came on, always the root (it watches focus on the root), and a
/// thread put it right after each write. Wine at times read the root in
/// between: it dropped every key until a click (2026-11-29), and a
/// full-screen game just shown was deactivated and minimised itself (R14
/// patch 2: EVE Online and Anno 2070 started minimised;
/// tests/vm/win-game-start.ini). Transom's smithay no longer writes it.
pub fn name_active(window: u32) {
    let _ = with_conn(|conn, _, _| {
        let root = conn.setup().roots.first()?.root;
        let active = conn.intern_atom(false, b"_NET_ACTIVE_WINDOW").ok()?.reply().ok()?.atom;
        use x11rb::wrapper::ConnectionExt as _;
        let named = if window == 0 { root } else { window };
        conn.change_property32(x11rb::protocol::xproto::PropMode::REPLACE, root, active, AtomEnum::WINDOW, &[named]).ok()?;
        conn.flush().ok()
    });
}

pub fn set_display(display: u32) {
    DISPLAY.store(display, Ordering::Relaxed);
}

fn with_conn<R>(f: impl FnOnce(&RustConnection, u32, u32) -> Option<R>) -> Option<R> {
    let display = DISPLAY.load(Ordering::Relaxed);
    if display == u32::MAX {
        return None;
    }
    let mut guard = CONN.lock().ok()?;
    if guard.is_none() {
        let (conn, _) = x11rb::connect(Some(&format!(":{display}"))).ok()?;
        let protocols = conn.intern_atom(false, b"WM_PROTOCOLS").ok()?.reply().ok()?.atom;
        let take = conn.intern_atom(false, b"WM_TAKE_FOCUS").ok()?.reply().ok()?.atom;
        *guard = Some((conn, protocols, take));
    }
    let (conn, protocols, take) = guard.as_ref()?;
    let r = f(conn, *protocols, *take);
    // Nothing here selects events, but the X server's errors for requests
    // not waited on (setting the focus to a window that has just gone) are
    // queued as events: read off and dropped, or they piled up for good.
    while let Ok(Some(_)) = conn.poll_for_event() {}
    if r.is_none() {
        // A broken connection (XWayland restarted): a new one next time.
        *guard = None;
    }
    r
}

/// Whether the window lists WM_TAKE_FOCUS in WM_PROTOCOLS.
fn takes_focus(window: u32) -> bool {
    if let Some(v) = TAKES_FOCUS.lock().ok().and_then(|m| m.as_ref().and_then(|m| m.get(&window).copied())) {
        return v;
    }
    let v = with_conn(|conn, protocols, take| {
        let reply = conn.get_property(false, window, protocols, AtomEnum::ATOM, 0, 64).ok()?.reply().ok()?;
        Some(reply.value32().is_some_and(|mut v| v.any(|a| a == take)))
    })
    .unwrap_or(false);
    if let Ok(mut m) = TAKES_FOCUS.lock() {
        let m = m.get_or_insert_with(HashMap::new);
        if m.len() > 1024 {
            m.clear();
        }
        m.insert(window, v);
    }
    v
}

/// The window takes no keyboard in either ICCCM way, so smithay leaves it
/// without one: the compositor gives it the keyboard itself.
pub fn needs_us(input_hint: Option<bool>, window: u32) -> bool {
    input_hint == Some(false) && !takes_focus(window)
}

/// Sets the X server's keyboard focus to the window.
pub fn focus(window: u32) {
    let _ = with_conn(|conn, _, _| {
        conn.set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME).ok()?;
        conn.flush().ok()
    });
}

/// The keyboard left such a window (for a Wayland window, the shell, or
/// nothing): the X server's focus leaves it too, if it's still there, as
/// smithay does for the windows it handles. Otherwise X went on telling the
/// program it was focused, Wine never deactivated it, and a full-screen
/// game didn't minimise itself when Alt+Tab went to another window (R14,
/// EVE Online). Done before the next window is given the keyboard (the
/// second request waits for the first to be through), so it can't undo
/// that window's focus, set over smithay's connection.
pub fn unfocus(window: u32) {
    let _ = with_conn(|conn, _, _| {
        if conn.get_input_focus().ok()?.reply().ok()?.focus != window {
            return Some(());
        }
        conn.set_input_focus(InputFocus::NONE, x11rb::NONE, x11rb::CURRENT_TIME).ok()?;
        conn.get_input_focus().ok()?.reply().ok()?;
        Some(())
    });
}

/// Whether Wine counts the window as minimised: WS_MINIMIZE in the style
/// it publishes (`_WINE_HWND_STYLE`). False for windows not Wine's.
pub fn wine_minimized(window: u32) -> bool {
    with_conn(|conn, _, _| {
        let atom = conn.intern_atom(true, b"_WINE_HWND_STYLE").ok()?.reply().ok()?.atom;
        if atom == 0 {
            return Some(false);
        }
        let reply = conn.get_property(false, window, atom, AtomEnum::CARDINAL, 0, 1).ok()?.reply().ok()?;
        Some(reply.value32().and_then(|mut v| v.next()).is_some_and(|style| style & 0x2000_0000 != 0))
    })
    .unwrap_or(false)
}

/// The window went: what was read about it goes too.
pub fn forget(window: u32) {
    if let Ok(mut m) = TAKES_FOCUS.lock() {
        if let Some(m) = m.as_mut() {
            m.remove(&window);
        }
    }
}

/// A click on an X11 window: the X server's focus goes to the window the
/// desktop gave the keyboard to, or to another program's window embedded in
/// it that the click is in (a web page: jalousie-webview's Chromium window
/// inside a Quill or WebView2 program's window). XWayland sends keys to the
/// focused window only (Transom's patch, as Windows does), so a page gets
/// keys once clicked and not merely because the pointer rests on it.
/// `newly`: the desktop has just given this window the keyboard (smithay set
/// the X focus to it already).
/// It also mends the X focus left on nothing when another window took it and
/// went while the desktop still counted the keyboard as this window's.
pub fn click(window: u32, newly: bool) {
    let _ = with_conn(|conn, _, _| {
        let target = embedded_under_pointer(conn, window).unwrap_or(window);
        if newly && target == window {
            return Some(());
        }
        if !newly && conn.get_input_focus().ok()?.reply().ok()?.focus == target {
            return Some(());
        }
        conn.set_input_focus(InputFocus::POINTER_ROOT, target, x11rb::CURRENT_TIME).ok()?;
        conn.flush().ok()
    });
}

/// The outermost window under the pointer, inside `window`, that belongs to
/// another program taking keys there: another X client (its resource ids
/// have another base) in another process, with a window under the pointer
/// that asks for key presses. One program can hold several X connections:
/// Wine draws a game in a child window made over a second connection of its
/// own (its OpenGL/Vulkan client window), and that window isn't an embedded
/// program: moving the X focus there left the game without keys
/// (Starsworn, 2026-11-26). One
/// program can be several processes, too: Chromium (Jalousie) draws with a
/// real graphics card through a child window its GPU process makes over its
/// own connection, covering the whole browser window and asking only for
/// Expose. Moving the X focus there, as the first click inside the window
/// did, left Jalousie without keys until it was activated again (the
/// maintainer's M4700, 2026-12-02). So the other program's outermost
/// window counts only once a window of that client asks for key presses on
/// the way down (jalousie-webview's outer window doesn't, its page's window
/// inside it does); a window that asks for none, with nothing inside it
/// that does, can't be a program that wants keys.
fn embedded_under_pointer(conn: &RustConnection, window: u32) -> Option<u32> {
    let mask = conn.setup().resource_id_mask;
    let owner = window & !mask;
    let mut outer: Option<u32> = None;
    let mut w = window;
    for _ in 0..32 {
        let r = conn.query_pointer(w).ok()?.reply().ok()?;
        if !r.same_screen || r.child == x11rb::NONE {
            return None;
        }
        let c = r.child;
        if c & !mask != owner && !same_process(conn, window, c) {
            let first = match outer {
                Some(o) if o & !mask == c & !mask => o,
                _ => c,
            };
            outer = Some(first);
            if takes_keys(conn, c) {
                return Some(first);
            }
        }
        w = c;
    }
    None
}

/// Whether some X client asks for key presses on the window (any client's
/// event mask; an embedded program's window asks for them, as every
/// toolkit's window does; a window made only to draw into doesn't).
fn takes_keys(conn: &RustConnection, window: u32) -> bool {
    use x11rb::protocol::xproto::EventMask;
    conn.get_window_attributes(window).ok().and_then(|c| c.reply().ok()).is_some_and(|a| a.all_event_masks.contains(EventMask::KEY_PRESS))
}

/// Whether two X windows' clients are the same process (X-Resource's client
/// ids). Without the extension, or when either can't be told, they count as
/// different (embedded pages keep getting their keys).
fn same_process(conn: &RustConnection, a: u32, b: u32) -> bool {
    use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
    let pid = |w: u32| -> Option<u32> {
        let spec = ClientIdSpec { client: w, mask: ClientIdMask::LOCAL_CLIENT_PID };
        let reply = conn.res_query_client_ids(&[spec]).ok()?.reply().ok()?;
        reply.ids.iter().find(|id| u32::from(id.spec.mask) & u32::from(ClientIdMask::LOCAL_CLIENT_PID) != 0)?.value.first().copied()
    };
    matches!((pid(a), pid(b)), (Some(x), Some(y)) if x == y && x != 0)
}

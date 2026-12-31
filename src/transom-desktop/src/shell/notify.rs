//! Notifications from other programs (org.freedesktop.Notifications, the
//! standard used by Steam, browsers and most Linux apps), on the session bus.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use zbus::blocking::Connection;
use zbus::interface;
use zbus::zvariant::OwnedValue;

pub struct Incoming {
    pub id: u32,
    pub app: String,
    pub summary: String,
    pub body: String,
    /// (key, label) pairs; "default" is the click on the notification itself.
    pub actions: Vec<(String, String)>,
    /// Milliseconds to show it for; 0 = until dismissed, -1 = the default.
    pub timeout: i32,
}

struct Server {
    next: AtomicU32,
}

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "actions".into(), "persistence".into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(&self, app_name: String, replaces_id: u32, _app_icon: String, summary: String, body: String, actions: Vec<String>, _hints: HashMap<String, OwnedValue>, expire_timeout: i32) -> u32 {
        let id = if replaces_id != 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        let actions = actions.chunks(2).filter(|c| c.len() == 2).map(|c| (c[0].clone(), c[1].clone())).collect();
        let n = Incoming { id, app: app_name, summary, body: strip_markup(&body), actions, timeout: expire_timeout };
        let _ = slint::invoke_from_event_loop(move || super::notification(n));
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = slint::invoke_from_event_loop(move || super::close_notification(id, 3));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("Transom".into(), "Transom".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// The desktop's other programs telling the shell they started one (R13):
/// File Explorer opening a program shows the busy pointer, as the start
/// menu does (only the shell may ask the compositor for it).
struct Launcher;

#[interface(name = "org.transom.Shell1")]
impl Launcher {
    /// A program is starting: the busy pointer until a new window appears,
    /// or `seconds` pass (a Windows program's first start after an update
    /// can take a while).
    fn launching(&self, seconds: u32) {
        let _ = slint::invoke_from_event_loop(move || super::toplevels::launching_for(seconds));
    }

    /// The Snipping Tool (transom-snip, from the start menu): the snip bar.
    fn snip(&self) {
        let _ = slint::invoke_from_event_loop(super::toplevels::snip);
    }
}

/// Takes the notification service on the session bus. None if there's no
/// session bus or another program already holds the name.
pub fn start() -> Option<Connection> {
    let conn = zbus::blocking::connection::Builder::session().ok()?.serve_at(PATH, Server { next: AtomicU32::new(1) }).ok()?.serve_at("/org/transom/Shell", Launcher).ok()?.build().ok()?;
    conn.request_name(IFACE).ok()?;
    let _ = conn.request_name("org.transom.Shell");
    Some(conn)
}

/// Reasons: 1 expired, 2 dismissed by the user, 3 closed by the app.
pub fn closed(conn: &Connection, id: u32, reason: u32) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "NotificationClosed", &(id, reason));
}

pub fn invoked(conn: &Connection, id: u32, key: &str) {
    let _ = conn.emit_signal(None::<&str>, PATH, IFACE, "ActionInvoked", &(id, key));
}

/// Plain text from a body that may hold simple markup (<b>, <i>, <a>) and
/// the five XML entities.
fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    #[test]
    fn markup() {
        assert_eq!(super::strip_markup("<b>Hi</b> &amp; bye"), "Hi & bye");
    }
}

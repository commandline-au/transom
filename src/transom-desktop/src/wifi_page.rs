//! Settings' Wi-Fi page (R12; docs/network.md): the saved networks (iwd's
//! known networks, for everyone on the computer), each with *Connect
//! automatically* and Forget, and a network added by hand (hidden, not in
//! range yet, or enterprise), saved through transom-authd (no password at
//! the computer). Joining networks in range is quick settings' job.

use crate::shell::wifi;
use crate::{SettingsWindow, WifiKnownRow};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use transom_config::wifi::Security;

struct Page {
    conn: Option<zbus::blocking::Connection>,
    known: Vec<wifi::Known>,
    /// The name of the network the computer is on, if any.
    connected: Option<String>,
    busy: bool,
}

thread_local! {
    static P: RefCell<Page> = const { RefCell::new(Page { conn: None, known: Vec::new(), connected: None, busy: false }) };
    static TIMER: slint::Timer = slint::Timer::default();
}

/// The kinds offered when adding a network, in the list's order.
const KINDS: [Security; 5] = Security::ALL;

/// "8 Dec 2026, 14:05" from iwd's ISO 8601 UTC time, in local time.
fn when(iso: &str) -> String {
    let parse = || -> Option<std::time::SystemTime> {
        let (d, t) = iso.split_once('T')?;
        let mut dp = d.split('-').map(|x| x.parse::<i64>().ok());
        let (y, m, day) = (dp.next()??, dp.next()??, dp.next()??);
        let mut tp = t.trim_end_matches('Z').split(':').map(|x| x.parse::<f64>().ok());
        let (h, mi, s) = (tp.next()??, tp.next()??, tp.next().flatten().unwrap_or(0.0));
        // Days from 1970-01-01 (civil from days, inverted).
        let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = y2.div_euclid(400);
        let yoe = y2 - era * 400;
        let doy = (153 * m2 + 2) / 5 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146097 + doe - 719468;
        let secs = days * 86400 + (h as i64) * 3600 + (mi as i64) * 60 + s as i64;
        Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs.max(0) as u64))
    };
    match parse() {
        Some(t) => {
            let (y, m, d, h, mi, _, _) = crate::time::local(t);
            format!("{d} {} {y}, {h:02}:{mi:02}", &crate::time::MONTHS[m as usize - 1][..3])
        }
        None => String::new(),
    }
}

fn kind_text(kind: &str) -> &'static str {
    match kind {
        "open" => "Open",
        "psk" => "Password",
        "8021x" => "Enterprise",
        _ => "Wi-Fi",
    }
}

fn fill(w: &SettingsWindow) {
    P.with(|p| {
        let p = p.borrow();
        let rows: Vec<WifiKnownRow> = p
            .known
            .iter()
            .map(|k| {
                let mut detail = vec![kind_text(&k.kind).to_string()];
                if k.hidden {
                    detail.push("hidden".into());
                }
                detail.push(if k.last.is_empty() { "never joined".into() } else { format!("last joined {}", when(&k.last)) });
                WifiKnownRow { name: k.name.clone().into(), detail: detail.join(" · ").into(), autoconnect: k.autoconnect, connected: p.connected.as_deref() == Some(k.name.as_str()) }
            })
            .collect();
        w.set_wifi_known(ModelRc::new(VecModel::from(rows)));
        w.set_wifi_busy(p.busy);
    });
}

/// Reads the saved networks again (in the background: iwd may be slow).
fn look(w: &SettingsWindow) {
    let Some(conn) = P.with(|p| p.borrow().conn.clone()) else { return };
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let known = wifi::known(&conn);
        let adapter = wifi::adapter(&conn);
        let connected = adapter.as_ref().and_then(|a| a.station.as_deref()).and_then(|st| wifi::networks(&conn, st).into_iter().find(|n| n.connected)).map(|n| n.name);
        let has = adapter.is_some();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            let changed = P.with(|p| {
                let mut p = p.borrow_mut();
                let changed = p.known != known || p.connected != connected;
                p.known = known;
                p.connected = connected;
                changed
            });
            w.set_has_wifi(has);
            if changed {
                fill(&w);
            }
        });
    });
}

fn known(i: i32) -> Option<wifi::Known> {
    P.with(|p| p.borrow().known.get(i as usize).cloned())
}

/// Something done in the background, then a fresh look and what happened.
fn act(w: &SettingsWindow, doing: String, f: impl FnOnce(&zbus::blocking::Connection) -> Result<String, String> + Send + 'static) {
    let Some(conn) = P.with(|p| p.borrow().conn.clone()) else {
        w.set_wifi_note("Wi-Fi isn't running.".into());
        return;
    };
    P.with(|p| p.borrow_mut().busy = true);
    w.set_wifi_note(doing.into());
    fill(w);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let r = f(&conn);
        let _ = slint::invoke_from_event_loop(move || {
            P.with(|p| p.borrow_mut().busy = false);
            let Some(w) = weak.upgrade() else { return };
            match r {
                Ok(t) => w.set_wifi_note(t.into()),
                Err(e) => w.set_wifi_note(format!("Not changed: {e}").into()),
            }
            fill(&w);
            look(&w);
        });
    });
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_wifi_page(page);
    w.set_wifi_kinds(ModelRc::new(VecModel::from(KINDS.iter().map(|k| SharedString::from(k.describe())).collect::<Vec<_>>())));
    let weak = w.as_weak();
    w.on_wifi_set_auto(move |i, on| {
        let (Some(w), Some(k)) = (weak.upgrade(), known(i)) else { return };
        act(&w, String::new(), move |c| wifi::set_autoconnect(c, &k.path, on).map(|_| if on { format!("{} is joined by itself when in range.", k.name) } else { format!("{} is joined only when you choose it.", k.name) }));
    });
    let weak = w.as_weak();
    w.on_wifi_forget(move |i| {
        let (Some(w), Some(k)) = (weak.upgrade(), known(i)) else { return };
        act(&w, format!("Forgetting {} ...", k.name), move |c| wifi::forget_known(c, &k.path).map(|_| format!("{} is forgotten (its password too).", k.name)));
    });
    let weak = w.as_weak();
    w.on_wifi_add(move || {
        let Some(w) = weak.upgrade() else { return };
        let security = KINDS.get(w.get_wifi_new_kind() as usize).copied().unwrap_or(Security::Psk);
        let p = transom_config::wifi::Profile {
            name: w.get_wifi_new_name().trim().to_string(),
            security,
            password: if security == Security::Open { String::new() } else { w.get_wifi_new_password().to_string() },
            identity: if security.enterprise() { w.get_wifi_new_user().trim().to_string() } else { String::new() },
            domain: if security.enterprise() { w.get_wifi_new_domain().trim().to_string() } else { String::new() },
            hidden: w.get_wifi_new_hidden(),
            autoconnect: w.get_wifi_new_auto(),
        };
        if let Err(e) = p.check() {
            w.set_wifi_note(format!("Not saved: {e}.").into());
            return;
        }
        w.set_wifi_new_name(SharedString::new());
        w.set_wifi_new_password(SharedString::new());
        w.set_wifi_new_user(SharedString::new());
        w.set_wifi_new_domain(SharedString::new());
        w.set_wifi_new_hidden(false);
        act(&w, format!("Saving {} ...", p.name), move |c| {
            wifi::save(&p)?;
            if !p.autoconnect {
                return Ok(format!("{} is saved.", p.name));
            }
            // iwd needs a moment to read the new file.
            std::thread::sleep(std::time::Duration::from_millis(500));
            Ok(match wifi::join_saved(c, &p) {
                Ok(true) => format!("{} is saved and joined.", p.name),
                Ok(false) => format!("{} is saved: it is joined when in range.", p.name),
                Err(e) => format!("{} is saved, but couldn't be joined now: {e}.", p.name),
            })
        });
    });
}

/// The page shown or left: while shown, the list follows iwd (every 3 s).
pub fn shown(w: &SettingsWindow, on: bool) {
    if !on {
        TIMER.with(|t| t.stop());
        return;
    }
    P.with(|p| {
        let mut p = p.borrow_mut();
        if p.conn.is_none() {
            p.conn = zbus::blocking::Connection::system().ok();
        }
    });
    look(w);
    let weak = w.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(3), move || {
            if let Some(w) = weak.upgrade() {
                look(&w);
            }
        })
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn iwd_times_read() {
        // In local time; the test only checks the shape and the year.
        let t = super::when("2026-12-03T23:24:17Z");
        assert!(t.contains("2026") || t.contains("Dec"), "{t}");
        assert!(t.contains(':'));
        assert_eq!(super::when("not a time"), "");
    }
}

//! Settings' VPN page (R14; docs/network.md, VPN): the VPNs set up on this
//! computer, each connected or disconnected here (through transom-authd:
//! anyone signed in may use one), a name and password asked for those
//! that need one, and a VPN added or removed by an administrator (`transom
//! admin vpn`, on the secure prompt). Quick settings' VPN tile opens it.

use crate::{SettingsWindow, VpnRow};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use transom_config::vpn::{Kind, OPENCONNECT_PROTOCOLS};

struct Page {
    rows: Vec<(String, Kind, String)>,
    asking: Option<String>,
    file: Option<std::path::PathBuf>,
}

thread_local! {
    static P: RefCell<Page> = const { RefCell::new(Page { rows: Vec::new(), asking: None, file: None }) };
    static TIMER: slint::Timer = slint::Timer::default();
}

const KINDS: [Kind; 4] = [Kind::WireGuard, Kind::OpenVpn, Kind::Ikev2, Kind::OpenConnect];

fn state_words(s: &str) -> String {
    match s {
        "off" => "Not connected".into(),
        "connecting" => "Connecting...".into(),
        "connected" => "Connected".into(),
        s => format!("Couldn't connect: {}", s.strip_prefix("failed:").unwrap_or(s).trim()),
    }
}

fn refresh(w: &SettingsWindow) {
    let text = crate::fsview::authd_ask(&["vpn-status"]).unwrap_or_default();
    let rows: Vec<(String, Kind, String)> = text
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(3, '\t').collect();
            Some((f.first()?.to_string(), Kind::parse(f.get(1)?)?, f.get(2)?.to_string()))
        })
        .collect();
    let model: Vec<VpnRow> = rows
        .iter()
        .map(|(n, k, s)| VpnRow { name: n.into(), detail: format!("{} · {}", k.title(), state_words(s)).into(), connected: s == "connected", busy: s == "connecting" })
        .collect();
    w.set_vpn_rows(crate::rows::update(w.get_vpn_rows(), model, |a, b| a.name == b.name));
    P.with(|p| p.borrow_mut().rows = rows);
}

fn connect(w: &SettingsWindow, name: String, creds: Option<(String, String)>) {
    w.set_vpn_note(format!("Connecting {name} ...").into());
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let r = match &creds {
            Some((u, p)) => crate::fsview::authd_ask(&["vpn-connect", &name, u, p]),
            None => crate::fsview::authd_ask(&["vpn-connect", &name]),
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                w.set_vpn_note(match r {
                    Ok(t) => t.into(),
                    Err(e) => format!("{name} didn't connect: {e}").into(),
                });
                refresh(&w);
            }
        });
    });
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_vpn_page(page);
    w.set_vpn_kinds(ModelRc::new(VecModel::from(KINDS.iter().map(|k| SharedString::from(k.title())).collect::<Vec<_>>())));
    w.set_vpn_protocols(ModelRc::new(VecModel::from(OPENCONNECT_PROTOCOLS.iter().map(|p| SharedString::from(p.1)).collect::<Vec<_>>())));
    refresh(w);
    // Followed while the page shows (a connection coming up or dropping).
    let weak = w.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(2), move || {
            if let Some(w) = weak.upgrade() {
                if w.get_page() == w.get_vpn_page() {
                    refresh(&w);
                }
            }
        })
    });
    w.on_vpn_toggle({
        let weak = w.as_weak();
        move |i| {
            let Some(w) = weak.upgrade() else { return };
            let Some((name, kind, state)) = P.with(|p| p.borrow().rows.get(i as usize).cloned()) else { return };
            if state == "connected" || state == "connecting" {
                let _ = crate::fsview::authd_ask(&["vpn-disconnect", &name]);
                w.set_vpn_note("".into());
                return refresh(&w);
            }
            let vpn = transom_config::vpn::list().into_iter().find(|v| v.name == name);
            if vpn.as_ref().map_or(kind.asks_password(), |v| v.asks_password()) {
                let user = vpn.and_then(|v| v.user);
                P.with(|p| p.borrow_mut().asking = Some(name.clone()));
                w.set_vpn_asking(name.into());
                w.set_vpn_user(user.unwrap_or_default().into());
                w.set_vpn_password("".into());
                return;
            }
            connect(&w, name, None);
        }
    });
    w.on_vpn_sign_in({
        let weak = w.as_weak();
        move |ok| {
            let Some(w) = weak.upgrade() else { return };
            let name = P.with(|p| p.borrow_mut().asking.take());
            w.set_vpn_asking("".into());
            let pw = w.get_vpn_password().to_string();
            w.set_vpn_password("".into());
            if let (true, Some(name)) = (ok, name) {
                connect(&w, name, Some((w.get_vpn_user().to_string(), pw)));
            }
        }
    });
    w.on_vpn_choose_file({
        let weak = w.as_weak();
        move || {
            let opts = crate::filedialog::Options { saving: false, start: Some(crate::fsview::home().join("Downloads")), file_name: String::new(), filters: vec![crate::filedialog::Filter { label: "VPN files", exts: &["conf", "ovpn", "pem", "crt", "cer"] }, crate::filedialog::Filter { label: "All files", exts: &[] }], folder: false };
            let weak = weak.clone();
            let _ = crate::filedialog::show(opts, move |chosen| {
                if let (Some(p), Some(w)) = (chosen, weak.upgrade()) {
                    w.set_vpn_file_name(p.file_name().unwrap_or_default().to_string_lossy().into_owned().into());
                    P.with(|s| s.borrow_mut().file = Some(p));
                }
            });
        }
    });
    w.on_vpn_add({
        let weak = w.as_weak();
        move || {
            let Some(w) = weak.upgrade() else { return };
            let kind = KINDS[(w.get_vpn_new_kind().max(0) as usize).min(3)];
            let name = w.get_vpn_new_name().trim().to_string();
            let mut args: Vec<String> = vec!["admin".into(), "vpn".into(), "add".into(), name.clone(), "--type".into(), kind.name().into()];
            if let Some(f) = P.with(|p| p.borrow().file.clone()) {
                args.extend(["--file".into(), f.to_string_lossy().into_owned()]);
            }
            for (flag, v) in [("--server", w.get_vpn_new_server()), ("--user", w.get_vpn_new_user())] {
                if !v.trim().is_empty() {
                    args.extend([flag.to_string(), v.trim().to_string()]);
                }
            }
            if kind == Kind::OpenConnect {
                let p = OPENCONNECT_PROTOCOLS[(w.get_vpn_new_protocol().max(0) as usize).min(OPENCONNECT_PROTOCOLS.len() - 1)].0;
                args.extend(["--protocol".into(), p.into()]);
            }
            w.set_vpn_note("Setting it up (an administrator is asked) ...".into());
            let weak = w.as_weak();
            std::thread::spawn(move || {
                let out = std::process::Command::new("transom").args(&args).stdin(std::process::Stdio::null()).output();
                let note = match out {
                    Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
                    Ok(o) => String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string(),
                    Err(e) => e.to_string(),
                };
                let ok = note.contains("is set up");
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak.upgrade() {
                        w.set_vpn_note(note.into());
                        if ok {
                            w.set_vpn_new_name("".into());
                            w.set_vpn_new_server("".into());
                            w.set_vpn_new_user("".into());
                            w.set_vpn_file_name("".into());
                            P.with(|p| p.borrow_mut().file = None);
                        }
                        refresh(&w);
                    }
                });
            });
        }
    });
    w.on_vpn_remove({
        let weak = w.as_weak();
        move |i| {
            let Some(name) = P.with(|p| p.borrow().rows.get(i as usize).map(|r| r.0.clone())) else { return };
            let weak = weak.clone();
            std::thread::spawn(move || {
                let out = std::process::Command::new("transom").args(["admin", "vpn", "remove", &name]).stdin(std::process::Stdio::null()).output();
                let note = match out {
                    Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
                    Ok(o) => String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string(),
                    Err(e) => e.to_string(),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(w) = weak.upgrade() {
                        w.set_vpn_note(note.into());
                        refresh(&w);
                    }
                });
            });
        }
    });
}

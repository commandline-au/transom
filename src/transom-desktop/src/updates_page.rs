//! Settings' Updates page, with its settings (docs/updates.md): what is
//! running and where updates come from, "Look for updates now" (`transom
//! update check`, as the update service looks), and when one is there,
//! "Install it now" (`transom admin update install`, asking on the secure
//! prompt). Before 1.0's second build there was no button: looking now took
//! Terminal (found by the maintainer on the M4700, 2026-12-31).

use crate::SettingsWindow;
use slint::ComponentHandle;
use std::path::Path;

/// The running system and where updates come from.
fn status() -> String {
    use transom_config::updates;
    let running = match updates::running_slot() {
        None => return "This is the live disc: updates are for installed systems.".into(),
        Some(slot) => std::fs::read_to_string(format!("{}/transom/{slot}/manifest.ini", updates::MEDIUM))
            .ok()
            .and_then(|t| updates::Manifest::parse(&t).ok())
            .map_or_else(|| "This computer runs Transom.".to_string(), |m| format!("This computer runs Transom {} (build {}).", m.version, m.serial)),
    };
    let load = |over: Option<&Path>| transom_config::Config::load(Path::new(transom_config::DEFAULTS), over).ok().and_then(|l| l.config.updates.url);
    let url = load(Some(Path::new(transom_config::OVERRIDES)));
    let built_in = load(None);
    let from = match (&url, &built_in) {
        (None, _) => " Where updates come from is empty, so Transom never looks.".to_string(),
        (Some(u), Some(b)) if u != b => format!(" Updates come from {u} (Transom's own address is {b})."),
        (Some(u), _) => format!(" Updates come from {u}."),
    };
    running + &from
}

/// The status line read again (also after Settings' Apply).
pub fn refresh(w: &SettingsWindow) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let s = status();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                w.set_upd_status(s.into());
            }
        });
    });
}

/// Runs `transom ARGS` in the background; its last line goes to `then`.
fn run(w: &SettingsWindow, note: &str, args: Vec<String>, then: impl FnOnce(&SettingsWindow, &str) + Send + 'static) {
    w.set_upd_busy(true);
    w.set_upd_note(note.into());
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let text = match std::process::Command::new("transom").args(&args).stdin(std::process::Stdio::null()).output() {
            Ok(o) => {
                let out = String::from_utf8_lossy(&o.stdout);
                let err = String::from_utf8_lossy(&o.stderr);
                // Its answer: the last line it printed (on stderr when it
                // failed; stderr also has "Approve or refuse it on the screen").
                let last = |t: &str| t.lines().filter(|l| !l.trim().is_empty()).last().map(|l| l.trim().trim_start_matches("transom: ").to_string());
                if o.status.success() { Ok(last(&out).or_else(|| last(&err)).unwrap_or_default()) } else { Err(last(&err).or_else(|| last(&out)).unwrap_or_default()) }
            }
            Err(e) => Err(e.to_string()),
        };
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_upd_busy(false);
            match text {
                Ok(m) => then(&w, &m),
                Err(e) if e.contains("cancelled") || e.contains("refused") => w.set_upd_note("".into()),
                Err(e) => w.set_upd_note(format!("Not done: {e}").into()),
            }
            refresh(&w);
        });
    });
}

/// What `transom update check` said, for people: the command it suggests
/// is the button's to run.
fn found(line: &str) -> (bool, String) {
    match line.strip_prefix("An update is available: ") {
        Some(rest) => {
            let what = rest.split(" (serial ").next().unwrap_or(rest);
            let serial = rest.split(" (serial ").nth(1).and_then(|r| r.split(',').next()).unwrap_or("");
            (true, format!("{what} (build {serial}) is available. Install it now, or let Transom install it by itself if Install updates is Automatically; either way it starts at the next restart."))
        }
        None => (false, line.strip_suffix('.').map(|l| format!("{l}.")).unwrap_or_else(|| line.to_string())),
    }
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_updates_page(page);
    let weak = w.as_weak();
    w.on_upd_check(move || {
        let Some(w) = weak.upgrade() else { return };
        w.set_upd_available(false);
        run(&w, "Looking for updates ...", vec!["update".into(), "check".into()], |w, line| {
            let (available, note) = found(line);
            w.set_upd_available(available);
            w.set_upd_note(note.into());
        });
    });
    let weak = w.as_weak();
    w.on_upd_install(move || {
        let Some(w) = weak.upgrade() else { return };
        let url = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok().and_then(|l| l.config.updates.url);
        let Some(url) = url else { return };
        let args = vec!["admin".into(), "update".into(), "install".into(), url];
        run(&w, "Downloading and installing the update (approve on the secure prompt). It can take a while: up to 2.3 GB ...", args, |w, line| {
            w.set_upd_available(false);
            w.set_upd_note(line.to_string().into());
        });
    });
}

pub fn shown(w: &SettingsWindow, on: bool) {
    if on {
        w.set_upd_note("".into());
        w.set_upd_available(false);
        refresh(w);
    }
}

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn what_the_check_said() {
        let (yes, note) = found("An update is available: Transom 1.0 (serial 1798682002, signed by release); it is installed automatically ([updates] install = auto), or now: transom admin update install https://x");
        assert!(yes);
        assert!(note.starts_with("Transom 1.0 (build 1798682002) is available."), "{note}");
        let (no, note) = found("Transom is up to date (serial 1798682002).");
        assert!(!no);
        assert_eq!(note, "Transom is up to date (serial 1798682002).");
    }
}

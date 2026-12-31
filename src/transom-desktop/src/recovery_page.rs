//! Settings' System page, above its settings (R15, docs/accounts.md and
//! docs/updates.md): a problem report to attach to a bug report, the
//! recovery key (when it was made; a new one, shown once and saved to a
//! file), and Start over (everything removed, Transom kept).

use crate::SettingsWindow;
use slint::ComponentHandle;
use std::path::PathBuf;

fn day_text(days: u64) -> String {
    let t = (days * 86400) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&t, &mut tm) };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {} {}", tm.tm_mday, MONTHS[tm.tm_mon.clamp(0, 11) as usize], tm.tm_year + 1900)
}

fn status() -> String {
    match crate::fsview::authd_ask(&["recovery-status"]) {
        Ok(d) if !d.is_empty() => format!("Recovery key: made on {}. With it, a forgotten password can be reset at the sign-in screen (Forgot password). Keep it apart from the computer.", day_text(d.parse().unwrap_or(0))),
        Ok(_) => "Recovery key: none. Make one, so a forgotten password can be reset at the sign-in screen (without it: Reset a password on the Transom USB stick).".into(),
        Err(e) => format!("Recovery key: unknown ({e})."),
    }
}

fn refresh(w: &SettingsWindow) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let s = status();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                w.set_rec_status(s.into());
            }
        });
    });
}

/// Runs something in the background; its answer goes in the panel's note.
fn act(w: &SettingsWindow, f: impl FnOnce() -> Result<String, String> + Send + 'static, then: impl FnOnce(&SettingsWindow, &str) + Send + 'static) {
    w.set_rec_busy(true);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let r = f();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_rec_busy(false);
            match r {
                Ok(m) => then(&w, &m),
                Err(e) if e.contains("cancelled") || e.contains("refused") => {}
                Err(e) => w.set_rec_note(format!("Not done: {e}").into()),
            }
            refresh(&w);
        });
    });
}

/// The page's first line, as Windows' About: Transom's name and version,
/// the running build's serial and day (installed systems), and the
/// computer's name. ™ here, where the name is first seen (R16; the trade
/// mark application was filed 2026-12-15, ® only once registered).
fn about() -> String {
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let version = os.lines().find_map(|l| l.strip_prefix("VERSION=")).unwrap_or("").trim_matches('"').to_string();
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
    use transom_config::updates;
    let build = match updates::running_slot() {
        None => "the live disc".to_string(),
        Some(slot) => std::fs::read_to_string(format!("{}/transom/{slot}/manifest.ini", updates::MEDIUM))
            .ok()
            .and_then(|t| updates::Manifest::parse(&t).ok())
            .map_or_else(|| "installed".to_string(), |m| format!("build {} of {}", m.serial, day_text(m.serial / 86400))),
    };
    format!("Transom™ {version} · {build} · this computer is {host}")
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_system_page(page);
    w.set_about(about().into());
    let weak = w.as_weak();
    w.on_rec_report(move || {
        let Some(w) = weak.upgrade() else { return };
        w.set_rec_note("Making the problem report (approve on the secure prompt for the system's logs) ...".into());
        act(
            &w,
            || {
                let o = std::process::Command::new("transom").arg("report").stdin(std::process::Stdio::null()).output().map_err(|e| e.to_string())?;
                let out = String::from_utf8_lossy(&o.stdout);
                out.lines().rev().find_map(|l| l.strip_prefix("Saved to ").map(str::to_string)).ok_or_else(|| String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string())
            },
            |w, path| {
                w.set_rec_note(format!("Saved to {path}. It opens in Notepad: read it, delete what you'd rather not share, then attach it to your report. Transom sends nothing itself.").into());
                let _ = transom_ui::spawn("transom-notepad", &[path]);
            },
        );
    });
    let weak = w.as_weak();
    w.on_rec_new_key(move || {
        let Some(w) = weak.upgrade() else { return };
        act(&w, || crate::installer::request(&["recovery-key-new"]), |w, m| {
            let key = m.trim().trim_start_matches("Recovery key:").trim().to_string();
            w.set_rec_key(key.into());
            w.set_rec_note("Your new recovery key is below. Write it down or save it to a USB drive now: it isn't shown again, and the old one no longer works.".into());
        });
    });
    let weak = w.as_weak();
    w.on_rec_save_key(move || {
        let Some(w) = weak.upgrade() else { return };
        let key = w.get_rec_key().to_string();
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
        let opts = crate::filedialog::Options { saving: true, start: Some(crate::fsview::home()), file_name: format!("Transom recovery key for {host}.txt"), filters: Vec::new(), folder: false };
        let back = w.as_weak();
        let _ = crate::filedialog::show(opts, move |chosen: Option<PathBuf>| {
            let Some(p) = chosen else { return };
            let text = format!(
                "Transom recovery key for {host}\r\n\r\n{key}\r\n\r\nAt the sign-in screen, Forgot password takes this key, an account's name and a new\r\npassword. Keep it apart from the computer (a USB drive in a drawer, a printout).\r\n"
            );
            let note = match std::fs::write(&p, text) {
                Ok(()) => format!("Saved to {}. Keep it apart from the computer.", p.display()),
                Err(e) => format!("Not saved: {e}"),
            };
            if let Some(w) = back.upgrade() {
                w.set_rec_note(note.into());
            }
        });
    });
    let weak = w.as_weak();
    w.on_rec_start_over(move || {
        let Some(w) = weak.upgrade() else { return };
        let (name, full, pw, pw2) = (w.get_so_name().trim().to_ascii_lowercase(), w.get_so_full().to_string(), w.get_so_pw().to_string(), w.get_so_pw2().to_string());
        if pw != pw2 {
            w.set_rec_note("The two passwords aren't the same.".into());
            return;
        }
        w.set_so_pw("".into());
        w.set_so_pw2("".into());
        act(&w, move || crate::installer::request(&["start-over", &name, &full, &pw]), |w, m| {
            w.set_so_step(0);
            w.set_rec_note(m.into());
        });
    });
}

/// The page shown: its state looked at afresh.
pub fn shown(w: &SettingsWindow, on: bool) {
    if on {
        w.set_rec_note("".into());
        w.set_rec_key("".into());
        w.set_so_step(0);
        refresh(w);
    }
}

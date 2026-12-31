//! Settings' Security page (R12, docs/security.md): above the `[security]`
//! settings, what the layers are doing: the first-run check and the lists'
//! ages, programs in trial mode (Trust), the tripwire's events and the
//! programs always allowed (Watch again), File history (Back up now,
//! Restore a folder, choosing and erasing a backup drive).

use crate::{SecRow, SettingsWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Page {
    /// What each trial row trusts (a file, or an installed program's name).
    trial: Vec<String>,
    allowed: Vec<String>,
    /// Removable drives offered: their UUIDs.
    drives: Vec<String>,
}

thread_local! {
    static P: RefCell<Page> = RefCell::new(Page::default());
}

struct Look {
    summary: String,
    trial: Vec<(String, String, String, &'static str)>,
    tripwire: String,
    allowed: Vec<(String, String)>,
    backup: String,
    drives: Vec<(String, String)>,
}

fn age(t: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    match now.saturating_sub(t) {
        _ if t == 0 => "never".into(),
        d if d < 120 => "just now".into(),
        d if d < 7200 => format!("{} minutes ago", d / 60),
        d if d < 172_800 => format!("{} hours ago", d / 3600),
        d => format!("{} days ago", d / 86400),
    }
}

fn look() -> Look {
    let sec = transom_config::security();
    let mut summary = vec![format!(
        "First-run check of Windows programs: {}. {}",
        if sec.check_programs { "on" } else { "off" },
        if sec.listed_only { "Only trusted publishers' programs run normally." } else { "Validly signed programs run normally; others start in trial mode." }
    )];
    // The lists (lists.ini, written by the list service).
    let info = std::fs::read_to_string("/config/security/lists/lists.ini").unwrap_or_default();
    let doc = transom_config::transom_ini::Document::parse(&info, "lists.ini").ok();
    let mut lists = Vec::new();
    if let Some(d) = &doc {
        for s in d.sections().iter().filter(|s| s.name.starts_with("source.")) {
            let g = |k: &str| s.value(k).unwrap_or("").trim().to_string();
            lists.push(format!("{} ({} {}, {})", g("title"), g("count"), g("kind"), age(g("updated").parse().unwrap_or(0))));
        }
    }
    summary.push(if lists.is_empty() { "Lists: none downloaded yet.".into() } else { format!("Lists: {}.", lists.join("; ")) });
    if sec.abuse_ch_key.is_none() {
        summary.push("Known harmful programs: no list (it needs an abuse.ch key, below).".into());
    }
    // Programs in trial mode: installed ones, and this person's own.
    let mut trial = Vec::new();
    for a in transom_config::bottle::list().into_iter().flatten() {
        if a.trust.mode == transom_config::bottle::TrustMode::Trial {
            trial.push((a.name.clone(), format!("installed; {} (an administrator approves)", a.trust.detail), a.id.clone(), "Trust"));
        }
    }
    let home = crate::fsview::home();
    if let Ok(rd) = std::fs::read_dir(transom_config::bottle::portable_dir(&home)) {
        for e in rd.flatten() {
            let t = std::fs::read_to_string(e.path().join("portable.ini")).unwrap_or_default();
            let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default();
            let exe = get("exe");
            let name = Path::new(&exe).file_name().unwrap_or_default().to_string_lossy().into_owned();
            match get("mode").as_str() {
                "trial" => trial.push((name, format!("yours, run without installing; {}", get("detail")), exe, "Trust")),
                // Known harmful: an administrator can allow it.
                "refused" => trial.push((name, "on the list of known harmful programs: not run (an administrator can allow it)".into(), format!("allow:{exe}"), "Allow")),
                _ => {}
            }
        }
    }
    // The tripwire and File history, from transom-guard.
    let mut tripwire = format!("Ransomware tripwire: {}.", if sec.tripwire { format!("on ({} existing files changed within {} s pauses a program)", sec.tripwire_files, sec.tripwire_seconds.as_secs()) } else { "off".into() });
    let mut allowed = Vec::new();
    let mut backup = "File history: transom-guard isn't answering.".to_string();
    match crate::security::guard(&["status"]) {
        Ok(lines) => {
            let mut events = Vec::new();
            for l in lines {
                let f: Vec<&str> = l.split('\t').collect();
                match f.as_slice() {
                    ["event", _, t, _, _, name, count, state, _] => events.push(format!("{name}: {count} files, {} ({state})", age(t.parse().unwrap_or(0)))),
                    ["allowed", user, bottle] => allowed.push((bottle.to_string(), user.to_string())),
                    ["backup", drive, present, last, bytes, versions, running, enc, every, err @ ..] => {
                        backup = if drive.is_empty() {
                            "File history: no backup drive chosen. Plug in a USB drive and choose it below (it will be erased).".into()
                        } else {
                            format!(
                                "File history: the backup drive is {} ({}), backed up every {} minutes. Last backup: {}{}.{}",
                                if *present == "present" { "plugged in" } else { "not plugged in" },
                                if *enc == "encrypted" { "encrypted" } else { "not encrypted" },
                                every.parse::<u64>().unwrap_or(3600) / 60,
                                if *last == "0" { "never".into() } else { format!("{} ({} MB copied, {versions} versions kept)", age(last.parse().unwrap_or(0)), bytes.parse::<u64>().unwrap_or(0) >> 20) },
                                if *running == "running" { "; one is running now" } else { "" },
                                err.first().filter(|e| !e.is_empty()).map(|e| format!(" Last problem: {e}.")).unwrap_or_default()
                            )
                        };
                    }
                    _ => {}
                }
            }
            if !events.is_empty() {
                tripwire.push_str(&format!(" Recent: {}.", events.join("; ")));
            }
        }
        Err(e) => tripwire.push_str(&format!(" ({e})")),
    }
    let drives = transom_config::drives::list().into_iter().filter(|d| d.removable && d.path.is_some() && !d.readonly).map(|d| (format!("{}: {}", d.letter, if d.label.is_empty() { "USB drive".to_string() } else { d.label.clone() }), d.uuid.clone())).collect();
    Look { summary: summary.join("\n"), trial, tripwire, allowed, backup, drives }
}

fn fill(w: &SettingsWindow, l: Look) {
    w.set_sec_summary(l.summary.into());
    w.set_sec_trial(ModelRc::new(VecModel::from(l.trial.iter().map(|(n, d, _, a)| SecRow { name: n.into(), detail: d.into(), action: (*a).into() }).collect::<Vec<_>>())));
    w.set_sec_tripwire(l.tripwire.into());
    w.set_sec_allowed(ModelRc::new(VecModel::from(l.allowed.iter().map(|(b, u)| SecRow { name: b.into(), detail: u.into(), action: "Watch again".into() }).collect::<Vec<_>>())));
    w.set_sec_backup(l.backup.into());
    w.set_sec_drives(ModelRc::new(VecModel::from(l.drives.iter().map(|d| slint::SharedString::from(d.0.as_str())).collect::<Vec<_>>())));
    P.with(|p| {
        let mut p = p.borrow_mut();
        p.trial = l.trial.into_iter().map(|t| t.2).collect();
        p.allowed = l.allowed.into_iter().map(|a| a.0).collect();
        p.drives = l.drives.into_iter().map(|d| d.1).collect();
    });
}

fn refresh(w: &SettingsWindow) {
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let l = look();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(w) = weak.upgrade() {
                fill(&w, l);
            }
        });
    });
}

/// Something done in the background; then what happened, and a fresh look.
fn act(w: &SettingsWindow, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
    w.set_sec_busy(true);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let r = f();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_sec_busy(false);
            match r {
                Ok(m) => w.set_sec_note(m.into()),
                Err(e) if e.contains("cancelled") || e.contains("refused") => {}
                Err(e) => w.set_sec_note(format!("Not done: {e}").into()),
            }
            refresh(&w);
        });
    });
}

fn guard_ok(args: &[&str]) -> Result<String, String> {
    let lines = crate::security::guard(args)?;
    let first = lines.first().cloned().unwrap_or_default();
    match first.strip_prefix("error ") {
        Some(e) => Err(e.into()),
        None => Ok(first.strip_prefix("ok ").unwrap_or(&first).to_string()),
    }
}

pub fn init(w: &SettingsWindow, page: i32) {
    w.set_security_page(page);
    let weak = w.as_weak();
    w.on_sec_trust(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(what) = P.with(|p| p.borrow().trial.get(i as usize).cloned()) else { return };
        act(&w, move || {
            let o = match what.strip_prefix("allow:") {
                Some(file) => std::process::Command::new("transom").args(["admin", "security", "allow", file]).output(),
                None => std::process::Command::new("transom-bottle").args(["trust", &what]).output(),
            }
            .map_err(|e| e.to_string())?;
            let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr).replace("transom-bottle: ", ""));
            if o.status.success() { Ok(if text.trim().is_empty() { "Trusted.".into() } else { text.trim().to_string() }) } else { Err(text.trim().to_string()) }
        });
    });
    let weak = w.as_weak();
    w.on_sec_watch_again(move |i| {
        let Some(w) = weak.upgrade() else { return };
        let Some(b) = P.with(|p| p.borrow().allowed.get(i as usize).cloned()) else { return };
        act(&w, move || guard_ok(&["watch-again", &b]));
    });
    let weak = w.as_weak();
    w.on_sec_backup_now(move || {
        if let Some(w) = weak.upgrade() {
            act(&w, || guard_ok(&["backup-now"]));
        }
    });
    w.on_sec_restore_folder(|| {
        let opts = crate::filedialog::Options { saving: false, start: Some(crate::fsview::home()), file_name: String::new(), filters: Vec::new(), folder: true };
        let _ = crate::filedialog::show(opts, |chosen: Option<PathBuf>| {
            if let Some(p) = chosen {
                let _ = transom_ui::spawn("transom-security", &["versions", &p.to_string_lossy()]);
            }
        });
    });
    let weak = w.as_weak();
    w.on_sec_choose_drive(move || {
        let Some(w) = weak.upgrade() else { return };
        let Some(uuid) = P.with(|p| p.borrow().drives.get(w.get_sec_drive().max(0) as usize).cloned()) else { return };
        let encrypt = w.get_sec_encrypt();
        let pass = w.get_sec_pass().to_string();
        if encrypt && pass.chars().count() < 8 {
            w.set_sec_note("The passphrase must be at least 8 characters (you need it to open the drive on another computer).".into());
            return;
        }
        w.set_sec_pass("".into());
        act(&w, move || crate::installer::request(&["backup-setup", &uuid, if encrypt { "encrypt" } else { "plain" }, &pass]));
    });
}

/// The page shown (or left): its state looked at afresh.
pub fn shown(w: &SettingsWindow, on: bool) {
    if on {
        w.set_sec_note("".into());
        refresh(w);
    }
}

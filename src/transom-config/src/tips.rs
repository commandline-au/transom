//! Tips (R13, design rule 10; docs/desktop.md, Tips): where Transom behaves
//! differently from Windows, a short tip in place the first time (the snip
//! bar, quick settings, the tray, trial mode, the tripwire's question), in
//! one style, until the person dismisses it ("Got it") or turns tips off.
//! Kept with the person's desktop settings (`~/Settings/desktop.ini`,
//! `[desktop] tips = yes|no` and `tips_seen = snip, tray, ...`), so every
//! program (the compositor's snip bar, the shell, transom-bottle) agrees.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Settings").join("desktop.ini"))
}

fn read() -> (bool, Vec<String>) {
    let Some(p) = path() else { return (false, Vec::new()) };
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let Ok(doc) = transom_ini::Document::parse(&text, &p.to_string_lossy()) else { return (true, Vec::new()) };
    let on = doc.value("desktop", "tips").is_none_or(|v| !v.trim().eq_ignore_ascii_case("no"));
    let seen = doc.get("desktop", "tips_seen").map(|e| e.as_list()).unwrap_or_default();
    (on, seen)
}

fn write(key: &str, value: &str) {
    let Some(p) = path() else { return };
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let Ok(new) = transom_ini::edit::set(&text, "desktop", key, value) else { return };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("ini.new");
    if std::fs::write(&tmp, new).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

/// Whether tips are on (yes unless the person turned them off).
pub fn on() -> bool {
    read().0
}

/// Whether the tip `name` should show now: tips on, and not dismissed.
pub fn should_show(name: &str) -> bool {
    let (on, seen) = read();
    on && !seen.iter().any(|s| s.eq_ignore_ascii_case(name))
}

/// The tip `name` was dismissed ("Got it"): not shown again.
pub fn dismiss(name: &str) {
    let (_, mut seen) = read();
    if !seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
        seen.push(name.to_string());
        write("tips_seen", &seen.join(", "));
    }
}

/// Tips on or off. Turned on again, every tip shows again.
pub fn set_on(on: bool) {
    write("tips", if on { "yes" } else { "no" });
    if on {
        write("tips_seen", "");
    }
}

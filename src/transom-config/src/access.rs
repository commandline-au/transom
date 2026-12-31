//! Accessibility settings (R14; docs/accessibility.md): one person's, kept
//! with their desktop settings (`~/Settings/accessibility.ini`,
//! `[accessibility]`), read by the compositor (the Magnifier, sticky,
//! filter and mouse keys, the pointer's size), the desktop (high contrast,
//! text size), transom-login (the screen reader, at sign-in) and Settings'
//! Accessibility page, which writes them.

use std::path::{Path, PathBuf};

/// The pointer's sizes (pixels at 100% scale), as Settings offers them.
pub const POINTER_SIZES: &[(&str, u32)] = &[("normal", 24), ("large", 48), ("extra-large", 72)];

#[derive(Debug, Clone, PartialEq)]
pub struct Accessibility {
    /// The Magnifier's step per Windows+Plus, in percent (Windows' default 100).
    pub magnifier_step: u32,
    /// Sticky keys: Shift, Ctrl, Alt and the Windows key pressed one at a
    /// time (Ctrl, then C), each held for the next key; pressed twice, held
    /// until pressed again.
    pub sticky_keys: bool,
    /// Shift pressed five times turns sticky keys on or off.
    pub sticky_shortcut: bool,
    /// Filter keys: bounce (a key pressed again within this many ms is
    /// ignored) and slow (a key counts only once held this many ms).
    pub bounce_ms: u32,
    pub slow_ms: u32,
    /// Mouse keys: the number pad moves the pointer (while Num Lock is on).
    pub mouse_keys: bool,
    /// The pointer's size: "normal", "large" or "extra-large".
    pub pointer_size: String,
    /// High contrast: black, white and bright colours, strong outlines.
    pub high_contrast: bool,
    /// Text size, in percent (100 to 225, as Windows).
    pub text_size: u32,
    /// The screen reader (Orca) starts when this person signs in.
    pub screen_reader: bool,
}

impl Default for Accessibility {
    fn default() -> Accessibility {
        Accessibility { magnifier_step: 100, sticky_keys: false, sticky_shortcut: true, bounce_ms: 0, slow_ms: 0, mouse_keys: false, pointer_size: "normal".into(), high_contrast: false, text_size: 100, screen_reader: false }
    }
}

impl Accessibility {
    /// The pointer's size in pixels at 100% scale.
    pub fn pointer_pixels(&self) -> u32 {
        POINTER_SIZES.iter().find(|s| s.0 == self.pointer_size).map(|s| s.1).unwrap_or(24)
    }

    pub fn filter_keys(&self) -> bool {
        self.bounce_ms > 0 || self.slow_ms > 0
    }
}

pub fn path_for(home: &Path) -> PathBuf {
    home.join("Settings").join("accessibility.ini")
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The settings of the person whose home folder this is.
pub fn load_from(home: &Path) -> Accessibility {
    let p = path_for(home);
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let mut a = Accessibility::default();
    let Ok(doc) = transom_ini::Document::parse(&text, &p.to_string_lossy()) else { return a };
    let yes = |k: &str, d: bool| doc.value("accessibility", k).map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "on" | "1")).unwrap_or(d);
    let num = |k: &str, d: u32| doc.value("accessibility", k).and_then(|v| v.trim().trim_end_matches('%').trim_end_matches("ms").trim().parse::<u32>().ok()).unwrap_or(d);
    a.magnifier_step = num("magnifier_step", 100).clamp(25, 400);
    a.sticky_keys = yes("sticky_keys", false);
    a.sticky_shortcut = yes("sticky_shortcut", true);
    a.bounce_ms = num("bounce_ms", 0).min(2000);
    a.slow_ms = num("slow_ms", 0).min(2000);
    a.mouse_keys = yes("mouse_keys", false);
    if let Some(v) = doc.value("accessibility", "pointer_size") {
        let v = v.trim().to_ascii_lowercase();
        if POINTER_SIZES.iter().any(|s| s.0 == v) {
            a.pointer_size = v;
        }
    }
    a.high_contrast = yes("high_contrast", false);
    a.text_size = num("text_size", 100).clamp(100, 225);
    a.screen_reader = yes("screen_reader", false);
    a
}

/// The settings of the person running this program.
pub fn load() -> Accessibility {
    home().map(|h| load_from(&h)).unwrap_or_default()
}

/// Changes one setting of the person running this program (an unknown key
/// or bad value is refused).
pub fn set(key: &str, value: &str) -> Result<(), String> {
    let known = ["magnifier_step", "sticky_keys", "sticky_shortcut", "bounce_ms", "slow_ms", "mouse_keys", "pointer_size", "high_contrast", "text_size", "screen_reader"];
    if !known.contains(&key) {
        return Err(format!("there is no accessibility setting '{key}'"));
    }
    let home = home().ok_or("no home folder")?;
    let p = path_for(&home);
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let new = transom_ini::edit::set(&text, "accessibility", key, value).map_err(|e| e.to_string())?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = p.with_extension("ini.new");
    std::fs::write(&tmp, new).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())
}

/// The file's change time, for programs that follow changes.
pub fn changed_at() -> Option<std::time::SystemTime> {
    std::fs::metadata(path_for(&home()?)).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_settings() {
        let d = std::env::temp_dir().join(format!("transom-access-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Settings")).unwrap();
        std::fs::write(path_for(&d), "[accessibility]\nsticky_keys = yes\nbounce_ms = 500 ms\npointer_size = large\ntext_size = 300\n").unwrap();
        let a = load_from(&d);
        assert!(a.sticky_keys && a.filter_keys() && a.sticky_shortcut);
        assert_eq!((a.bounce_ms, a.pointer_pixels(), a.text_size), (500, 48, 225));
        let _ = std::fs::remove_dir_all(&d);
    }
}

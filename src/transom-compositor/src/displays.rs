//! Screens: where each one sits, its mode, its scale (100%, 125% ...) and
//! variable refresh rate, from `$HOME/Settings/displays.ini` (docs/hardware.md,
//! Screens). The layout in use is written to
//! `$XDG_RUNTIME_DIR/transom-displays.ini` for `transom displays`.
//!
//! ```ini
//! [displays]
//! main = HDMI-A-1        ; the screen with the taskbar
//! vrr = auto             ; auto (full-screen games), always, off
//!
//! [HDMI-A-1]
//! scale = 125%           ; or auto
//! position = 1920,0      ; or auto (to the right of the others)
//! mode = 2560x1440@144   ; or preferred
//! ```

use std::path::PathBuf;

/// A screen's modes (width, height, refresh rate in Hz), the preferred one
/// first, kept with its output for `transom-displays.ini` (the Display page
/// offers them).
pub struct ModeList(pub Vec<(u16, u16, u32)>);

impl ModeList {
    /// `1920x1080@60 (preferred), 1920x1080@50, 1280x720@60`: each size and
    /// rate once, largest first after the preferred one.
    pub fn new(modes: impl IntoIterator<Item = (u16, u16, u32)>, preferred: Option<(u16, u16, u32)>) -> ModeList {
        let mut v: Vec<(u16, u16, u32)> = modes.into_iter().collect();
        v.sort_by(|a, b| (b.0 as u32 * b.1 as u32, b.2).cmp(&(a.0 as u32 * a.1 as u32, a.2)));
        v.dedup();
        if let Some(p) = preferred {
            v.retain(|m| *m != p);
            v.insert(0, p);
        }
        ModeList(v)
    }

    pub fn text(&self) -> String {
        self.0
            .iter()
            .enumerate()
            .map(|(i, (w, h, hz))| format!("{w}x{h}@{hz}{}", if i == 0 { " (preferred)" } else { "" }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}
use transom_ini::Document;

#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub scale: Option<f64>,
    pub position: Option<(i32, i32)>,
    /// Width, height and refresh rate (Hz, 0 = any).
    pub mode: Option<(u16, u16, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vrr {
    Auto,
    Always,
    Off,
}

#[derive(Debug, Clone)]
pub struct Displays {
    pub main: Option<String>,
    pub vrr: Vrr,
    doc: Option<Document>,
}

pub fn path() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Settings").join("displays.ini"))
}

impl Displays {
    pub fn load() -> Displays {
        let doc = path().and_then(|p| Document::load(&p).ok());
        Displays::from_doc(doc)
    }

    pub fn from_doc(doc: Option<Document>) -> Displays {
        let get = |k: &str| doc.as_ref().and_then(|d| d.value("displays", k)).map(|v| v.trim().to_string());
        let vrr = match get("vrr").as_deref().map(str::to_ascii_lowercase).as_deref() {
            Some("always") => Vrr::Always,
            Some("off") | Some("no") => Vrr::Off,
            _ => Vrr::Auto,
        };
        Displays { main: get("main").filter(|m| !m.is_empty()), vrr, doc }
    }

    /// One screen's settings; anything missing or not understood is `auto`.
    pub fn screen(&self, name: &str) -> Screen {
        let get = |k: &str| self.doc.as_ref().and_then(|d| d.value(name, k)).map(|v| v.trim().to_ascii_lowercase());
        Screen {
            scale: get("scale").and_then(|v| parse_scale(&v)),
            position: get("position").and_then(|v| {
                let (x, y) = v.split_once(',')?;
                Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
            }),
            mode: get("mode").and_then(|v| parse_mode(&v)),
        }
    }
}

/// "125%", "1.25" (the same); between 50% and 300%, in steps of 25%.
pub fn parse_scale(v: &str) -> Option<f64> {
    let n: f64 = match v.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok()? / 100.0,
        None => v.parse().ok()?,
    };
    (0.5..=3.0).contains(&n).then(|| (n * 4.0).round() / 4.0)
}

/// "1920x1080@60", "1920x1080".
pub fn parse_mode(v: &str) -> Option<(u16, u16, u32)> {
    let (size, hz) = v.split_once('@').map_or((v, None), |(s, h)| (s, Some(h)));
    let (w, h) = size.split_once('x')?;
    let hz = match hz {
        Some(h) => h.trim().trim_end_matches("hz").parse::<f64>().ok()?.round() as u32,
        None => 0,
    };
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?, hz))
}

/// The scale Windows would suggest for a screen: from its pixel density,
/// 100% up to 120 dots per inch, then 125%, 150%, 175%, 200%. Screens that
/// don't say their size (projectors, most VMs) stay at 100%.
pub fn auto_scale(width_px: i32, width_mm: i32) -> f64 {
    if width_mm < 100 || width_px <= 0 {
        return 1.0;
    }
    let dpi = width_px as f64 / (width_mm as f64 / 25.4);
    match dpi {
        d if d < 120.0 => 1.0,
        d if d < 144.0 => 1.25,
        d if d < 168.0 => 1.5,
        d if d < 192.0 => 1.75,
        _ => 2.0,
    }
}

/// Writes the screens in use for `transom displays`.
pub fn publish(lines: &[(String, String)]) {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
    let mut s = String::from("; The screens in use, written by transom-compositor. Settings: ~/Settings/displays.ini\n");
    for (name, body) in lines {
        s.push_str(&format!("\n[{name}]\n{body}"));
    }
    let _ = std::fs::write(PathBuf::from(dir).join("transom-displays.ini"), s);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert_eq!(parse_scale("125%"), Some(1.25));
        assert_eq!(parse_scale("1.3"), Some(1.25));
        assert_eq!(parse_scale("400%"), None);
        assert_eq!(parse_mode("2560x1440@143.9"), Some((2560, 1440, 144)));
        assert_eq!(parse_mode("1366x768"), Some((1366, 768, 0)));
        assert_eq!(parse_mode("big"), None);
        let doc = Document::parse("[displays]\nmain = HDMI-A-1\nvrr = off\n[HDMI-A-1]\nscale = 150%\nposition = 1920, 0\n", "displays.ini").unwrap();
        let d = Displays::from_doc(Some(doc));
        assert_eq!((d.main.as_deref(), d.vrr), (Some("HDMI-A-1"), Vrr::Off));
        assert_eq!(d.screen("HDMI-A-1"), Screen { scale: Some(1.5), position: Some((1920, 0)), mode: None });
        assert_eq!(d.screen("eDP-1"), Screen { scale: None, position: None, mode: None });
    }

    #[test]
    fn suggested_scale() {
        // The dv6: 1366x768 on a 15.6" panel (344 mm wide).
        assert_eq!(auto_scale(1366, 344), 1.0);
        // The VN7: 1920x1080 on a 17.3" panel (382 mm).
        assert_eq!(auto_scale(1920, 382), 1.25);
        // A 13.3" 2560x1600 laptop (286 mm).
        assert_eq!(auto_scale(2560, 286), 2.0);
        // A 27" 1440p monitor (597 mm), and a VM with no size.
        assert_eq!(auto_scale(2560, 597), 1.0);
        assert_eq!(auto_scale(1280, 0), 1.0);
    }
}

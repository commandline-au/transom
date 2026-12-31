//! The person's Transom theme in each bottle's registry (docs/bottles.md,
//! Theme; R12 patch): Windows programs that follow Windows' theme (light
//! or dark, the accent colour) read it from the registry, and in a bottle
//! found nothing, so they fell back to Windows' light defaults and blue.
//!
//! Written into the prefix's user.reg as a bottle starts, before Wine runs
//! in it (prefix.rs, set_user_values): Wine's server holds the registry in memory while a bottle runs
//! and writes the whole file back, so the file is only safe to change while
//! it isn't running. A program started into a bottle that is running
//! already gets the theme as it was when the bottle started (as running
//! programs do; changes reach them at the bottle's next start).
//!
//! The values, as Windows 10 and 11 keep them (HKEY_CURRENT_USER):
//!
//! - `Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`:
//!   `AppsUseLightTheme` and `SystemUsesLightTheme`, 1 for light, 0 for dark.
//! - `Software\Microsoft\Windows\DWM`: `AccentColor` (0xFFBBGGRR),
//!   `ColorizationColor` and `ColorizationAfterglow` (0xC4RRGGBB, as Windows
//!   writes them for an accent chosen in Settings).
//! - `Software\Microsoft\Windows\CurrentVersion\Explorer\Accent`:
//!   `AccentPalette` (eight colours, four bytes each: red, green, blue and
//!   a zero, lightest first, the accent itself fourth), `AccentColorMenu`
//!   (the accent) and `StartColorMenu` (the first darker shade), both
//!   0xFFBBGGRR.
//!
//! The palette's shades: Windows doesn't document how it makes them. Its
//! default palette for the blue #0078D7 (A6D8FF 76B9ED 429CE3 0078D7
//! 005A9E 004275 002642) keeps the hue: the darker shades are the accent
//! scaled towards black (74.5%, 54.8% and 31.2% of each channel), the
//! lighter ones about the accent mixed with white (27%, 48% and 70% of the
//! way). Transom makes them so, which gives that palette back to within 4
//! steps a channel, the lightest to within 13 (Windows takes its blue to
//! full sooner). The eighth colour, which Windows fills with a colour of
//! its own, is the darkest shade again.

use std::fs;
use std::path::Path;

/// The person's theme, as their desktop shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub light: bool,
    pub accent: (u8, u8, u8),
    /// High contrast (R14, Settings, Accessibility): Windows' High Contrast
    /// Black colours, its high contrast flag, visual styles off.
    pub high_contrast: bool,
    /// Text size in percent (R14): Windows' DPI for the bottle's programs
    /// (96 at 100%), which scales text in those that follow it.
    pub text_size: u32,
    /// The main screen's scale in percent, which the DPI has in it too:
    /// programs draw in the screen's own pixels, so without it their text
    /// stayed small on a scaled screen (R17).
    pub scale: u32,
}

/// The main screen's scale in percent, as the compositor notes it (100
/// without a desktop).
pub fn screen_scale() -> u32 {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return 100 };
    main_scale(&fs::read_to_string(Path::new(&dir).join("transom-displays.ini")).unwrap_or_default())
}

fn main_scale(displays: &str) -> u32 {
    let Ok(doc) = transom_ini::Document::parse(displays, "transom-displays.ini") else { return 100 };
    doc.sections().iter().find(|s| s.value("main") == Some("yes")).and_then(|s| s.value("scale")?.trim_end_matches('%').parse().ok()).unwrap_or(100)
}

impl Theme {
    /// From the person's desktop.ini (`theme =`, `scheme =`, `accent =`),
    /// as the desktop and the compositor read it.
    pub fn of(home: &Path, scale: u32) -> Theme {
        let text = fs::read_to_string(home.join("Settings").join("desktop.ini")).unwrap_or_default();
        let a = transom_config::access::load_from(home);
        Theme { light: !transom_config::schemes::dark_of(&text) && !a.high_contrast, accent: transom_config::schemes::accent_of(&text), high_contrast: a.high_contrast, text_size: a.text_size, scale }
    }
}

/// How far each lighter shade is mixed towards white (Light1, Light2,
/// Light3), and how much of the accent each darker one keeps (Dark1,
/// Dark2, Dark3): measured from Windows' default palette.
const LIGHTER: [f64; 3] = [0.27, 0.48, 0.70];
const DARKER: [f64; 3] = [0.745, 0.548, 0.312];

/// The accent's palette, lightest first, as Windows' AccentPalette.
pub fn palette(accent: (u8, u8, u8)) -> [(u8, u8, u8); 8] {
    let each = |f: &dyn Fn(f64) -> f64| (f(accent.0 as f64).round() as u8, f(accent.1 as f64).round() as u8, f(accent.2 as f64).round() as u8);
    let light = |t: f64| each(&|c| c + (255.0 - c) * t);
    let dark = |k: f64| each(&|c| c * k);
    let d3 = dark(DARKER[2]);
    [light(LIGHTER[2]), light(LIGHTER[1]), light(LIGHTER[0]), accent, dark(DARKER[0]), dark(DARKER[1]), d3, d3]
}

/// 0xAABBGGRR, as Windows' DWORD colours (COLORREF with alpha).
fn abgr(a: u8, (r, g, b): (u8, u8, u8)) -> u32 {
    (a as u32) << 24 | (b as u32) << 16 | (g as u32) << 8 | r as u32
}

/// 0xAARRGGBB, as DWM's colorization colours.
fn argb(a: u8, (r, g, b): (u8, u8, u8)) -> u32 {
    (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32
}

fn dword(v: u32) -> String {
    format!("dword:{v:08x}")
}

/// The keys and values (name, data in Wine's registry file format), keys
/// with their separators doubled as user.reg writes them.
pub fn values(t: &Theme) -> Vec<(&'static str, Vec<(String, String)>)> {
    let p = palette(t.accent);
    let light = dword(t.light as u32);
    let bytes: Vec<String> = p.iter().flat_map(|&(r, g, b)| [r, g, b, 0]).map(|b| format!("{b:02x}")).collect();
    let v = |n: &str, d: String| (n.to_string(), d);
    let s = |d: &str| format!("\"{d}\"");
    // Windows' High Contrast Black's colours are set apart, by
    // high_contrast_colours (the bottle's own colours kept and put back);
    // with high contrast off, Wine's light visual style is on, as a new
    // bottle has it.
    let hc = t.high_contrast;
    let mut keys = vec![
        (r"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", vec![v("AppsUseLightTheme", light.clone()), v("SystemUsesLightTheme", light)]),
        (
            r"Software\\Microsoft\\Windows\\DWM",
            vec![v("AccentColor", dword(abgr(0xff, t.accent))), v("ColorizationColor", dword(argb(0xc4, t.accent))), v("ColorizationAfterglow", dword(argb(0xc4, t.accent)))],
        ),
        (
            r"Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
            vec![v("AccentPalette", format!("hex:{}", bytes.join(","))), v("AccentColorMenu", dword(abgr(0xff, p[3]))), v("StartColorMenu", dword(abgr(0xff, p[4])))],
        ),
    ];
    keys.extend(vec![
        (r"Control Panel\\Accessibility\\HighContrast", vec![v("Flags", s(if hc { "127" } else { "126" })), v("High Contrast Scheme", if hc { s("High Contrast Black") } else { String::new() })]),
        (r"Software\\Microsoft\\Windows\\CurrentVersion\\ThemeManager", vec![v("ThemeActive", s(if hc { "0" } else { "1" }))]),
        // Text size and the screen's scale: the bottle's DPI (Wine reads it
        // at start), at most Windows' own 500%.
        (r"Control Panel\\Desktop", vec![v("LogPixels", dword((96 * t.text_size.clamp(100, 225) * t.scale.max(100) / 10_000).min(480)))]),
    ]);
    keys
}

/// High Contrast Black's colours for Control Panel\Colors, in Wine's
/// registry file format, when high contrast is on (prefix::set_user_colours
/// keeps the bottle's own colours and puts them back after).
pub fn high_contrast_colours(t: &Theme) -> Option<Vec<(String, String)>> {
    t.high_contrast.then(|| HIGH_CONTRAST_COLOURS.iter().map(|(n, c)| (n.to_string(), format!("\"{c}\""))).collect())
}

/// Windows' High Contrast Black system colours ("R G B"), as Windows 10
/// writes them to Control Panel\Colors.
const HIGH_CONTRAST_COLOURS: &[(&str, &str)] = &[
    ("ActiveBorder", "0 0 0"),
    ("ActiveTitle", "0 0 255"),
    ("AppWorkspace", "0 0 0"),
    ("Background", "0 0 0"),
    ("ButtonAlternateFace", "192 192 192"),
    ("ButtonDkShadow", "255 255 255"),
    ("ButtonFace", "0 0 0"),
    ("ButtonHilight", "255 255 255"),
    ("ButtonLight", "255 255 255"),
    ("ButtonShadow", "255 255 255"),
    ("ButtonText", "255 255 255"),
    ("GradientActiveTitle", "0 0 255"),
    ("GradientInactiveTitle", "0 255 255"),
    ("GrayText", "0 255 0"),
    ("Hilight", "0 255 255"),
    ("HilightText", "0 0 0"),
    ("HotTrackingColor", "255 255 0"),
    ("InactiveBorder", "255 255 255"),
    ("InactiveTitle", "0 255 255"),
    ("InactiveTitleText", "0 0 0"),
    ("InfoText", "255 255 255"),
    ("InfoWindow", "0 0 0"),
    ("Menu", "0 0 0"),
    ("MenuBar", "0 0 0"),
    ("MenuHilight", "0 255 255"),
    ("MenuText", "255 255 255"),
    ("Scrollbar", "0 0 0"),
    ("TitleText", "255 255 255"),
    ("Window", "0 0 0"),
    ("WindowFrame", "255 255 255"),
    ("WindowText", "255 255 255"),
];

/// user.reg's text with the theme set (as set_user_values writes it).
#[cfg(test)]
fn set_in(text: &str, t: &Theme, now: u64) -> String {
    let mut text = text.to_string();
    for (key, vals) in values(t) {
        text = crate::prefix::set_reg_values(&text, key, &vals, now);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: (u8, u8, u8), b: (u8, u8, u8), by: i32) -> bool {
        (a.0 as i32 - b.0 as i32).abs() <= by && (a.1 as i32 - b.1 as i32).abs() <= by && (a.2 as i32 - b.2 as i32).abs() <= by
    }

    fn hex(h: u32) -> (u8, u8, u8) {
        ((h >> 16) as u8, (h >> 8) as u8, h as u8)
    }

    #[test]
    fn windows_default_blue_palette() {
        // Windows' own palette for its default accent.
        let want = [0xA6D8FF, 0x76B9ED, 0x429CE3, 0x0078D7, 0x005A9E, 0x004275, 0x002642];
        let got = palette(hex(0x0078D7));
        for (i, w) in want.iter().enumerate() {
            // The lightest within 13 steps a channel (Windows takes its blue
            // to full sooner), the rest within 4.
            assert!(near(got[i], hex(*w), if i == 0 { 13 } else { 4 }), "shade {i}: {:?} for {w:06x}", got[i]);
        }
        assert_eq!(got[3], hex(0x0078D7));
        assert_eq!(got[7], got[6]);
    }

    #[test]
    fn palettes_keep_the_hue_light_to_dark() {
        let lum = |(r, g, b): (u8, u8, u8)| 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
        // The hue as HSV has it, in degrees.
        let hue = |(r, g, b): (u8, u8, u8)| {
            let (r, g, b) = (r as f64, g as f64, b as f64);
            let (max, min) = (r.max(g).max(b), r.min(g).min(b));
            let d = max - min;
            let h = if max == r { (g - b) / d } else if max == g { 2.0 + (b - r) / d } else { 4.0 + (r - g) / d };
            (h * 60.0).rem_euclid(360.0)
        };
        for (_, accent, _) in transom_config::schemes::SCHEMES {
            let a = transom_config::schemes::parse_hex(accent).unwrap();
            let p = palette(a);
            for i in 0..6 {
                assert!(lum(p[i]) > lum(p[i + 1]), "{accent}: {p:?}");
            }
            for c in &p[..6] {
                let d = (hue(*c) - hue(a)).abs();
                assert!(d.min(360.0 - d) < 4.0, "{accent}: {c:?}");
            }
        }
        assert_eq!(palette((255, 255, 255))[0], (255, 255, 255));
        assert_eq!(palette((0, 0, 0))[6], (0, 0, 0));
    }

    #[test]
    fn the_dword_colours() {
        // Sienna, Transom's own: #ff6b1a.
        let t = Theme { light: false, accent: (0xff, 0x6b, 0x1a), high_contrast: false, text_size: 100, scale: 100 };
        assert_eq!(abgr(0xff, t.accent), 0xff1a6bff);
        assert_eq!(argb(0xc4, t.accent), 0xc4ff6b1a);
        let v = values(&t);
        let all: Vec<(String, String)> = v.iter().flat_map(|(_, vals)| vals.clone()).collect();
        let get = |n: &str| all.iter().find(|(k, _)| k == n).map(|(_, d)| d.clone()).unwrap();
        assert_eq!(get("AppsUseLightTheme"), "dword:00000000");
        assert_eq!(get("SystemUsesLightTheme"), "dword:00000000");
        assert_eq!(get("AccentColor"), "dword:ff1a6bff");
        assert_eq!(get("ColorizationColor"), "dword:c4ff6b1a");
        assert_eq!(get("ColorizationAfterglow"), "dword:c4ff6b1a");
        assert_eq!(get("AccentColorMenu"), "dword:ff1a6bff");
        let pal = get("AccentPalette");
        assert!(pal.starts_with("hex:") && pal[4..].split(',').count() == 32, "{pal}");
        // The accent is the fourth colour, each with a zero fourth byte.
        assert_eq!(pal[4..].split(',').skip(12).take(4).collect::<Vec<_>>(), ["ff", "6b", "1a", "00"]);
        let p = palette(t.accent);
        assert_eq!(get("StartColorMenu"), dword(abgr(0xff, p[4])));
        assert_eq!(values(&Theme { light: true, ..t })[0].1[0].1, "dword:00000001");
    }

    #[test]
    fn written_into_user_reg() {
        let t = Theme { light: true, accent: (0x2e, 0xc9, 0x9a), high_contrast: false, text_size: 100, scale: 100 };
        let before = "WINE REGISTRY Version 2\n;; All keys relative to \\\\User\\\\S-1-5-21-0-0-0-1000\n\n#arch=win64\n\n[Software\\\\Microsoft\\\\Windows\\\\DWM] 1700000000\n#time=1d9\n\"AccentColor\"=dword:ffd77800\n\"Composition\"=dword:00000001\n\n[Software\\\\Wine\\\\Fonts\\\\Replacements] 1\n\"Arial\"=\"Liberation Sans\"\n";
        let out = set_in(before, &t, 9);
        // DWM's other values and other keys are kept; the accent replaced.
        assert!(out.contains("[Software\\\\Microsoft\\\\Windows\\\\DWM] 1700000000\n#time=1d9\n\"Composition\"=dword:00000001\n\"AccentColor\"=dword:ff9ac92e\n\"ColorizationColor\"=dword:c42ec99a\n"), "{out}");
        assert!(out.contains("[Software\\\\Wine\\\\Fonts\\\\Replacements] 1\n\"Arial\"=\"Liberation Sans\"\n"));
        assert!(out.contains("[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Themes\\\\Personalize] 9\n\"AppsUseLightTheme\"=dword:00000001\n\"SystemUsesLightTheme\"=dword:00000001\n"), "{out}");
        assert!(out.contains("[Software\\\\Microsoft\\\\Windows\\\\CurrentVersion\\\\Explorer\\\\Accent] 9\n\"AccentPalette\"=hex:"), "{out}");
        // Written again with the same theme: no change.
        assert_eq!(set_in(&out, &t, 10), out);
        assert_eq!(out.matches("AccentColor\"=").count(), 1);
    }

    #[test]
    fn applied_to_a_prefix() {
        let dir = std::env::temp_dir().join(format!("transom-theme-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let t = Theme { light: false, accent: (0xa3, 0x18, 0x2f), high_contrast: false, text_size: 100, scale: 100 };
        // No user.reg yet (Wine hasn't made the prefix): nothing written.
        crate::prefix::set_user_values(&dir, &values(&t)).unwrap();
        assert!(!dir.join("user.reg").exists());
        fs::write(dir.join("user.reg"), "WINE REGISTRY Version 2\n").unwrap();
        crate::prefix::set_user_values(&dir, &values(&t)).unwrap();
        let text = fs::read_to_string(dir.join("user.reg")).unwrap();
        assert!(text.contains("\"AccentColor\"=dword:ff2f18a3"), "{text}");
        assert!(!dir.join("user.reg.transom-new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn high_contrast_and_text_size() {
        let t = Theme { light: true, accent: (0xff, 0x6b, 0x1a), high_contrast: true, text_size: 150, scale: 100 };
        let reg = set_in("WINE REGISTRY Version 2\n", &t, 1);
        assert!(reg.contains("\"Flags\"=\"127\"") && reg.contains("\"ThemeActive\"=\"0\""));
        // The colours are set apart (prefix::set_user_colours, its own test).
        assert!(high_contrast_colours(&t).is_some_and(|c| c.contains(&("Window".to_string(), "\"0 0 0\"".to_string()))));
        assert!(reg.contains("\"LogPixels\"=dword:00000090"));
        // Off again: the flag off, the visual style back on.
        let off = set_in(&reg, &Theme { high_contrast: false, text_size: 100, ..t }, 2);
        assert!(off.contains("\"Flags\"=\"126\"") && off.contains("\"ThemeActive\"=\"1\""));
        assert!(high_contrast_colours(&Theme { high_contrast: false, ..t }).is_none());
        assert!(off.contains("\"LogPixels\"=dword:00000060"));
    }

    #[test]
    fn the_screens_scale() {
        assert_eq!(main_scale("[HDMI-A-1]\nscale = 100%\nmain = no\n[eDP-1]\nscale = 150%\nmain = yes\n"), 150);
        assert_eq!(main_scale(""), 100);
        let dpi = |text_size, scale| {
            let t = Theme { light: false, accent: (1, 2, 3), high_contrast: false, text_size, scale };
            values(&t).iter().flat_map(|k| &k.1).find(|v| v.0 == "LogPixels").unwrap().1.clone()
        };
        assert_eq!([dpi(100, 100), dpi(100, 125), dpi(150, 200), dpi(225, 300), dpi(100, 50)], ["dword:00000060", "dword:00000078", "dword:00000120", "dword:000001e0", "dword:00000060"]);
    }

    #[test]
    fn theme_from_desktop_ini() {
        let dir = std::env::temp_dir().join(format!("transom-theme-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // No settings: Transom's own look, dark and Sienna.
        assert_eq!(Theme::of(&dir, 100), Theme { light: false, accent: transom_config::schemes::DEFAULT_ACCENT, high_contrast: false, text_size: 100, scale: 100 });
        fs::create_dir_all(dir.join("Settings")).unwrap();
        fs::write(dir.join("Settings/desktop.ini"), "[desktop]\ntheme = light\nscheme = navy\n").unwrap();
        assert_eq!(Theme::of(&dir, 100), Theme { light: true, accent: (0x2f, 0x6b, 0xff), high_contrast: false, text_size: 100, scale: 100 });
        fs::remove_dir_all(&dir).unwrap();
    }
}

//! The desktop's colour schemes (`scheme =` in the user's desktop.ini),
//! shared by the desktop programs (transom-ui) and the compositor (Alt+Tab,
//! prompts), so both show the same accent.

/// The colour schemes: (name, accent, the wallpaper's second glow).
/// Sienna is Transom's own look; the others change its colour.
pub const SCHEMES: &[(&str, &str, &str)] = &[
    ("sienna", "#ff6b1a", "#ff8a3d"),
    ("raspberry", "#e3256b", "#ff5c93"),
    ("mint", "#2ec99a", "#6fe3b8"),
    ("navy", "#2f6bff", "#0f2f8f"),
    ("lemon", "#f2c40c", "#ffe25a"),
    ("indigo", "#5b3fd6", "#8f7bff"),
    // Dark cherry (the maintainer's, 2026-11-23), on a deeper red glow.
    ("morello", "#a3182f", "#5e0b1c"),
];

/// Transom's own accent (Sienna's).
pub const DEFAULT_ACCENT: (u8, u8, u8) = (0xff, 0x6b, 0x1a);

/// `#rrggbb` as its three parts.
pub fn parse_hex(v: &str) -> Option<(u8, u8, u8)> {
    let h = v.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// The accent a desktop.ini's `[desktop]` section asks for: `accent =`
/// if set, else its `scheme =`'s, else Transom's own.
pub fn accent_of(desktop_ini: &str) -> (u8, u8, u8) {
    let mut accent = None;
    let mut scheme = None;
    let mut in_desktop = false;
    for line in desktop_ini.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_desktop = l.eq_ignore_ascii_case("[desktop]");
        } else if in_desktop {
            if let Some((k, v)) = l.split_once('=') {
                let (k, v) = (k.trim(), v.trim());
                if k.eq_ignore_ascii_case("accent") {
                    accent = parse_hex(v);
                } else if k.eq_ignore_ascii_case("scheme") {
                    scheme = SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(v)).and_then(|s| parse_hex(s.1));
                }
            }
        }
    }
    accent.or(scheme).unwrap_or(DEFAULT_ACCENT)
}

/// Whether a desktop.ini's `[desktop]` section asks for the dark theme
/// (`theme =`): dark unless it says light, Transom's own look being dark.
pub fn dark_of(desktop_ini: &str) -> bool {
    let mut in_desktop = false;
    for line in desktop_ini.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_desktop = l.eq_ignore_ascii_case("[desktop]");
        } else if in_desktop {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim().eq_ignore_ascii_case("theme") {
                    return !v.trim().eq_ignore_ascii_case("light");
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn dark_unless_light() {
        assert!(super::dark_of(""));
        assert!(super::dark_of("[desktop]
theme = dark
"));
        assert!(!super::dark_of("[desktop]
theme = Light
"));
        assert!(super::dark_of("[other]
theme = light
"));
    }

    #[test]
    fn accent_from_scheme_or_its_own() {
        assert_eq!(super::accent_of(""), super::DEFAULT_ACCENT);
        assert_eq!(super::accent_of("[desktop]\nscheme = Mint\n"), (0x2e, 0xc9, 0x9a));
        assert_eq!(super::accent_of("[desktop]\nscheme = mint\naccent = #102030\n"), (0x10, 0x20, 0x30));
        assert_eq!(super::accent_of("[other]\naccent = #102030\n"), super::DEFAULT_ACCENT);
    }
}

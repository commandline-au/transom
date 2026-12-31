//! Transom's own icons (the start button, File Explorer, Terminal, Notepad, Clock, Speakers,
//! Task Manager, Software, Photos, Scan, Home, This PC) in the colour
//! scheme's accent. The icon files are drawn in Sienna's orange; for
//! another accent their orange is swapped for it (and lighter and darker
//! shades of it where the icon has them). Category colours (the folder's yellow, Music's red) stay.

use crate::{Brand, Icons};
use slint::{Color, Image};

const SVGS: [(&str, &str); 15] = [
    ("home", include_str!("../ui/icons/home.svg")),
    ("pc", include_str!("../ui/icons/pc.svg")),
    ("notepad", include_str!("../ui/icons/notepad.svg")),
    ("calculator", include_str!("../ui/icons/calculator.svg")),
    ("clock", include_str!("../ui/icons/clock.svg")),
    ("speakers", include_str!("../ui/icons/speakers.svg")),
    ("terminal", include_str!("../ui/icons/terminal.svg")),
    ("explorer", include_str!("../ui/icons/explorer.svg")),
    ("taskmgr", include_str!("../ui/icons/taskmgr.svg")),
    ("software", include_str!("../ui/icons/software.svg")),
    ("photos", include_str!("../ui/icons/photos.svg")),
    ("scan", include_str!("../ui/icons/scan.svg")),
    ("script", include_str!("../ui/icons/script.svg")),
    ("picture", include_str!("../ui/icons/picture.svg")),
    ("logo", include_str!("../ui/icons/transom.svg")),
];

/// `c` moved towards `to` by `t` (0..1).
fn mix(c: Color, to: (u8, u8, u8), t: f32) -> String {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", m(c.red(), to.0), m(c.green(), to.1), m(c.blue(), to.2))
}

/// An icon's SVG with Sienna's oranges replaced by shades of `accent`.
pub fn recolour(svg: &str, accent: Color) -> String {
    let white = (255, 255, 255);
    let black = (0, 0, 0);
    svg.replace("#ff6b1a", &mix(accent, white, 0.0))
        .replace("#ff8a3d", &mix(accent, white, 0.2))
        .replace("#ff9a4d", &mix(accent, white, 0.3))
        .replace("#df4d00", &mix(accent, black, 0.15))
}

/// An SVG icon in the accent in force (as drawn for Sienna's).
pub fn themed(svg: &str) -> Option<Image> {
    let accent = transom_ui::desktop().accent;
    let svg = if accent == transom_ui::DEFAULT_ACCENT { svg.to_string() } else { recolour(svg, accent) };
    Image::load_from_svg_data(svg.as_bytes()).ok()
}

/// Sets the icons for the accent in force on a window's globals. Sienna's
/// accent keeps the files as drawn.
pub fn apply(icons: &Icons<'_>, brand: &Brand<'_>) {
    let accent = transom_ui::desktop().accent;
    for (name, svg) in SVGS {
        let img = if accent == transom_ui::DEFAULT_ACCENT {
            Image::load_from_svg_data(svg.as_bytes())
        } else {
            Image::load_from_svg_data(recolour(svg, accent).as_bytes())
        };
        let Ok(img) = img else { continue };
        match name {
            "home" => icons.set_home(img),
            "pc" => icons.set_pc(img),
            "notepad" => icons.set_notepad(img),
            "calculator" => icons.set_calculator(img),
            "clock" => icons.set_clock(img),
            "speakers" => icons.set_speakers(img),
            "terminal" => icons.set_terminal(img),
            "explorer" => icons.set_explorer(img),
            "taskmgr" => icons.set_taskmgr(img),
            "software" => icons.set_software(img),
            "photos" => icons.set_photos(img),
            "scan" => icons.set_scan(img),
            "script" => icons.set_script(img),
            "picture" => icons.set_picture(img),
            _ => brand.set_logo(img),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn oranges_become_the_accent() {
        let mint = slint::Color::from_rgb_u8(0x2e, 0xc9, 0x9a);
        let svg = super::recolour(r##"<a fill="#ff6b1a"/><b fill="#ff8a3d"/><c fill="#e8a317"/>"##, mint);
        assert_eq!(svg, r##"<a fill="#2ec99a"/><b fill="#58d4ae"/><c fill="#e8a317"/>"##);
        // Every icon's orange is one the recolouring knows.
        for (name, svg) in super::SVGS {
            let left = super::recolour(svg, mint);
            for o in ["#ff6b1a", "#ff8a3d", "#ff9a4d", "#df4d00"] {
                assert!(!left.contains(o), "{name} still has {o}");
            }
        }
    }
}

//! The user's desktop settings: `C:\Users\<name>\Settings\desktop.ini`
//! (`$HOME/Settings/desktop.ini`), section `[desktop]`.
//!
//! Every desktop program reads it at start and watches it, so switching to
//! dark mode in one place changes every open window at once.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Desktop {
    /// `theme = dark | light` (dark unless set)
    pub theme: Theme,
    /// `taskbar = centre | left`
    pub taskbar_left: bool,
    /// `accent = #rrggbb`
    pub accent: slint::Color,
    /// `pinned = id, id, ...`: the taskbar's pinned apps (desktop file names).
    pub pinned: Vec<String>,
    /// `start_pinned = id, ...`: the start menu's pinned apps.
    pub start_pinned: Vec<String>,
    /// `touchpad_tap = yes | no`: a tap clicks (yes unless set). The
    /// compositor applies the touchpad settings.
    pub touchpad_tap: bool,
    /// `touchpad_two_finger_tap = yes | no`: a two-finger tap right-clicks
    /// (yes unless set; no makes it a middle click).
    pub touchpad_two_finger_tap: bool,
    /// `touchpad_reverse_scroll = yes | no`: the page follows the fingers
    /// ("natural" scrolling; no unless set).
    pub touchpad_reverse_scroll: bool,
    /// `touchpad_off_with_mouse = yes | no`: the touchpad does nothing while
    /// a mouse is plugged in (no unless set).
    pub touchpad_off_with_mouse: bool,
    /// `pointer_speed = -100 ... 100`: mice and touchpads (0, the device's own,
    /// unless set).
    pub pointer_speed: i32,
    /// `scheme = sienna | raspberry | mint | navy | lemon | indigo | morello`: the colour scheme, which
    /// sets the accent and the wallpaper's glow (sienna unless set).
    pub scheme: String,
    /// `taskbar_clear = yes | no`: the taskbar lets the wallpaper show
    /// through (no unless set).
    pub taskbar_clear: bool,
    /// `wallpaper = PATH`: a picture (PNG or JPEG), or a folder of them shown
    /// in turn; empty for Transom's own drawn background.
    pub wallpaper: String,
    /// `wallpaper_minutes = N`: how long each picture of a folder shows (30).
    pub wallpaper_minutes: u32,
    /// `mail_web = https://...%s...`: a webmail page that opens mail: links
    /// (R13), %s the address; empty: an installed mail app opens them.
    pub mail_web: String,
    /// Calculator opens in Scientific (`calculator = scientific`), as last used.
    pub calculator_scientific: bool,
    /// Clipboard history (Windows+V) keeps what is copied
    /// (`clipboard_history = yes`); off until turned on, as on Windows.
    pub clipboard_history: bool,
    /// Night light (R15; the compositor does it): off, on, sunset or
    /// hours, and what it was before the quick settings tile turned it off.
    pub night_light: String,
    pub night_light_last: String,
    pub night_light_strength: u32,
    pub night_light_from: String,
    pub night_light_to: String,
}

/// The colour schemes: (name, accent, the wallpaper's second glow), shared
/// with the compositor.
pub use transom_config::schemes::SCHEMES;

/// A scheme's accent and second glow colour, by name.
pub fn scheme_colours(name: &str) -> Option<(slint::Color, slint::Color)> {
    SCHEMES.iter().find(|s| s.0.eq_ignore_ascii_case(name)).and_then(|s| Some((parse_colour(s.1)?, parse_colour(s.2)?)))
}

/// Transom's own look: dark "carbon" greys with a burnt-orange accent.
pub const DEFAULT_ACCENT: slint::Color = slint::Color::from_rgb_u8(0xff, 0x6b, 0x1a);
const DEFAULT_PINNED: &[&str] = &["transom-explorer", "transom-terminal"];
// Install Transom first: only on the live disc (elsewhere it isn't an app, so it
// isn't shown).
const DEFAULT_START_PINNED: &[&str] = &["transom-installer", "transom-explorer", "transom-terminal", "transom-notepad", "transom-taskmgr"];

impl Default for Desktop {
    fn default() -> Self {
        Desktop {
            theme: Theme::Dark,
            taskbar_left: false,
            accent: DEFAULT_ACCENT,
            pinned: DEFAULT_PINNED.iter().map(|s| s.to_string()).collect(),
            start_pinned: DEFAULT_START_PINNED.iter().map(|s| s.to_string()).collect(),
            touchpad_tap: true,
            touchpad_two_finger_tap: true,
            touchpad_reverse_scroll: false,
            touchpad_off_with_mouse: false,
            pointer_speed: 0,
            mail_web: String::new(),
            calculator_scientific: false,
            clipboard_history: false,
            night_light: "off".into(),
            night_light_last: String::new(),
            night_light_strength: 50,
            night_light_from: "21:00".into(),
            night_light_to: "07:00".into(),
            scheme: "sienna".into(),
            taskbar_clear: false,
            wallpaper: String::new(),
            wallpaper_minutes: 30,
        }
    }
}

thread_local! {
    /// The person's accessibility settings as last applied (R14).
    static ACCESS: RefCell<transom_config::access::Accessibility> = RefCell::new(transom_config::access::load());
    static CURRENT: RefCell<Desktop> = RefCell::new(load());
    static LISTENERS: RefCell<Vec<Rc<dyn Fn(&Desktop)>>> = const { RefCell::new(Vec::new()) };
}

pub fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join("Settings").join("desktop.ini")
}

/// The settings read from the file now (programs without windows, which
/// don't follow changes: the portal backend).
pub fn read_desktop() -> Desktop {
    load()
}

/// The settings as they are now.
pub fn desktop() -> Desktop {
    CURRENT.with(|c| c.borrow().clone())
}

/// Calls `f` whenever the settings change (in any program).
pub fn on_desktop_changed(f: impl Fn(&Desktop) + 'static) {
    LISTENERS.with(|l| l.borrow_mut().push(Rc::new(f)));
}

/// Changes one setting in `[desktop]`, keeping the rest of the file as it is.
/// Per-user settings need no authorisation (design 3.3).
pub fn set_desktop(key: &str, value: &str) -> Result<(), String> {
    let p = path();
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let new = transom_ini::edit::set(&text, "desktop", key, value)?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Written beside and renamed, so a program reading it never sees half a file.
    let tmp = p.with_extension("ini.new");
    std::fs::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))?;
    reload();
    Ok(())
}

fn load() -> Desktop {
    let mut d = Desktop::default();
    let p = path();
    let Ok(text) = std::fs::read_to_string(&p) else { return d };
    let Ok(doc) = transom_ini::Document::parse(&text, &p.to_string_lossy()) else { return d };
    let Some(s) = doc.section("desktop") else { return d };
    if let Some(v) = s.value("theme") {
        d.theme = if v.eq_ignore_ascii_case("light") { Theme::Light } else { Theme::Dark };
    }
    if let Some(v) = s.value("night_light") {
        d.night_light = v.trim().to_ascii_lowercase();
    }
    if let Some(v) = s.value("night_light_strength").and_then(|v| v.trim().parse().ok()) {
        d.night_light_strength = v;
    }
    if let Some(v) = s.value("night_light_from") {
        d.night_light_from = v.trim().to_string();
    }
    if let Some(v) = s.value("night_light_to") {
        d.night_light_to = v.trim().to_string();
    }
    if let Some(v) = s.value("night_light_last") {
        d.night_light_last = v.trim().to_ascii_lowercase();
    }
    if let Some(v) = s.value("clipboard_history") {
        d.clipboard_history = v.eq_ignore_ascii_case("yes");
    }
    if let Some(v) = s.value("calculator") {
        d.calculator_scientific = v.eq_ignore_ascii_case("scientific");
    }
    if let Some(v) = s.value("taskbar") {
        d.taskbar_left = v.eq_ignore_ascii_case("left");
    }
    if let Some(c) = s.value("accent").and_then(parse_colour) {
        d.accent = c;
    }
    if let Some(e) = s.get("pinned") {
        d.pinned = e.as_list();
    }
    if let Some(e) = s.get("start_pinned") {
        d.start_pinned = e.as_list();
    }
    if let Some(v) = s.value("touchpad_tap") {
        d.touchpad_tap = !v.eq_ignore_ascii_case("no");
    }
    if let Some(v) = s.value("touchpad_two_finger_tap") {
        d.touchpad_two_finger_tap = !v.eq_ignore_ascii_case("no");
    }
    if let Some(v) = s.value("touchpad_reverse_scroll") {
        d.touchpad_reverse_scroll = v.eq_ignore_ascii_case("yes");
    }
    if let Some(v) = s.value("touchpad_off_with_mouse") {
        d.touchpad_off_with_mouse = v.eq_ignore_ascii_case("yes");
    }
    if let Some(v) = s.value("mail_web") {
        d.mail_web = v.trim().to_string();
    }
    if let Some(v) = s.value("pointer_speed") {
        d.pointer_speed = v.trim().parse::<i32>().map(|n| n.clamp(-100, 100)).unwrap_or(0);
    }
    if let Some(v) = s.value("scheme") {
        if let Some((accent, _)) = scheme_colours(v) {
            d.scheme = v.to_ascii_lowercase();
            // The scheme's accent, unless an accent of its own is set too.
            if s.value("accent").is_none() {
                d.accent = accent;
            }
        }
    }
    if let Some(v) = s.value("taskbar_clear") {
        d.taskbar_clear = v.eq_ignore_ascii_case("yes");
    }
    if let Some(v) = s.value("wallpaper") {
        d.wallpaper = v.to_string();
    }
    if let Some(n) = s.value("wallpaper_minutes").and_then(|v| v.parse::<u32>().ok()) {
        d.wallpaper_minutes = n.clamp(1, 24 * 60);
    }
    d
}

fn parse_colour(v: &str) -> Option<slint::Color> {
    let h = v.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(slint::Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

/// Re-reads the file; tells Slint and the listeners if anything changed.
pub(crate) fn reload() {
    let new = load();
    // High contrast or text size changed (Settings, Accessibility, or Left
    // Alt+Left Shift+Print Screen): applied at once.
    let access = transom_config::access::load();
    let access_changed = ACCESS.with(|a| {
        let mut a = a.borrow_mut();
        let changed = *a != access;
        *a = access;
        changed
    });
    if access_changed {
        apply(&new);
    }
    let changed = CURRENT.with(|c| {
        let mut c = c.borrow_mut();
        if *c == new {
            false
        } else {
            *c = new.clone();
            true
        }
    });
    if changed {
        apply(&new);
        let ls: Vec<_> = LISTENERS.with(|l| l.borrow().clone());
        for l in ls {
            l(&new);
        }
    }
}

/// Passes the theme and accent colour to Slint's styles; with high
/// contrast (R14), dark with a bright yellow accent whatever the person's
/// theme, and the text size as the default font size.
pub(crate) fn apply(d: &Desktop) {
    let access = transom_config::access::load();
    let scheme = match d.theme {
        _ if access.high_contrast => i_slint_core::items::ColorScheme::Dark,
        Theme::Light => i_slint_core::items::ColorScheme::Light,
        Theme::Dark => i_slint_core::items::ColorScheme::Dark,
    };
    let accent = if access.high_contrast { slint::Color::from_rgb_u8(0xff, 0xff, 0x00) } else { d.accent };
    // Fluent's text is 14 px; bigger by the person's text size.
    let font = (access.text_size != 100).then(|| i_slint_core::lengths::LogicalLength::new(14.0 * access.text_size as f32 / 100.0));
    let _ = i_slint_core::with_global_context(
        || Err(slint::PlatformError::NoPlatform),
        |ctx| {
            ctx.set_color_scheme(scheme);
            ctx.set_accent_color(accent);
            ctx.set_platform_default_font_size(font);
        },
    );
}

/// Whether high contrast is on (R14), for windows that draw their own
/// colours (the desktop's taskbar and menus).
pub fn high_contrast() -> bool {
    ACCESS.with(|a| a.borrow().high_contrast)
}

/// An inotify watch on the settings folder. The file is replaced by rename,
/// so the folder is watched, not the file. Returns the inotify descriptor.
pub(crate) fn watch() -> Option<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let dir = path().parent()?.to_path_buf();
    let _ = std::fs::create_dir_all(&dir);
    let c = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).ok()?;
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return None;
        }
        let owned = std::os::fd::OwnedFd::from_raw_fd(fd);
        if libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_CREATE) < 0 {
            return None;
        }
        Some(owned)
    }
}

/// Empties the inotify queue after it woke the loop.
pub(crate) fn drain(fd: std::os::fd::BorrowedFd<'_>) {
    use std::os::fd::AsRawFd;
    let mut buf = [0u8; 4096];
    loop {
        let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

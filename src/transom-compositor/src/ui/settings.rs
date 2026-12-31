//! The user's light/dark choice (`$HOME/Settings/desktop.ini`, `[desktop]
//! theme`; dark unless set), the same file the desktop programs follow
//! (transom-ui).

use std::cell::Cell;
use std::path::PathBuf;

thread_local! {
    static DARK: Cell<bool> = const { Cell::new(true) };
    static ACCENT_NOW: Cell<(u8, u8, u8)> = const { Cell::new(transom_config::schemes::DEFAULT_ACCENT) };
}

fn path() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join("Settings").join("desktop.ini")
}

/// The accent the user's colour scheme sets (`scheme =`, `accent =`; the
/// same as the desktop programs'), for the switcher's and prompts'
/// highlights.
fn read_accent() -> (u8, u8, u8) {
    transom_config::schemes::accent_of(&std::fs::read_to_string(path()).unwrap_or_default())
}

/// Dark unless the user chose light: Transom's default look is dark.
fn read_dark() -> bool {
    std::fs::read_to_string(path()).map_or(true, |t| transom_config::schemes::dark_of(&t))
}

/// The touchpad settings (`[desktop]`): tapping clicks (`touchpad_tap`, yes
/// unless set), the page follows the fingers (`touchpad_reverse_scroll`,
/// no unless set), the touchpad is off while a mouse is plugged in
/// (`touchpad_off_with_mouse`, no unless set), a two-finger tap
/// right-clicks (`touchpad_two_finger_tap`, yes unless set; no makes it a
/// middle click, and three fingers right-click: libinput can't switch it
/// off alone).
#[derive(Clone, Copy)]
pub struct Touchpad {
    pub tap: bool,
    pub two_finger_right: bool,
    pub reverse: bool,
    pub off_with_mouse: bool,
    /// `pointer_speed`: -100 (slowest) to 100, 0 the device's own; for mice
    /// and touchpads alike, as Windows' pointer speed.
    pub speed: i32,
}

pub fn touchpad() -> Touchpad {
    let mut tap = true;
    let mut two_finger_right = true;
    let mut reverse = false;
    let mut off_with_mouse = false;
    let mut speed = 0;
    let Ok(text) = std::fs::read_to_string(path()) else { return Touchpad { tap, two_finger_right, reverse, off_with_mouse, speed } };
    let mut in_desktop = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_desktop = l.eq_ignore_ascii_case("[desktop]");
        } else if in_desktop {
            if let Some((k, v)) = l.split_once('=') {
                let (k, v) = (k.trim(), v.trim());
                if k.eq_ignore_ascii_case("touchpad_tap") {
                    tap = !v.eq_ignore_ascii_case("no");
                } else if k.eq_ignore_ascii_case("touchpad_two_finger_tap") {
                    two_finger_right = !v.eq_ignore_ascii_case("no");
                } else if k.eq_ignore_ascii_case("touchpad_reverse_scroll") {
                    reverse = v.eq_ignore_ascii_case("yes");
                } else if k.eq_ignore_ascii_case("touchpad_off_with_mouse") {
                    off_with_mouse = v.eq_ignore_ascii_case("yes");
                } else if k.eq_ignore_ascii_case("pointer_speed") {
                    speed = v.parse::<i32>().map(|n| n.clamp(-100, 100)).unwrap_or(0);
                }
            }
        }
    }
    Touchpad { tap, two_finger_right, reverse, off_with_mouse, speed }
}

pub fn dark() -> bool {
    DARK.with(|d| d.get())
}

/// Re-reads the file; true if the theme or the accent changed.
pub fn reload() -> bool {
    let new = read_dark();
    let accent = read_accent();
    let changed = DARK.with(|d| d.replace(new)) != new;
    let recoloured = ACCENT_NOW.with(|a| a.replace(accent)) != accent;
    if changed || recoloured {
        apply();
    }
    changed || recoloured
}

pub fn apply() {
    let d = read_dark();
    DARK.with(|c| c.set(d));
    let (r, g, b) = read_accent();
    ACCENT_NOW.with(|a| a.set((r, g, b)));
    let scheme = if d { i_slint_core::items::ColorScheme::Dark } else { i_slint_core::items::ColorScheme::Light };
    let _ = i_slint_core::with_global_context(|| Err(slint::PlatformError::NoPlatform), |ctx| {
        ctx.set_color_scheme(scheme);
        ctx.set_accent_color(slint::Color::from_rgb_u8(r, g, b));
    });
}

/// An inotify watch on the settings folder (the file is replaced by rename).
pub fn watch() -> Option<std::os::fd::OwnedFd> {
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

pub fn drain(fd: std::os::fd::BorrowedFd<'_>) {
    use std::os::fd::AsRawFd;
    let mut buf = [0u8; 4096];
    while unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
}

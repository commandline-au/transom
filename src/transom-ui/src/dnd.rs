//! Files dragged between windows and programs (Wayland drag and drop, R12):
//! a program starts a drag of files out of its window (File Explorer, when
//! a drag inside it leaves the window), and hears of files dragged over its
//! windows, from itself or another program, as `text/uri-list`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// What a drop would do (or did) where the pointer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAction {
    None,
    Copy,
    Move,
}

/// Files dragged over one of this program's windows.
pub enum FileDrag<'a> {
    /// Over a window, at (x, y) in its logical pixels. `paths` is empty
    /// until the list has been read from the program dragging (another
    /// event follows then).
    Over { window: &'a slint::Window, paths: &'a [PathBuf], x: f32, y: f32 },
    /// Gone from the window (or the drag ended elsewhere).
    Left { window: &'a slint::Window },
    /// Dropped: the program does the work; the answer tells the program
    /// that dragged what was done.
    Dropped { window: &'a slint::Window, paths: &'a [PathBuf], x: f32, y: f32 },
    /// A drag this program started has ended (dropped somewhere, or not).
    Ended,
}

type Handler = Box<dyn Fn(FileDrag) -> DropAction>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    /// A drag asked for by the program, started at the next loop turn.
    pub(crate) static OUT_REQUEST: RefCell<Option<(std::rc::Rc<crate::window::WaylandWindow>, Vec<PathBuf>)>> = const { RefCell::new(None) };
}

/// Hears of files dragged over this program's windows, and of the end of a
/// drag it started. The answer to `Over` and `Dropped` says what a drop
/// there does; `None` refuses it.
pub fn on_file_drag(f: impl Fn(FileDrag) -> DropAction + 'static) {
    HANDLER.with(|h| *h.borrow_mut() = Some(Box::new(f)));
}

pub(crate) fn tell(ev: FileDrag) -> DropAction {
    HANDLER.with(|h| h.borrow().as_ref().map_or(DropAction::None, |f| f(ev)))
}

/// Starts dragging files out of a window. Call it while the mouse button
/// that began the drag is still held (from a pointer move); the drag then
/// belongs to the compositor until the button is let go.
pub fn start_file_drag(window: &slint::Window, paths: Vec<PathBuf>) {
    if let Some(w) = crate::window::of(window) {
        OUT_REQUEST.with(|r| *r.borrow_mut() = Some((w, paths)));
    }
}

/// `file://` addresses, one per line (RFC 2483's text/uri-list), each byte
/// outside the unreserved set percent-encoded.
pub fn uri_list(paths: &[PathBuf]) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::new();
    for p in paths {
        s.push_str("file://");
        for &b in p.as_os_str().as_bytes() {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                s.push(b as char);
            } else {
                s.push_str(&format!("%{b:02X}"));
            }
        }
        s.push_str("\r\n");
    }
    s
}

/// The local paths of a text/uri-list (comments, other schemes and other
/// hosts' files left out).
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut v = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some(rest) = line.strip_prefix("file://") else { continue };
        let path = match rest.find('/') {
            Some(0) => rest,
            Some(i) if &rest[..i] == "localhost" => &rest[i..],
            _ => continue,
        };
        let b = path.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(x) = u8::from_str_radix(&path[i + 1..i + 3], 16) {
                    out.push(x);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        let p = PathBuf::from(std::ffi::OsString::from_vec(out));
        if p.is_absolute() && Path::new(&p).components().all(|c| !matches!(c, std::path::Component::ParentDir)) {
            v.push(p);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_lists() {
        let paths = vec![PathBuf::from("/home/live/Documents/a b%.txt"), PathBuf::from("/volumes/D/Café")];
        let text = uri_list(&paths);
        assert_eq!(text, "file:///home/live/Documents/a%20b%25.txt\r\nfile:///volumes/D/Caf%C3%A9\r\n");
        assert_eq!(parse_uri_list(&text), paths);
        assert_eq!(parse_uri_list("# comment\nfile://localhost/tmp/x\nhttp://example.org/\nfile://otherhost/y\nfile:///a/../b\nfile:///ends%2"), vec![PathBuf::from("/tmp/x"), PathBuf::from("/ends%2")]);
    }
}

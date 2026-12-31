//! The markup window: `transom-screenshot edit FILE` (screenshot/,
//! docs/screen-sharing.md). Draws marks on a snip, then Copy (the
//! clipboard, through `transom-screenshot clip`) or Save (Pictures\
//! Screenshots, a "Screenshot <date> <time>.png" name; the snip's own file
//! when it was saved there, so a redacted copy replaces the original after
//! the dialog asks).
//!
//! Keys: Ctrl+Z undo, Ctrl+Y or Ctrl+Shift+Z redo, Ctrl+C copy, Ctrl+S
//! save, 1 to 7 the tools (7 the pen, R16), Esc closes (as Windows'
//! Snipping Tool).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::filedialog::{self, Filter};
use crate::screenshot::markup::{self, Doc, Mark, Tool};
use crate::MarkupWindow;

const COLOURS: [[u8; 3]; 5] = [[0xe8, 0x11, 0x23], [0xff, 0xd4, 0x00], [0x00, 0x78, 0xd4], [0, 0, 0], [255, 255, 255]];

struct State {
    path: PathBuf,
    /// Opened from Photos' Mark up (R16): saving starts beside the picture.
    picture: bool,
    doc: Doc,
    /// The mark being drawn.
    drawing: Option<Mark>,
    /// Where the press was (picture pixels).
    start: (f32, f32),
}

fn to_slint(img: &image::RgbaImage) -> Image {
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(img.as_raw(), img.width(), img.height());
    Image::from_rgba8(buf)
}

/// The marks' line width for a picture of this size (about 0.4% of the
/// longer side, at least 3 pixels).
fn line_width(img: &image::RgbaImage) -> f32 {
    (img.width().max(img.height()) as f32 * 0.004).max(3.0)
}

fn show(w: &MarkupWindow, st: &State) {
    let img = st.doc.render_with(st.drawing.as_ref());
    w.set_picture(to_slint(&img));
    w.set_picture_width(img.width() as i32);
    w.set_picture_height(img.height() as i32);
    w.set_can_undo(st.doc.can_undo());
    w.set_can_redo(st.doc.can_redo());
}

fn status(w: &MarkupWindow, st: &State, done: &str) {
    let mut s = done.to_string();
    if st.doc.has_redaction() {
        if !s.is_empty() {
            s.push_str(" · ");
        }
        s.push_str("Redacted areas are replaced in what you copy or save; the snip as taken stays in its file until you save over it.");
    }
    w.set_status(s.into());
}

pub fn run(path: PathBuf, picture: bool) -> Result<(), String> {
    let base = image::open(&path).map_err(|e| format!("{}: {e}", path.display()))?.to_rgba8();
    let w = MarkupWindow::new().map_err(|e| e.to_string())?;
    w.set_heading(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into());
    let st = Rc::new(RefCell::new(State { path, picture, doc: Doc::new(base), drawing: None, start: (0.0, 0.0) }));
    show(&w, &st.borrow());

    w.on_press({
        let (ww, st) = (w.as_weak(), st.clone());
        move |x, y| {
            let w = ww.unwrap();
            let mut s = st.borrow_mut();
            s.start = (x, y);
            let c = COLOURS[w.get_colour().clamp(0, 4) as usize];
            let lw = line_width(&s.doc.base);
            s.drawing = match Tool::from_index(w.get_tool()) {
                Tool::Arrow => Some(Mark::Arrow { from: (x, y), to: (x, y), color: c, width: lw }),
                Tool::Rectangle => Some(Mark::Rectangle { a: (x, y), b: (x, y), color: c, width: lw }),
                Tool::Highlighter => Some(Mark::Highlight { points: vec![(x, y)], color: c, width: lw * 5.0 }),
                Tool::Pen => Some(Mark::Pen { points: vec![(x, y)], color: c, width: lw }),
                Tool::Blur => Some(Mark::Blur { a: (x as i32, y as i32), b: (x as i32, y as i32) }),
                Tool::BlackOut => Some(Mark::BlackOut { a: (x as i32, y as i32), b: (x as i32, y as i32) }),
                Tool::Text => {
                    w.set_type_x(x);
                    w.set_type_y(y);
                    w.set_typed("".into());
                    w.set_typing(true);
                    None
                }
            };
        }
    });
    w.on_drag({
        let (ww, st) = (w.as_weak(), st.clone());
        move |x, y| {
            let w = ww.unwrap();
            let mut s = st.borrow_mut();
            match s.drawing.as_mut() {
                Some(Mark::Arrow { to, .. }) => *to = (x, y),
                Some(Mark::Rectangle { b, .. }) => *b = (x, y),
                Some(Mark::Highlight { points, .. }) | Some(Mark::Pen { points, .. }) => points.push((x, y)),
                Some(Mark::Blur { b, .. }) | Some(Mark::BlackOut { b, .. }) => *b = (x as i32, y as i32),
                _ => return,
            }
            show(&w, &s);
        }
    });
    w.on_release({
        let (ww, st) = (w.as_weak(), st.clone());
        move |x, y| {
            let w = ww.unwrap();
            let mut s = st.borrow_mut();
            let Some(m) = s.drawing.take() else { return };
            let moved = (x - s.start.0).abs() + (y - s.start.1).abs() >= 3.0;
            // A click without a drag adds nothing (but a highlighter or pen dot).
            if moved || matches!(m, Mark::Highlight { .. } | Mark::Pen { .. }) {
                s.doc.add(m);
            }
            show(&w, &s);
            status(&w, &s, "");
        }
    });
    w.on_text_done({
        let (ww, st) = (w.as_weak(), st.clone());
        move |t| {
            let w = ww.unwrap();
            w.set_typing(false);
            if t.trim().is_empty() {
                return;
            }
            let mut s = st.borrow_mut();
            let c = COLOURS[w.get_colour().clamp(0, 4) as usize];
            let size = (line_width(&s.doc.base) * 7.0).max(18.0);
            s.doc.add(Mark::Text { at: (w.get_type_x(), w.get_type_y()), text: t.to_string(), color: c, size });
            show(&w, &s);
        }
    });
    w.on_undo({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let mut s = st.borrow_mut();
            s.doc.undo();
            show(&w, &s);
            status(&w, &s, "");
        }
    });
    w.on_redo({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let mut s = st.borrow_mut();
            s.doc.redo();
            show(&w, &s);
            status(&w, &s, "");
        }
    });
    w.on_copy({
        let (ww, st) = (w.as_weak(), st.clone());
        move || copy(&ww.unwrap(), &st.borrow())
    });
    w.on_save({
        let (ww, st) = (w.as_weak(), st.clone());
        move || save(&ww.unwrap(), &st)
    });
    w.on_key({
        let (ww, st) = (w.as_weak(), st.clone());
        move |text, ctrl, shift| {
            let w = ww.unwrap();
            let t = text.as_str();
            match (ctrl, t.to_ascii_lowercase().as_str()) {
                (true, "z") if shift => w.invoke_redo(),
                (true, "z") => w.invoke_undo(),
                (true, "y") => w.invoke_redo(),
                (true, "c") => copy(&w, &st.borrow()),
                (true, "s") => save(&w, &st),
                (false, d) if d.len() == 1 && ("1"..="7").contains(&d) => w.set_tool(d.parse::<i32>().unwrap() - 1),
                (false, "\u{1b}") => {
                    let _ = w.hide();
                }
                _ => return false,
            }
            true
        }
    });
    w.run().map_err(|e| e.to_string())
}

fn copy(w: &MarkupWindow, st: &State) {
    let done = match markup::png(&st.doc.render()).and_then(|png| crate::screenshot::copy_png(&png)) {
        Ok(()) => "Copied to the clipboard.",
        Err(e) => {
            eprintln!("transom-screenshot: copy: {e}");
            "Couldn't copy."
        }
    };
    status(w, st, done);
}

/// The Save dialog's starting name: the snip's own file when it is in
/// Pictures\Screenshots (saving replaces it, after the dialog asks), else
/// a new "Screenshot <date> <time>.png".
pub fn save_name(path: &Path, screenshots: &Path) -> String {
    if path.parent() == Some(screenshots) {
        if let Some(n) = path.file_name() {
            return n.to_string_lossy().into_owned();
        }
    }
    crate::screencast::formats::screenshot_path(screenshots).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Screenshot.png".into())
}

/// The Save dialog's start for a picture from Photos (R16): its own folder
/// and name, when it is a PNG (saving replaces it, after the dialog asks);
/// otherwise a PNG of the same name beside it, the original kept.
pub fn picture_save_name(path: &Path) -> String {
    let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Picture".into());
    format!("{stem}.png")
}

fn save(w: &MarkupWindow, st: &Rc<RefCell<State>>) {
    let (dir, name) = {
        let s = st.borrow();
        match (s.picture, s.path.parent()) {
            (true, Some(d)) => (d.to_path_buf(), picture_save_name(&s.path)),
            _ => {
                let dir = crate::screencast::formats::screenshots_dir();
                let name = save_name(&s.path, &dir);
                (dir, name)
            }
        }
    };
    let opts = filedialog::Options { saving: true, start: Some(dir), file_name: name, filters: vec![Filter { label: "PNG", exts: &["png"] }], folder: false };
    let (ww, st) = (w.as_weak(), st.clone());
    let _ = filedialog::show(opts, move |chosen| {
        let (Some(dest), Some(w)) = (chosen, ww.upgrade()) else { return };
        let s = st.borrow();
        let done = match markup::png(&s.doc.render()).and_then(|png| std::fs::write(&dest, png).map_err(|e| e.to_string())) {
            Ok(()) => {
                // For Photos, which shows the saved picture once this closes.
                use std::io::Write;
                println!("saved {}", dest.display());
                let _ = std::io::stdout().flush();
                format!("Saved {}.", dest.display())
            }
            Err(e) => format!("Couldn't save: {e}"),
        };
        status(&w, &s, &done);
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn save_replaces_the_snip_in_screenshots() {
        let d = Path::new("/home/u/Pictures/Screenshots");
        assert_eq!(super::save_name(&d.join("Screenshot 2026-12-02 143015.png"), d), "Screenshot 2026-12-02 143015.png");
        assert_eq!(super::picture_save_name(Path::new("/home/u/Pictures/Holiday.jpg")), "Holiday.png");
        assert_eq!(super::picture_save_name(Path::new("/home/u/Pictures/map.png")), "map.png");
        let other = super::save_name(Path::new("/tmp/x.png"), Path::new("/nonexistent-dir"));
        assert!(other.starts_with("Screenshot ") && other.ends_with(".png"), "{other}");
    }
}

//! Photos: Transom's picture viewer (`transom-photos [file]`), as Windows'
//! Photos. Shows PNG, JPEG (turned the way its camera's orientation tag
//! says), GIF (animated ones play), BMP and WebP; goes through the other
//! pictures of the folder; and does light editing: rotate, flip, crop,
//! resize, saved as a copy (or over the original, after asking). Not an
//! image editor: painting, layers and filters are left to apps such as
//! Pinta (docs/desktop.md).

use crate::filedialog::{self, Filter};
use crate::PhotosWindow;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat};
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use transom_config::drives;

/// The kinds of picture Photos opens (and goes through in a folder).
pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp"];

enum Ask {
    /// Changes not saved: then go to this picture (None: close).
    Unsaved(Option<PathBuf>),
    /// Save over the original.
    Overwrite,
    /// The JPEG quality for a copy being saved there.
    Quality(PathBuf),
    Delete,
    Info,
}

struct State {
    path: Option<PathBuf>,
    /// The picture as edited so far (the first frame of an animation).
    picture: Option<DynamicImage>,
    /// An animated GIF's frames and their delays (not edited: an edit
    /// keeps the first frame).
    frames: Vec<(Image, Duration)>,
    frame: usize,
    modified: bool,
    ask: Option<Ask>,
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let w = PhotosWindow::new().map_err(|e| e.to_string())?;
    let st = Rc::new(RefCell::new(State { path: None, picture: None, frames: Vec::new(), frame: 0, modified: false, ask: None }));
    let timer = Rc::new(slint::Timer::default());
    if let Some(arg) = args.iter().find(|a| !a.starts_with('-')) {
        let path = drives::from_windows(arg, &drives::list()).unwrap_or_else(|| PathBuf::from(arg));
        open(&w, &st, &timer, &path);
    }

    w.on_previous({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move || step(&ww.unwrap(), &st, &t, -1)
    });
    w.on_next({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move || step(&ww.unwrap(), &st, &t, 1)
    });
    w.on_rotate({
        let (ww, st) = (w.as_weak(), st.clone());
        move |d| edit(&ww.unwrap(), &st, |p| if d > 0 { p.rotate90() } else { p.rotate270() })
    });
    w.on_flip({
        let (ww, st) = (w.as_weak(), st.clone());
        move |h| edit(&ww.unwrap(), &st, |p| if h { p.fliph() } else { p.flipv() })
    });
    w.on_crop_start({
        let ww = w.as_weak();
        move || {
            let w = ww.unwrap();
            if w.get_cropping() {
                return w.set_cropping(false);
            }
            w.set_crop_x(0.1);
            w.set_crop_y(0.1);
            w.set_crop_w(0.8);
            w.set_crop_h(0.8);
            w.set_crop_ratio(0);
            w.set_zoom(0.0);
            w.set_cropping(true);
        }
    });
    w.on_crop_ratio_changed({
        let ww = w.as_weak();
        move |r| keep_ratio(&ww.unwrap(), r)
    });
    w.on_crop_apply({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let (x, y, cw, ch) = (w.get_crop_x() as f64, w.get_crop_y() as f64, w.get_crop_w() as f64, w.get_crop_h() as f64);
            w.set_cropping(false);
            edit(&w, &st, |p| {
                let (pw, ph) = (p.width() as f64, p.height() as f64);
                let (l, t) = ((x * pw).round() as u32, (y * ph).round() as u32);
                let (wd, ht) = (((cw * pw).round() as u32).max(1).min(p.width() - l.min(p.width() - 1)), ((ch * ph).round() as u32).max(1).min(p.height() - t.min(p.height() - 1)));
                p.crop_imm(l, t, wd, ht)
            });
        }
    });
    w.on_resize_start({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            if let Some(p) = &st.borrow().picture {
                w.set_resize_w(p.width().to_string().into());
                w.set_resize_h(p.height().to_string().into());
                w.set_resizing(true);
            }
        }
    });
    // With the proportions kept, typing one size fills in the other.
    w.on_resize_width_typed({
        let (ww, st) = (w.as_weak(), st.clone());
        move |t| {
            let w = ww.unwrap();
            let Some(p) = st.borrow().picture.clone() else { return };
            if w.get_keep_ratio() {
                if let Some(n) = size_typed(&t, p.width()) {
                    w.set_resize_h(((n as f64 * p.height() as f64 / p.width() as f64).round().max(1.0) as u32).to_string().into());
                }
            }
        }
    });
    w.on_resize_height_typed({
        let (ww, st) = (w.as_weak(), st.clone());
        move |t| {
            let w = ww.unwrap();
            let Some(p) = st.borrow().picture.clone() else { return };
            if w.get_keep_ratio() {
                if let Some(n) = size_typed(&t, p.height()) {
                    w.set_resize_w(((n as f64 * p.width() as f64 / p.height() as f64).round().max(1.0) as u32).to_string().into());
                }
            }
        }
    });
    w.on_resize_apply({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let Some(p) = st.borrow().picture.clone() else { return };
            let (Some(nw), Some(nh)) = (size_typed(&w.get_resize_w(), p.width()), size_typed(&w.get_resize_h(), p.height())) else {
                return message(&w, &st, "Resize", "Give the width and height in pixels (or as a percentage, such as 50%), up to 20000.");
            };
            w.set_resizing(false);
            edit(&w, &st, |p| p.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3));
        }
    });
    w.on_save({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            if st.borrow().modified {
                ask(&w, &st, "Save over the original?", "The original picture is replaced by the edited one. Save a copy keeps both.", &["Replace", "Cancel"], Ask::Overwrite);
            }
        }
    });
    w.on_save_copy({
        let (ww, st) = (w.as_weak(), st.clone());
        move || save_copy(&ww.unwrap(), &st)
    });
    w.on_delete({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let name = st.borrow().path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ask(&w, &st, "Delete this picture?", &format!("'{name}' goes to the Recycle Bin."), &["Delete", "Cancel"], Ask::Delete);
        }
    });
    w.on_mark_up({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move || {
            let w = ww.unwrap();
            let (path, modified) = { let s = st.borrow(); (s.path.clone(), s.modified) };
            if modified {
                return message(&w, &st, "Mark up", "Save the picture first (or save a copy and mark that up).");
            }
            if let Some(p) = path {
                mark_up(&w, &st, &t, p);
            }
        }
    });
    w.on_set_background({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            let (path, modified) = { let s = st.borrow(); (s.path.clone(), s.modified) };
            if modified {
                return message(&w, &st, "Set as background", "Save the picture first (or save a copy and use that).");
            }
            if let Some(p) = path {
                if let Err(e) = transom_ui::set_desktop("wallpaper", &p.to_string_lossy()) {
                    message(&w, &st, "Set as background", &e);
                }
            }
        }
    });
    w.on_open_file({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move || {
            let start = st.borrow().path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).or_else(|| Some(crate::fsview::home().join("Pictures")));
            let opts = filedialog::Options { saving: false, start, file_name: String::new(), filters: vec![Filter { label: "Pictures", exts: EXTENSIONS }], folder: false };
            let (ww, st, t) = (ww.clone(), st.clone(), t.clone());
            let _ = filedialog::show(opts, move |chosen| {
                if let (Some(p), Some(w)) = (chosen, ww.upgrade()) {
                    go(&w, &st, &t, p);
                }
            });
        }
    });
    w.on_toggle_full_screen({
        let ww = w.as_weak();
        move || {
            let w = ww.unwrap();
            let on = !w.get_showing_full();
            w.set_showing_full(on);
            w.window().set_fullscreen(on);
        }
    });
    w.on_dialog_answer({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move |i| answer(&ww.unwrap(), &st, &t, i as usize)
    });
    w.on_key({
        let (ww, st, t) = (w.as_weak(), st.clone(), timer.clone());
        move |text, ctrl, shift| key(&ww.unwrap(), &st, &t, &text, ctrl, shift)
    });
    w.window().on_close_requested({
        let (ww, st) = (w.as_weak(), st.clone());
        move || {
            let w = ww.unwrap();
            if st.borrow().modified {
                ask(&w, &st, "Save the changes?", "The picture was edited and not saved.", &["Save a copy", "Don't save", "Cancel"], Ask::Unsaved(None));
                return slint::CloseRequestResponse::KeepWindowShown;
            }
            slint::CloseRequestResponse::HideWindow
        }
    });
    w.run().map_err(|e| e.to_string())
}

/// "640" pixels, or "50%" of `of`.
fn size_typed(t: &str, of: u32) -> Option<u32> {
    let t = t.trim();
    let n = match t.strip_suffix('%') {
        Some(p) => (p.trim().parse::<f64>().ok()? * of as f64 / 100.0).round() as i64,
        None => t.parse::<i64>().ok()?,
    };
    (1..=20000).contains(&n).then_some(n as u32)
}

/// The crop box keeps the chosen ratio (1:1, 4:3, 16:9) in the picture's
/// pixels, by its height.
fn keep_ratio(w: &PhotosWindow, r: i32) {
    let ratio = match r {
        1 => 1.0,
        2 => 4.0 / 3.0,
        3 => 16.0 / 9.0,
        _ => return,
    };
    let (pw, ph) = (w.get_picture_width().max(1) as f32, w.get_picture_height().max(1) as f32);
    let mut cw = w.get_crop_w();
    let mut ch = cw * pw / ratio / ph;
    if w.get_crop_y() + ch > 1.0 {
        ch = 1.0 - w.get_crop_y();
        cw = ch * ph * ratio / pw;
    }
    w.set_crop_w(cw);
    w.set_crop_h(ch);
}

pub(crate) fn is_picture(p: &Path) -> bool {
    p.extension().is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The pictures of the folder, in name order (as File Explorer shows them).
fn siblings(p: &Path) -> Vec<PathBuf> {
    let Some(dir) = p.parent() else { return Vec::new() };
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|q| is_picture(q)).collect()).unwrap_or_default();
    v.sort_by(|a, b| crate::fsview::natural_cmp(&a.file_name().unwrap_or_default().to_string_lossy(), &b.file_name().unwrap_or_default().to_string_lossy()));
    v
}

fn step(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, d: i32) {
    let Some(cur) = st.borrow().path.clone() else { return };
    let all = siblings(&cur);
    if all.is_empty() {
        return;
    }
    let i = all.iter().position(|p| *p == cur).unwrap_or(0) as i32;
    let n = all.len() as i32;
    let j = ((i + d) % n + n) % n;
    go(w, st, t, all[j as usize].clone());
}

/// Goes to another picture, asking first about unsaved changes.
fn go(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, p: PathBuf) {
    if st.borrow().modified {
        return ask(w, st, "Save the changes?", "The picture was edited and not saved.", &["Save a copy", "Don't save", "Cancel"], Ask::Unsaved(Some(p)));
    }
    open(w, st, t, &p);
}

fn to_slint(p: &DynamicImage) -> Image {
    let rgba = p.to_rgba8();
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
    Image::from_rgba8(buf)
}

/// Reads a picture: JPEGs turned by their orientation tag; a GIF's frames.
fn read(path: &Path) -> Result<(DynamicImage, Vec<(Image, Duration)>), String> {
    let format = ImageFormat::from_path(path).map_err(|e| e.to_string())?;
    if format == ImageFormat::Gif {
        let f = std::io::BufReader::new(std::fs::File::open(path).map_err(|e| e.to_string())?);
        // Frame by frame, up to about 256 MB of them: a long animation
        // shows as far as that goes (each frame is a whole picture).
        const BUDGET: usize = 256 * 1024 * 1024;
        let mut first: Option<DynamicImage> = None;
        let mut list = Vec::new();
        let mut used = 0usize;
        for fr in image::codecs::gif::GifDecoder::new(f).map_err(|e| e.to_string())?.into_frames() {
            let fr = fr.map_err(|e| e.to_string())?;
            let (n, d) = fr.delay().numer_denom_ms();
            let ms = if d == 0 { 100 } else { (n / d).max(20) };
            let buf = fr.into_buffer();
            used += buf.as_raw().len();
            if used > BUDGET && !list.is_empty() {
                break;
            }
            let px = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(buf.as_raw(), buf.width(), buf.height());
            list.push((Image::from_rgba8(px), Duration::from_millis(ms as u64)));
            if first.is_none() {
                first = Some(DynamicImage::ImageRgba8(buf));
            }
        }
        if list.len() > 1 {
            if let Some(first) = first {
                return Ok((first, list));
            }
        }
    }
    let reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    Ok((img, Vec::new()))
}

/// Mark up (R16, no Paint program: the maintainer, 2026-12-15): the
/// screenshot tool's markup window on this picture (arrows, a pen, text,
/// redaction ...), saved beside it; when it closes, Photos shows what it
/// saved last.
fn mark_up(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, path: PathBuf) {
    let child = std::process::Command::new("transom-screenshot")
        .arg("edit")
        .arg(&path)
        .arg("--picture")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return message(w, st, "Mark up", &format!("The markup window didn't start: {e}")),
    };
    let (ww, st, t) = (w.as_weak(), st.clone(), t.clone());
    let out = child.stdout.take();
    let (tx, rx) = async_channel::bounded::<Option<PathBuf>>(1);
    std::thread::spawn(move || {
        use std::io::BufRead;
        let last = out.and_then(|o| std::io::BufReader::new(o).lines().map_while(Result::ok).filter_map(|l| l.strip_prefix("saved ").map(PathBuf::from)).last());
        let _ = child.wait();
        let _ = tx.send_blocking(last);
    });
    let _ = slint::spawn_local(async move {
        if let (Ok(Some(p)), Some(w)) = (rx.recv().await, ww.upgrade()) {
            open(&w, &st, &t, &p);
        }
    });
}

fn open(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, path: &Path) {
    t.stop();
    match read(path) {
        Ok((img, frames)) => {
            {
                let mut s = st.borrow_mut();
                s.path = Some(path.to_path_buf());
                s.picture = Some(img);
                s.frames = frames;
                s.frame = 0;
                s.modified = false;
            }
            w.set_zoom(0.0);
            w.set_cropping(false);
            show(w, st);
            animate(w, st, t);
        }
        Err(e) => {
            st.borrow_mut().path = Some(path.to_path_buf());
            message(w, st, "Photos can't open this picture", &format!("{}: {e}", path.display()));
        }
    }
}

/// Plays an animated GIF (until it is edited or another picture opens).
fn animate(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>) {
    let delay = st.borrow().frames.first().map(|f| f.1);
    let Some(delay) = delay else { return };
    let (ww, st2, t2) = (w.as_weak(), st.clone(), t.clone());
    t.start(slint::TimerMode::SingleShot, delay, move || {
        if let Some(w) = ww.upgrade() {
            animate_from(&w, &st2, &t2);
        }
    });
}

fn animate_from(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>) {
    let next = {
        let mut s = st.borrow_mut();
        if s.frames.is_empty() || s.modified {
            return;
        }
        s.frame = (s.frame + 1) % s.frames.len();
        s.frames[s.frame].clone()
    };
    w.set_picture(next.0);
    let (ww, st2, t2) = (w.as_weak(), st.clone(), t.clone());
    t.start(slint::TimerMode::SingleShot, next.1, move || {
        if let Some(w) = ww.upgrade() {
            animate_from(&w, &st2, &t2);
        }
    });
}

fn show(w: &PhotosWindow, st: &Rc<RefCell<State>>) {
    let s = st.borrow();
    let Some(p) = &s.picture else {
        w.set_has_picture(false);
        return;
    };
    w.set_picture(to_slint(p));
    w.set_has_picture(true);
    w.set_picture_width(p.width() as i32);
    w.set_picture_height(p.height() as i32);
    w.set_modified(s.modified);
    let name = s.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    w.set_heading(name.into());
    let mut info = String::new();
    if let Some(path) = &s.path {
        let all = siblings(path);
        if let Some(i) = all.iter().position(|q| q == path) {
            info += &format!("{} of {}  ·  ", i + 1, all.len());
        }
    }
    info += &format!("{} × {}", p.width(), p.height());
    if let Some(len) = s.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()) {
        info += &format!("  ·  {}", crate::fsview::size_text(len));
    }
    if s.frames.len() > 1 && !s.modified {
        info += &format!("  ·  animated, {} frames", s.frames.len());
    }
    if s.modified {
        info += "  ·  edited, not saved";
    }
    w.set_info(info.into());
}

/// An edit of the picture (an animation keeps its first frame).
fn edit(w: &PhotosWindow, st: &Rc<RefCell<State>>, f: impl FnOnce(&DynamicImage) -> DynamicImage) {
    {
        let mut s = st.borrow_mut();
        let Some(p) = &s.picture else { return };
        let new = f(p);
        s.picture = Some(new);
        s.frames.clear();
        s.modified = true;
    }
    show(w, st);
}

fn ask(w: &PhotosWindow, st: &Rc<RefCell<State>>, title: &str, text: &str, buttons: &[&str], a: Ask) {
    st.borrow_mut().ask = Some(a);
    w.set_dialog_text(text.into());
    w.set_dialog_buttons(ModelRc::new(VecModel::from(buttons.iter().map(|b| SharedString::from(*b)).collect::<Vec<_>>())));
    w.set_dialog_title(title.into());
}

fn message(w: &PhotosWindow, st: &Rc<RefCell<State>>, title: &str, text: &str) {
    ask(w, st, title, text, &["OK"], Ask::Info);
}

fn answer(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, i: usize) {
    w.set_dialog_title("".into());
    let Some(a) = st.borrow_mut().ask.take() else { return };
    match (a, i) {
        (Ask::Unsaved(_), 0) => save_copy(w, st),
        (Ask::Unsaved(Some(p)), 1) => {
            st.borrow_mut().modified = false;
            open(w, st, t, &p);
        }
        (Ask::Unsaved(None), 1) => {
            st.borrow_mut().modified = false;
            let _ = w.hide();
        }
        (Ask::Overwrite, 0) => {
            let path = st.borrow().path.clone();
            if let Some(p) = path {
                let jpeg = is_jpeg(&p);
                if jpeg {
                    ask(w, st, "JPEG quality", "Higher keeps more detail; smaller makes a smaller file.", &["High (95)", "Standard (85)", "Small (70)"], Ask::Quality(p));
                } else {
                    write(w, st, &p, 0);
                }
            }
        }
        (Ask::Quality(p), q) => write(w, st, &p, [95, 85, 70][q.min(2)]),
        (Ask::Delete, 0) => {
            let path = st.borrow().path.clone();
            let Some(p) = path else { return };
            let next = siblings(&p).into_iter().skip_while(|q| *q != p).nth(1).or_else(|| siblings(&p).into_iter().find(|q| *q != p));
            if let Err(e) = crate::explorer::trash::put(&p) {
                return message(w, st, "Photos", &format!("'{}' couldn't be deleted: {}.", p.display(), crate::fsview::plain_error(&e)));
            }
            st.borrow_mut().modified = false;
            match next {
                Some(n) => open(w, st, t, &n),
                None => {
                    let mut s = st.borrow_mut();
                    s.picture = None;
                    s.path = None;
                    drop(s);
                    w.set_has_picture(false);
                    w.set_info("".into());
                    w.set_heading("Photos".into());
                }
            }
        }
        _ => {}
    }
}

fn is_jpeg(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

/// Save a copy: the Save dialog, starting with "<name> - edited".
fn save_copy(w: &PhotosWindow, st: &Rc<RefCell<State>>) {
    let path = st.borrow().path.clone();
    let Some(p) = path else { return };
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).filter(|e| e != "gif").unwrap_or_else(|| "png".into());
    let opts = filedialog::Options {
        saving: true,
        start: p.parent().map(Path::to_path_buf),
        file_name: format!("{stem} - edited.{ext}"),
        filters: vec![
            Filter { label: "PNG", exts: &["png"] },
            Filter { label: "JPEG", exts: &["jpg", "jpeg"] },
            Filter { label: "WebP (lossless)", exts: &["webp"] },
            Filter { label: "BMP", exts: &["bmp"] },
        ],
        folder: false,
    };
    let (ww, st) = (w.as_weak(), st.clone());
    let _ = filedialog::show(opts, move |chosen| {
        let (Some(dest), Some(w)) = (chosen, ww.upgrade()) else { return };
        if is_jpeg(&dest) {
            ask(&w, &st, "JPEG quality", "Higher keeps more detail; smaller makes a smaller file.", &["High (95)", "Standard (85)", "Small (70)"], Ask::Quality(dest));
        } else {
            write(&w, &st, &dest, 0);
        }
    });
}

/// Writes the picture as edited (JPEG at `quality`). Saved over the
/// original, the picture shown is now saved; a copy leaves it as it is.
fn write(w: &PhotosWindow, st: &Rc<RefCell<State>>, dest: &Path, quality: u8) {
    let picture = st.borrow().picture.clone();
    let Some(p) = picture else { return };
    let result = (|| -> Result<(), String> {
        let tmp = dest.with_extension("photos-new");
        let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp).map_err(|e| e.to_string())?);
        let r = if is_jpeg(dest) {
            p.to_rgb8().write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, quality)).map_err(|e| e.to_string())
        } else {
            let format = ImageFormat::from_path(dest).unwrap_or(ImageFormat::Png);
            let format = if format == ImageFormat::Gif { ImageFormat::Png } else { format };
            p.write_to(&mut f, format).map_err(|e| e.to_string())
        };
        drop(f);
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => {
            if st.borrow().path.as_deref() == Some(dest) {
                st.borrow_mut().modified = false;
                show(w, st);
            } else {
                message(w, st, "Saved", &format!("The copy was saved as {}.", dest.file_name().unwrap_or_default().to_string_lossy()));
            }
        }
        Err(e) => message(w, st, "Photos couldn't save it", &format!("{}: {e}", dest.display())),
    }
}

/// Keys, as Photos has them: arrows go through the folder, + and - zoom,
/// 0 fits, Ctrl+R rotates, Delete deletes, F11 is full screen.
fn key(w: &PhotosWindow, st: &Rc<RefCell<State>>, t: &Rc<slint::Timer>, text: &str, ctrl: bool, shift: bool) -> bool {
    use slint::platform::Key;
    let k = |key: Key| SharedString::from(text) == SharedString::from(key);
    if k(Key::LeftArrow) && !w.get_cropping() {
        step(w, st, t, -1);
    } else if k(Key::RightArrow) && !w.get_cropping() {
        step(w, st, t, 1);
    } else if text == "+" || text == "=" {
        w.set_zoom(if w.get_zoom() == 0.0 { 1.25 } else { w.get_zoom() * 1.25 });
    } else if text == "-" {
        w.set_zoom(if w.get_zoom() == 0.0 { 0.8 } else { w.get_zoom() / 1.25 });
    } else if text == "0" {
        w.set_zoom(0.0);
    } else if ctrl && (text == "r" || text == "R") {
        w.invoke_rotate(if shift { -1 } else { 1 });
    } else if ctrl && (text == "s" || text == "S") {
        if shift {
            w.invoke_save_copy();
        } else {
            w.invoke_save();
        }
    } else if ctrl && (text == "o" || text == "O") {
        w.invoke_open_file();
    } else if k(Key::Delete) {
        w.invoke_delete();
    } else if k(Key::F11) {
        w.invoke_toggle_full_screen();
    } else if k(Key::Escape) {
        if w.get_cropping() {
            w.set_cropping(false);
        } else if w.get_showing_full() {
            w.invoke_toggle_full_screen();
        } else {
            return false;
        }
    } else if k(Key::Return) && w.get_cropping() {
        w.invoke_crop_apply();
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_typed() {
        assert_eq!(super::size_typed("640", 1000), Some(640));
        assert_eq!(super::size_typed("50%", 1000), Some(500));
        assert_eq!(super::size_typed(" 25 % ", 1000), Some(250));
        assert_eq!(super::size_typed("0", 1000), None);
        assert_eq!(super::size_typed("big", 1000), None);
        assert_eq!(super::size_typed("30000", 1000), None);
    }

    #[test]
    fn reads_and_edits_a_picture() {
        let d = std::env::temp_dir().join(format!("transom-photos-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut img = image::RgbaImage::new(40, 20);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let p = d.join("a.png");
        img.save(&p).unwrap();
        let (pic, frames) = super::read(&p).unwrap();
        assert_eq!((pic.width(), pic.height(), frames.len()), (40, 20, 0));
        let turned = pic.rotate90();
        assert_eq!((turned.width(), turned.height()), (20, 40));
        // Rotated right, the top-left red pixel is at the top right.
        assert_eq!(turned.to_rgba8().get_pixel(19, 0).0, [255, 0, 0, 255]);
        let small = pic.resize_exact(20, 10, image::imageops::FilterType::Lanczos3);
        assert_eq!((small.width(), small.height()), (20, 10));
        let _ = std::fs::remove_dir_all(&d);
    }
}

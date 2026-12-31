//! Notepad.
//!
//! `transom-notepad [file]`. The file may be given as a Windows path
//! (`C:\Users\robin\notes.txt`) or a real one. Its encoding and line endings
//! are kept when saving (see textfile.rs).

use crate::filedialog::{self, Filter};
use crate::textfile::{self, Encoding, Eol};
use crate::NotepadWindow;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use transom_config::drives;

struct Doc {
    path: Option<PathBuf>,
    encoding: Encoding,
    eol: Eol,
    modified: bool,
    zoom: i32,
    /// What to do once the "save changes?" question is answered.
    pending: Option<Pending>,
}

#[derive(Clone)]
enum Pending {
    New,
    Open,
    Exit,
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    let w = NotepadWindow::new().map_err(|e| e.to_string())?;
    let doc = Rc::new(RefCell::new(Doc { path: None, encoding: Encoding::Utf8, eol: Eol::CrLf, modified: false, zoom: 100, pending: None }));
    if let Some(arg) = args.first() {
        let path = drives::from_windows(arg, &drives::list()).unwrap_or_else(|| PathBuf::from(arg));
        if path.exists() {
            load(&w, &doc, path);
        } else {
            // As on Windows: a new file of that name, created on first save.
            doc.borrow_mut().path = Some(path);
        }
    }
    show_doc(&w, &doc);

    w.on_edited({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || {
            let w = ww.unwrap();
            if !doc.borrow().modified {
                doc.borrow_mut().modified = true;
                w.set_modified(true);
            }
            update_position(&w);
        }
    });
    w.on_cursor_moved({
        let ww = w.as_weak();
        move || update_position(&ww.unwrap())
    });
    w.on_new_file({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || then(&ww.unwrap(), &doc, Pending::New)
    });
    w.on_open_file({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || then(&ww.unwrap(), &doc, Pending::Open)
    });
    w.on_exit({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || then(&ww.unwrap(), &doc, Pending::Exit)
    });
    w.on_new_window(|| {
        let exe = std::env::current_exe().unwrap_or_else(|_| "transom-desktop".into());
        let _ = transom_ui::spawn(&exe.to_string_lossy(), &["notepad"]);
    });
    w.on_save({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || save(&ww.unwrap(), &doc, false, None)
    });
    w.on_save_as({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || save(&ww.unwrap(), &doc, true, None)
    });
    w.on_answer_save({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move |a| {
            let w = ww.unwrap();
            w.set_ask_save(false);
            let Some(p) = doc.borrow_mut().pending.take() else { return };
            match a {
                0 => save(&w, &doc, false, Some(p)),
                1 => carry_out(&w, &doc, p),
                _ => {}
            }
        }
    });
    w.on_dismiss_message({
        let ww = w.as_weak();
        move || {
            let w = ww.unwrap();
            w.set_message("".into());
            w.invoke_focus_editor();
        }
    });
    w.on_find_next({
        let ww = w.as_weak();
        move || find(&ww.unwrap(), true)
    });
    w.on_find_previous({
        let ww = w.as_weak();
        move || find(&ww.unwrap(), false)
    });
    w.on_replace_one({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || {
            let w = ww.unwrap();
            let (a, b) = selection(&w);
            let text = w.get_text().to_string();
            let needle = w.get_find_text().to_string();
            if a != b && same(&text[a..b], &needle, w.get_match_case()) {
                let new = format!("{}{}{}", &text[..a], w.get_replace_text(), &text[b..]);
                w.set_text(new.into());
                let end = a + w.get_replace_text().len();
                w.invoke_select(end as i32, end as i32);
                changed(&w, &doc);
            }
            find(&w, true);
        }
    });
    w.on_replace_all({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || {
            let w = ww.unwrap();
            let needle = w.get_find_text().to_string();
            if needle.is_empty() {
                return;
            }
            let text = w.get_text().to_string();
            let (new, n) = replace_all(&text, &needle, &w.get_replace_text(), w.get_match_case());
            if n > 0 {
                w.set_text(new.into());
                changed(&w, &doc);
            }
            w.set_find_message(format!("Replaced {n} {}", if n == 1 { "match" } else { "matches" }).into());
        }
    });
    w.on_goto_line({
        let ww = w.as_weak();
        move || {
            let w = ww.unwrap();
            let text = w.get_text().to_string();
            let lines = text.matches('\n').count() + 1;
            match w.get_goto_text().trim().parse::<usize>() {
                Ok(n) if n >= 1 && n <= lines => {
                    let off = text.split_inclusive('\n').take(n - 1).map(str::len).sum::<usize>();
                    w.set_goto_open(false);
                    w.invoke_select(off as i32, off as i32);
                }
                _ => w.set_message(format!("The line number is beyond the total number of lines ({lines}).").into()),
            }
        }
    });
    w.on_insert_time({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || {
            let w = ww.unwrap();
            let (a, b) = selection(&w);
            let text = w.get_text().to_string();
            let now = std::time::SystemTime::now();
            let stamp = format!("{} {}", crate::time::clock(now), crate::time::date(now));
            w.set_text(format!("{}{stamp}{}", &text[..a], &text[b..]).into());
            let end = (a + stamp.len()) as i32;
            w.invoke_select(end, end);
            changed(&w, &doc);
        }
    });
    w.on_zoom_by({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move |d| {
            let mut z = doc.borrow().zoom;
            z = if d == 0 { 100 } else { (z + d).clamp(10, 500) };
            doc.borrow_mut().zoom = z;
            ww.unwrap().set_zoom(z);
        }
    });
    w.window().on_close_requested({
        let (ww, doc) = (w.as_weak(), doc.clone());
        move || {
            if doc.borrow().modified {
                then(&ww.unwrap(), &doc, Pending::Exit);
                slint::CloseRequestResponse::KeepWindowShown
            } else {
                slint::CloseRequestResponse::HideWindow
            }
        }
    });
    w.run().map_err(|e| e.to_string())
}

fn title_of(doc: &Doc) -> String {
    doc.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().into_owned())
}

fn show_doc(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>) {
    let d = doc.borrow();
    w.set_file_title(title_of(&d).into());
    w.set_modified(d.modified);
    w.set_encoding(d.encoding.name().into());
    w.set_line_ending(d.eol.name().into());
    update_position(w);
}

fn changed(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>) {
    doc.borrow_mut().modified = true;
    w.set_modified(true);
    update_position(w);
}

fn load(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>, path: PathBuf) {
    match std::fs::read(&path) {
        Ok(bytes) => {
            let (text, enc, eol) = textfile::decode(&bytes);
            w.set_text(text.into());
            let mut d = doc.borrow_mut();
            d.path = Some(path);
            d.encoding = enc;
            d.eol = eol;
            d.modified = false;
            drop(d);
            show_doc(w, doc);
            w.invoke_select(0, 0);
        }
        Err(e) => {
            let shown = drives::to_windows(&path, &drives::list());
            w.set_message(format!("Notepad can't open {shown}: {}.", crate::fsview::plain_error(&e)).into());
        }
    }
}

/// Runs an action, first asking to save unsaved changes.
fn then(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>, p: Pending) {
    if doc.borrow().modified {
        doc.borrow_mut().pending = Some(p);
        w.set_ask_save(true);
    } else {
        carry_out(w, doc, p);
    }
}

fn carry_out(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>, p: Pending) {
    match p {
        Pending::New => {
            w.set_text("".into());
            *doc.borrow_mut() = Doc { path: None, encoding: Encoding::Utf8, eol: Eol::CrLf, modified: false, zoom: doc.borrow().zoom, pending: None };
            show_doc(w, doc);
        }
        Pending::Open => {
            let start = doc.borrow().path.as_ref().and_then(|p| p.parent().map(PathBuf::from));
            let (ww, doc2) = (w.as_weak(), doc.clone());
            w.set_blocked(true);
            let r = filedialog::show(
                filedialog::Options { saving: false, start, file_name: String::new(), filters: filters(), folder: false },
                move |chosen| {
                    let w = ww.unwrap();
                    w.set_blocked(false);
                    if let Some(p) = chosen {
                        load(&w, &doc2, p);
                    }
                    w.invoke_focus_editor();
                },
            );
            if let Err(e) = r {
                w.set_blocked(false);
                w.set_message(e.into());
            }
        }
        Pending::Exit => {
            doc.borrow_mut().modified = false;
            transom_ui::quit();
        }
    }
}

fn filters() -> Vec<Filter> {
    vec![Filter { label: "Text documents (*.txt)", exts: &["txt"] }, Filter { label: "All files (*.*)", exts: &[] }]
}

/// Saves (asking for a name if there isn't one, or for Save as), then
/// carries on with `after` if it worked.
fn save(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>, ask: bool, after: Option<Pending>) {
    let path = doc.borrow().path.clone();
    match path {
        Some(p) if !ask => {
            if write(w, doc, &p) {
                if let Some(a) = after {
                    carry_out(w, doc, a);
                }
            }
        }
        _ => {
            let start = path.as_ref().and_then(|p| p.parent().map(PathBuf::from));
            let name = path.as_ref().and_then(|p| p.file_name()).map_or("*.txt".into(), |n| n.to_string_lossy().into_owned());
            let (ww, doc2) = (w.as_weak(), doc.clone());
            w.set_blocked(true);
            let r = filedialog::show(filedialog::Options { saving: true, start, file_name: name, filters: filters(), folder: false }, move |chosen| {
                let w = ww.unwrap();
                w.set_blocked(false);
                if let Some(p) = chosen {
                    if write(&w, &doc2, &p) {
                        doc2.borrow_mut().path = Some(p);
                        show_doc(&w, &doc2);
                        if let Some(a) = after {
                            carry_out(&w, &doc2, a);
                        }
                    }
                }
                w.invoke_focus_editor();
            });
            if let Err(e) = r {
                w.set_blocked(false);
                w.set_message(e.into());
            }
        }
    }
}

fn write(w: &NotepadWindow, doc: &Rc<RefCell<Doc>>, path: &PathBuf) -> bool {
    let (enc, eol) = { let d = doc.borrow(); (d.encoding, d.eol) };
    let bytes = textfile::encode(&w.get_text(), enc, eol);
    match std::fs::write(path, bytes) {
        Ok(()) => {
            doc.borrow_mut().modified = false;
            w.set_modified(false);
            true
        }
        Err(e) => {
            let shown = drives::to_windows(path, &drives::list());
            w.set_message(format!("Notepad can't save {shown}: {}.", crate::fsview::plain_error(&e)).into());
            false
        }
    }
}

/// The selection as byte offsets, start first.
fn selection(w: &NotepadWindow) -> (usize, usize) {
    let text_len = w.get_text().len();
    let (a, b) = (w.get_anchor_offset().max(0) as usize, w.get_cursor_offset().max(0) as usize);
    (a.min(b).min(text_len), a.max(b).min(text_len))
}

fn update_position(w: &NotepadWindow) {
    let text = w.get_text();
    let off = (w.get_cursor_offset().max(0) as usize).min(text.len());
    let before = &text[..floor_char(&text, off)];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    w.set_position(format!("Ln {line}, Col {col}").into());
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn same(a: &str, b: &str, case: bool) -> bool {
    if case { a == b } else { a.to_lowercase() == b.to_lowercase() }
}

/// Byte ranges of every match.
fn matches(text: &str, needle: &str, case: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    if case {
        return text.match_indices(needle).map(|(i, m)| (i, i + m.len())).collect();
    }
    // Lower-casing can change lengths, so compare at each character boundary.
    let n = needle.to_lowercase();
    let mut v = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let mut end = None;
        let mut low = String::new();
        for (j, c) in rest.char_indices() {
            low.extend(c.to_lowercase());
            if low.len() >= n.len() {
                if low == n {
                    end = Some(i + j + c.len_utf8());
                }
                break;
            }
        }
        match end {
            Some(e) => {
                v.push((i, e));
                i = e;
            }
            None => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    v
}

fn find(w: &NotepadWindow, forward: bool) {
    let needle = w.get_find_text().to_string();
    if needle.is_empty() {
        w.set_find_open(true);
        return;
    }
    let text = w.get_text().to_string();
    let found = matches(&text, &needle, w.get_match_case());
    let (a, b) = selection(w);
    let pick = if forward { found.iter().find(|m| m.0 >= b).or(found.first()) } else { found.iter().rev().find(|m| m.1 <= a).or(found.last()) };
    match pick {
        Some(&(s, e)) => {
            w.set_find_message("".into());
            w.invoke_select(s as i32, e as i32);
        }
        None => w.set_find_message(format!("Can't find \"{needle}\"").into()),
    }
}

fn replace_all(text: &str, needle: &str, with: &str, case: bool) -> (String, usize) {
    let found = matches(text, needle, case);
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (s, e) in &found {
        out.push_str(&text[last..*s]);
        out.push_str(with);
        last = *e;
    }
    out.push_str(&text[last..]);
    (out, found.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding() {
        assert_eq!(matches("Abc abc ABC", "abc", true), vec![(4, 7)]);
        assert_eq!(matches("Abc abc ABC", "abc", false), vec![(0, 3), (4, 7), (8, 11)]);
        assert_eq!(replace_all("a-b-c", "-", "+", true), ("a+b+c".into(), 2));
        assert_eq!(matches("Straße STRASSE", "straße", false), vec![(0, 7)]);
    }
}

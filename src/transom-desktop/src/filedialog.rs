//! The Open and Save as dialog: its own window, which calls back with the
//! chosen file (or None when cancelled).

use crate::fsview::{self, Item, Loc};
use crate::{DialogEntry, FileDialogWindow, Icons, Place};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use transom_config::drives;

pub struct Filter {
    pub label: &'static str,
    /// Extensions without the dot; empty matches every file.
    pub exts: &'static [&'static str],
}

pub struct Options {
    pub saving: bool,
    /// The folder to start in (the user's Documents if None).
    pub start: Option<PathBuf>,
    pub file_name: String,
    pub filters: Vec<Filter>,
    /// A folder is chosen, not a file (files are shown, but not taken).
    pub folder: bool,
}

type Done = Box<dyn FnOnce(Option<PathBuf>)>;

struct State {
    loc: Loc,
    items: Vec<Item>,
    filter: usize,
    filters: Vec<Filter>,
    saving: bool,
    /// Set after "already exists": a second Save replaces it.
    replace: Option<PathBuf>,
    done: Option<Done>,
    drives: Vec<drives::Drive>,
}

pub fn show(opts: Options, done: impl FnOnce(Option<PathBuf>) + 'static) -> Result<(), String> {
    let w = FileDialogWindow::new().map_err(|e| e.to_string())?;
    crate::scheme_icons::apply(&w.global::<Icons>(), &w.global::<crate::Brand>());
    let drives = drives::list();
    let start = opts.start.filter(|p| p.is_dir()).unwrap_or_else(|| {
        let d = fsview::home().join("Documents");
        if d.is_dir() { d } else { fsview::home() }
    });
    w.set_saving(opts.saving);
    w.set_choosing_folder(opts.folder);
    let choosing_folder = opts.folder;
    w.set_file_name(opts.file_name.into());
    w.set_filters(ModelRc::new(VecModel::from(opts.filters.iter().map(|f| SharedString::from(f.label)).collect::<Vec<_>>())));
    w.set_filter_index(0);
    w.set_places(ModelRc::new(VecModel::from(places(&w, &drives))));
    let st = Rc::new(RefCell::new(State { loc: Loc::Real(start), items: Vec::new(), filter: 0, filters: opts.filters, saving: opts.saving, replace: None, done: Some(Box::new(done)), drives }));
    refresh(&w, &st);

    let finish = {
        let st = st.clone();
        let ww = w.as_weak();
        move |result: Option<PathBuf>| {
            if let Some(w) = ww.upgrade() {
                let _ = w.hide();
            }
            let d = st.borrow_mut().done.take();
            if let Some(d) = d {
                d(result);
            }
        }
    };
    let finish = Rc::new(finish);

    w.on_navigate({
        let (st, ww) = (st.clone(), w.as_weak());
        move |text| {
            let w = ww.unwrap();
            let loc = Loc::parse(&text, &st.borrow().drives);
            match loc {
                Some(l) => {
                    st.borrow_mut().loc = l;
                    refresh(&w, &st);
                }
                None => w.set_message(format!("Transom can't find '{text}'. Check the spelling and try again.").into()),
            }
        }
    });
    w.on_up({
        let (st, ww) = (st.clone(), w.as_weak());
        move || {
            let up = { let s = st.borrow(); s.loc.parent(&s.drives) };
            if let Some(l) = up {
                st.borrow_mut().loc = l;
                refresh(&ww.unwrap(), &st);
            }
        }
    });
    w.on_choose({
        let (st, ww) = (st.clone(), w.as_weak());
        move |i| {
            let s = st.borrow();
            if let Some(it) = s.items.get(i as usize) {
                if it.folder == choosing_folder {
                    ww.unwrap().set_file_name(it.name.clone().into());
                }
            }
        }
    });
    w.on_activate({
        let (st, ww, finish) = (st.clone(), w.as_weak(), finish.clone());
        move |i| {
            let it = st.borrow().items.get(i as usize).cloned();
            let Some(it) = it else { return };
            if it.folder {
                st.borrow_mut().loc = it.loc;
                refresh(&ww.unwrap(), &st);
            } else if let Loc::Real(p) = it.loc {
                finish(Some(p));
            }
        }
    });
    w.on_filter_changed({
        let (st, ww) = (st.clone(), w.as_weak());
        move |i| {
            st.borrow_mut().filter = i.max(0) as usize;
            refresh(&ww.unwrap(), &st);
        }
    });
    w.on_cancel({
        let finish = finish.clone();
        move || finish(None)
    });
    w.on_accept({
        let (st, ww, finish) = (st.clone(), w.as_weak(), finish.clone());
        move || {
            let w = ww.unwrap();
            let name = w.get_file_name().trim().to_string();
            if name.is_empty() {
                // Choosing a folder: the one shown.
                if choosing_folder {
                    if let Some(p) = st.borrow().loc.path() {
                        finish(Some(p.to_path_buf()));
                    }
                }
                return;
            }
            let (loc, saving, drives) = { let s = st.borrow(); (s.loc.clone(), s.saving, s.drives.clone()) };
            // A full path, or a folder, typed into the name box.
            let target = if name.contains(['\\', '/']) || name.as_bytes().get(1) == Some(&b':') {
                Loc::parse(&name, &drives)
            } else {
                loc.path().map(|p| Loc::Real(p.join(&name)))
            };
            let Some(Loc::Real(mut path)) = target else {
                w.set_message(if loc.path().is_none() { "Choose a folder first.".into() } else { format!("'{name}' isn't a valid file name.").into() });
                return;
            };
            if path.is_dir() && choosing_folder {
                return finish(Some(path));
            }
            if path.is_dir() {
                st.borrow_mut().loc = Loc::Real(path);
                w.set_file_name("".into());
                refresh(&w, &st);
                return;
            }
            if saving {
                // The chosen type's extension is added when none was typed.
                let ext = { let s = st.borrow(); s.filters.get(s.filter).and_then(|f| f.exts.first().copied()) };
                if path.extension().is_none() {
                    if let Some(e) = ext {
                        path.set_extension(e);
                    }
                }
                if path.exists() && st.borrow().replace.as_ref() != Some(&path) {
                    w.set_message(format!("{} already exists. Choose Save again to replace it.", path.file_name().unwrap_or_default().to_string_lossy()).into());
                    st.borrow_mut().replace = Some(path);
                    return;
                }
                finish(Some(path));
            } else if path.is_file() {
                finish(Some(path));
            } else {
                w.set_message(format!("Transom can't find '{name}'. Check the file name and try again.").into());
            }
        }
    });
    w.window().on_close_requested({
        let finish = finish.clone();
        move || {
            finish(None);
            slint::CloseRequestResponse::HideWindow
        }
    });
    w.show().map_err(|e| e.to_string())
}

fn places(w: &FileDialogWindow, drives: &[drives::Drive]) -> Vec<Place> {
    let icons = w.global::<Icons>();
    let mut v = Vec::new();
    let home = fsview::home();
    v.push(Place { name: "Home".into(), icon: icons.get_home(), location: drives::to_windows(&home, drives).into() });
    for (name, path, icon) in fsview::user_folders() {
        if path.is_dir() {
            v.push(Place { name: name.into(), icon: icon_named(&icons, icon), location: drives::to_windows(&path, drives).into() });
        }
    }
    v.push(Place { name: "This PC".into(), icon: icons.get_pc(), location: "This PC".into() });
    for d in drives {
        let loc = d.path.as_ref().map_or("C:\\".to_string(), |p| drives::to_windows(p, drives));
        v.push(Place { name: fsview::drive_name(d).into(), icon: drive_icon(&icons, d), location: loc.into() });
    }
    v
}

pub fn icon_named(icons: &Icons<'_>, name: &str) -> Image {
    match name {
        "desktop" => icons.get_desktop(),
        "documents" => icons.get_documents(),
        "downloads" => icons.get_downloads(),
        "pictures" => icons.get_pictures(),
        "music" => icons.get_music(),
        "videos" => icons.get_videos(),
        _ => icons.get_folder(),
    }
}

pub fn drive_icon(icons: &Icons<'_>, d: &drives::Drive) -> Image {
    if d.letter == 'C' {
        icons.get_system_drive()
    } else if matches!(d.fs.as_str(), "iso9660" | "udf") {
        icons.get_disc()
    } else if d.removable {
        icons.get_usb()
    } else {
        icons.get_drive()
    }
}

/// "Text Document", "PNG File", "File folder" (as Explorer names types).
pub fn kind_of(it: &Item) -> String {
    if it.drive.is_some() {
        return if it.drive.as_ref().is_some_and(|d| d.removable) { "Removable disk".into() } else { "Local disk".into() };
    }
    if it.folder {
        return "File folder".into();
    }
    let ext = std::path::Path::new(&it.name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "txt" => "Text Document".into(),
        "" => "File".into(),
        e => format!("{} File", e.to_uppercase()),
    }
}

fn refresh(w: &FileDialogWindow, st: &Rc<RefCell<State>>) {
    let mut s = st.borrow_mut();
    let icons = w.global::<Icons>();
    let listed = fsview::list(&s.loc, &s.drives, false);
    let (items, message) = match listed {
        Ok(v) => (v, String::new()),
        Err(e) => (Vec::new(), e),
    };
    let exts = s.filters.get(s.filter).map(|f| f.exts).unwrap_or(&[]);
    let items: Vec<Item> = items
        .into_iter()
        .filter(|it| it.folder || exts.is_empty() || std::path::Path::new(&it.name).extension().is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x))))
        .collect();
    let entries: Vec<DialogEntry> = items
        .iter()
        .map(|it| DialogEntry {
            name: it.name.clone().into(),
            kind: kind_of(it).into(),
            modified: it.modified.map(crate::time::date_time).unwrap_or_default().into(),
            size: if it.folder { SharedString::new() } else { fsview::size_text(it.size).into() },
            icon: match &it.drive {
                Some(d) => drive_icon(&icons, d),
                None if it.folder => icons.get_folder(),
                None if it.name.to_lowercase().ends_with(".txt") => icons.get_text(),
                None => icons.get_file(),
            },
            folder: it.folder,
        })
        .collect();
    s.items = items;
    s.replace = None;
    w.set_location(s.loc.display(&s.drives).into());
    w.set_entries(ModelRc::new(VecModel::from(entries)));
    w.set_selected(-1);
    w.set_message(message.into());
}

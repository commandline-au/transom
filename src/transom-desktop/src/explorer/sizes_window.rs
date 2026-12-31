//! The Folder sizes window (sizes.slint) over a scan (sizes.rs): opened
//! from File Explorer's right-click (Show folder sizes) on a drive, a
//! folder or a folder's empty space, or with `transom-explorer --sizes
//! FOLDER`. Each window scans in a thread of its own; closing it stops the
//! scan.

use super::sizes::{self, Scan};
use crate::fsview;
use crate::{Choice, FolderSizesWindow, Icons, MapTile, SizeRow};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use transom_config::drives::{self, Drive};

/// Items a folder lists in the tree before "... more"; the map's tiles.
const TREE_LIMIT: usize = 300;
const MAP_LIMIT: usize = 400;

#[derive(Clone)]
enum MenuAct {
    OpenInExplorer(usize),
    Properties(usize),
    Recycle(usize),
}

struct Sizes {
    w: slint::Weak<FolderSizesWindow>,
    title: String,
    roots: Vec<PathBuf>,
    scan: Arc<Mutex<Scan>>,
    cancel: Arc<AtomicBool>,
    started: Instant,
    finished: Option<f64>,
    expanded: HashSet<usize>,
    shown: u64,
    rows: Vec<Option<usize>>,
    map_top: usize,
    map_size: (f32, f32),
    menu: Vec<Option<MenuAct>>,
    drives: Vec<Drive>,
    _timer: slint::Timer,
}

thread_local! {
    /// The open windows (with their state); closed ones are let go.
    static OPEN: RefCell<Vec<(FolderSizesWindow, Rc<RefCell<Sizes>>)>> = const { RefCell::new(Vec::new()) };
}

/// Opens a Folder sizes window for `roots` (one folder, or C:'s folders
/// under `title`).
pub fn open(title: String, roots: Vec<PathBuf>) -> Result<(), String> {
    let w = FolderSizesWindow::new().map_err(|e| e.to_string())?;
    crate::scheme_icons::apply(&w.global::<Icons>(), &w.global::<crate::Brand>());
    w.set_heading(title.clone().into());
    let timer = slint::Timer::default();
    let st = Rc::new(RefCell::new(Sizes {
        w: w.as_weak(),
        title,
        roots,
        scan: Arc::new(Mutex::new(Scan::default())),
        cancel: Arc::new(AtomicBool::new(false)),
        started: Instant::now(),
        finished: None,
        expanded: HashSet::new(),
        shown: u64::MAX,
        rows: Vec::new(),
        map_top: 0,
        map_size: (0.0, 0.0),
        menu: Vec::new(),
        drives: drives::list(),
        _timer: slint::Timer::default(),
    }));
    let on = |f: fn(&mut Sizes)| {
        let st = st.clone();
        move || f(&mut st.borrow_mut())
    };
    w.on_cancel(on(|s| s.cancel.store(true, Ordering::Relaxed)));
    w.on_rescan(on(Sizes::start));
    w.on_view_changed(on(|s| s.refresh(true)));
    w.on_map_up(on(|s| {
        if let Some(p) = s.scan.lock().unwrap().nodes.get(s.map_top).and_then(|n| n.parent) {
            s.map_top = p;
        }
        s.refresh(true);
    }));
    w.on_menu_closed({
        let st = st.clone();
        move || st.borrow().win().set_menu_open(false)
    });
    w.on_dialog_ok({
        let st = st.clone();
        move || st.borrow().win().set_dialog_title("".into())
    });
    w.on_toggle({
        let st = st.clone();
        move |i| st.borrow_mut().toggle(i as usize)
    });
    w.on_map_open({
        let st = st.clone();
        move |n| st.borrow_mut().map_open(n as usize)
    });
    w.on_map_resized({
        let st = st.clone();
        move |wd, ht| {
            let mut s = st.borrow_mut();
            s.map_size = (wd, ht);
            if s.win().get_view() == 1 {
                s.refresh(true);
            }
        }
    });
    w.on_row_menu({
        let st = st.clone();
        move |i, x, y| {
            let node = st.borrow().rows.get(i as usize).copied().flatten();
            if let Some(n) = node {
                st.borrow_mut().show_menu(n, x, y);
            }
        }
    });
    w.on_map_menu({
        let st = st.clone();
        move |n, x, y| st.borrow_mut().show_menu(n as usize, x, y)
    });
    w.on_menu_chosen({
        let st = st.clone();
        move |i| st.borrow_mut().chosen(i as usize)
    });
    // Closing stops the scan.
    w.window().on_close_requested({
        let st = st.clone();
        move || {
            st.borrow().cancel.store(true, Ordering::Relaxed);
            slint::CloseRequestResponse::HideWindow
        }
    });
    // Five times a second: the scan's latest, when it has changed.
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(200), {
        let st = st.clone();
        move || st.borrow_mut().refresh(false)
    });
    st.borrow_mut()._timer = timer;
    st.borrow_mut().start();
    w.show().map_err(|e| e.to_string())?;
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        o.retain(|(w, _)| w.window().is_visible());
        o.push((w, st));
    });
    Ok(())
}

impl Sizes {
    fn win(&self) -> FolderSizesWindow {
        self.w.upgrade().expect("folder sizes window")
    }

    /// (Re)starts the scan from nothing.
    fn start(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let scan = Arc::new(Mutex::new(Scan::new(&self.title, &self.roots)));
        self.cancel = cancel.clone();
        self.scan = scan.clone();
        self.started = Instant::now();
        self.finished = None;
        self.expanded = HashSet::from([0]);
        self.map_top = 0;
        self.shown = u64::MAX;
        self.win().set_scanning(true);
        std::thread::spawn(move || sizes::run(&scan, &cancel));
        self.refresh(true);
    }

    fn toggle(&mut self, row: usize) {
        let Some(Some(n)) = self.rows.get(row).copied() else { return };
        if !self.expanded.remove(&n) {
            self.expanded.insert(n);
        }
        self.refresh(true);
    }

    fn map_open(&mut self, n: usize) {
        let folder = self.scan.lock().unwrap().nodes.get(n).is_some_and(|x| x.folder && !x.children.is_empty());
        if folder {
            self.map_top = n;
            self.refresh(true);
        }
    }

    fn show_menu(&mut self, n: usize, x: f32, y: f32) {
        let (top, scanning) = {
            let g = self.scan.lock().unwrap();
            (g.nodes.get(n).is_some_and(|x| x.abs.is_some() || x.parent.is_none()), !g.done)
        };
        let items: Vec<(&str, Option<MenuAct>)> = vec![
            ("Open in File Explorer", Some(MenuAct::OpenInExplorer(n))),
            ("Properties", Some(MenuAct::Properties(n))),
            ("", None),
            // Not while scanning (the scan may still be counting inside it),
            // and not the folders the scan started from.
            ("Send to Recycle Bin", (!top && !scanning).then_some(MenuAct::Recycle(n))),
        ];
        let w = self.win();
        let model: Vec<Choice> = items.iter().map(|(t, a)| Choice { text: (*t).into(), enabled: a.is_some(), separator: t.is_empty() }).collect();
        self.menu = items.into_iter().map(|(_, a)| a).collect();
        w.set_menu(ModelRc::new(VecModel::from(model)));
        w.set_menu_x(x);
        w.set_menu_y(y);
        w.set_menu_open(true);
    }

    fn chosen(&mut self, i: usize) {
        let w = self.win();
        w.set_menu_open(false);
        let Some(Some(a)) = self.menu.get(i).cloned() else { return };
        match a {
            MenuAct::OpenInExplorer(n) => {
                let g = self.scan.lock().unwrap();
                let Some(p) = g.path(n) else { return };
                // A file: its folder.
                let p = if g.nodes[n].folder { p } else { p.parent().map(PathBuf::from).unwrap_or(p) };
                let _ = transom_ui::spawn("transom-explorer", &[&p.to_string_lossy()]);
            }
            MenuAct::Properties(n) => {
                let g = self.scan.lock().unwrap();
                let Some(x) = g.nodes.get(n) else { return };
                let mut lines = Vec::new();
                if let Some(p) = g.path(n) {
                    lines.push(format!("Location: {}", drives::to_windows(&p, &self.drives)));
                }
                lines.push(format!("Size: {} ({} bytes)", fsview::size_text(x.size), group(x.size)));
                lines.push(format!("Size on disk: {} ({} bytes)", fsview::size_text(x.on_disk), group(x.on_disk)));
                if x.folder {
                    lines.push(format!("Contains: {} files, {} folders", group(x.files), group(x.folders)));
                }
                if let Some(t) = x.modified {
                    lines.push(format!("Last changed: {}", crate::time::date_time(t)));
                }
                if let Some(pr) = x.problem {
                    lines.push(format!("Note: {pr}"));
                }
                w.set_dialog_text(lines.join("\n").into());
                w.set_dialog_title(format!("{} properties", x.name).into());
            }
            MenuAct::Recycle(n) => {
                let path = self.scan.lock().unwrap().path(n);
                let Some(p) = path else { return };
                let result = if super::trash::can_take(&p) { super::trash::put(&p).map_err(|e| fsview::plain_error(&e)) } else { Err("the Recycle Bin can't take items from this drive".to_string()) };
                match result {
                    Ok(()) => {
                        self.scan.lock().unwrap().remove(n);
                        self.refresh(true);
                    }
                    Err(e) => {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        w.set_dialog_text(format!("'{name}' couldn't be sent to the Recycle Bin: {e}.").into());
                        w.set_dialog_title("Send to Recycle Bin".into());
                    }
                }
            }
        }
    }

    /// Shows the scan's latest (`force`: even if it hasn't changed).
    fn refresh(&mut self, force: bool) {
        let Some(w) = self.w.upgrade() else { return };
        let g = self.scan.lock().unwrap();
        if !force && g.version == self.shown {
            return;
        }
        self.shown = g.version;
        if g.done && self.finished.is_none() {
            self.finished = Some(self.started.elapsed().as_secs_f64());
        }
        w.set_scanning(!g.done);
        let on_disk = w.get_on_disk();
        let Some(top) = g.nodes.first() else { return };
        let mut status = format!(
            "{} in {} files and {} folders{}",
            fsview::size_text(if on_disk { top.on_disk } else { top.size }),
            group(top.files),
            group(top.folders),
            if on_disk { " (size on disk)" } else { "" }
        );
        if g.unreadable > 0 {
            status += &format!("; {} folder{} couldn't be read", group(g.unreadable), if g.unreadable == 1 { "" } else { "s" });
        }
        status += &match (g.done, self.finished) {
            (true, Some(s)) if self.cancel.load(Ordering::Relaxed) => format!(" (stopped after {})", seconds(s)),
            (true, Some(s)) => format!(" (counted in {})", seconds(s)),
            _ => " (counting ...)".to_string(),
        };
        w.set_status(status.into());
        let icons = w.global::<Icons>();
        let (folder, file) = (icons.get_folder(), icons.get_file());
        if w.get_view() == 0 {
            // The tree: the top, then each opened folder's items, biggest first.
            let mut rows = Vec::new();
            let mut nodes = Vec::new();
            let mut stack = vec![(0usize, 0i32)];
            while let Some((i, depth)) = stack.pop() {
                let n = &g.nodes[i];
                let parent_size = n.parent.map(|p| if on_disk { g.nodes[p].on_disk } else { g.nodes[p].size });
                let mine = if on_disk { n.on_disk } else { n.size };
                let share = parent_size.map_or(1.0, |p| if p > 0 { mine as f32 / p as f32 } else { 0.0 });
                let open = self.expanded.contains(&i);
                rows.push(SizeRow {
                    node: i as i32,
                    indent: depth,
                    name: n.name.clone().into(),
                    icon: if n.folder { folder.clone() } else { file.clone() },
                    size: fsview::size_text(mine).into(),
                    share,
                    percent: format!("{:.1}%", share * 100.0).into(),
                    files: if n.folder { group(n.files).into() } else { SharedString::new() },
                    modified: n.modified.map(crate::time::date_time).unwrap_or_default().into(),
                    expandable: n.folder && !n.children.is_empty(),
                    expanded: open,
                    note: n.problem.unwrap_or("").into(),
                });
                nodes.push(Some(i));
                if open {
                    let kids = g.sorted_children(i, on_disk);
                    // Pushed smallest first so the biggest comes out next.
                    let more = kids.len().saturating_sub(TREE_LIMIT);
                    if more > 0 {
                        stack.push((usize::MAX - i, depth + 1));
                    }
                    for c in kids.into_iter().take(TREE_LIMIT).rev() {
                        stack.push((c, depth + 1));
                    }
                }
                // "... and N more": the rest of the folder, after its biggest.
                while let Some(&(m, d)) = stack.last() {
                    if m < g.nodes.len() {
                        break;
                    }
                    stack.pop();
                    let owner = usize::MAX - m;
                    let kids = g.sorted_children(owner, on_disk);
                    let rest: u64 = kids.iter().skip(TREE_LIMIT).map(|c| if on_disk { g.nodes[*c].on_disk } else { g.nodes[*c].size }).sum();
                    rows.push(SizeRow {
                        node: -1,
                        indent: d,
                        name: format!("... and {} more items", group((kids.len() - TREE_LIMIT) as u64)).into(),
                        icon: file.clone(),
                        size: fsview::size_text(rest).into(),
                        share: 0.0,
                        percent: SharedString::new(),
                        files: SharedString::new(),
                        modified: SharedString::new(),
                        expandable: false,
                        expanded: false,
                        note: SharedString::new(),
                    });
                    nodes.push(None);
                }
            }
            self.rows = nodes;
            let model = w.get_rows();
            // The same rows (a redraw while counting): changed in place, so
            // the list keeps its scroll position.
            match model.as_any().downcast_ref::<VecModel<SizeRow>>() {
                Some(vm) if vm.row_count() == rows.len() => {
                    for (i, r) in rows.into_iter().enumerate() {
                        if vm.row_data(i).as_ref() != Some(&r) {
                            vm.set_row_data(i, r);
                        }
                    }
                }
                Some(vm) => vm.set_vec(rows),
                None => w.set_rows(ModelRc::new(VecModel::from(rows))),
            }
        } else {
            if self.map_top >= g.nodes.len() {
                self.map_top = 0;
            }
            let (mw, mh) = self.map_size;
            let tiles = sizes::map(&g, self.map_top, on_disk, mw, mh, 18.0, MAP_LIMIT);
            let model: Vec<MapTile> = tiles
                .iter()
                .map(|t| {
                    let n = &g.nodes[t.node];
                    let colour = tile_colour(n, t.group, t.depth);
                    MapTile {
                        node: t.node as i32,
                        x: t.x,
                        y: t.y,
                        width: t.w,
                        height: t.h,
                        label: n.name.clone().into(),
                        detail: fsview::size_text(if on_disk { n.on_disk } else { n.size }).into(),
                        dark_text: luminance(colour) > 0.55,
                        colour,
                        depth: t.depth,
                        folder: n.folder,
                    }
                })
                .collect();
            w.set_tiles(ModelRc::new(VecModel::from(model)));
            let place = g.path(self.map_top).map(|p| drives::to_windows(&p, &self.drives)).unwrap_or_else(|| self.title.clone());
            w.set_map_place(place.into());
            w.set_map_can_go_up(g.nodes[self.map_top].parent.is_some());
        }
    }
}

/// A folder's colour: its top-level item's hue (deeper inside, lighter); a
/// file's: its kind's (pictures, video, music, documents, archives,
/// programs, anything else grey).
fn tile_colour(n: &sizes::Node, group: usize, depth: i32) -> Color {
    const HUES: [(u8, u8, u8); 8] = [(0x2b, 0x6c, 0xb0), (0x2e, 0x8b, 0x57), (0xb0, 0x5a, 0x2b), (0x7a, 0x4f, 0xa8), (0x1f, 0x8a, 0x8a), (0xa8, 0x3e, 0x6a), (0x8a, 0x7a, 0x1f), (0x4a, 0x5a, 0x7a)];
    if n.folder {
        let (r, g, b) = HUES[group % HUES.len()];
        let c = Color::from_rgb_u8(r, g, b);
        return if depth == 0 { c.darker(0.25) } else { c };
    }
    let ext = n.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let (r, g, b) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "svg" => (0xe0, 0x9a, 0x3a),
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" => (0xd0, 0x5a, 0x5a),
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "aac" | "opus" | "wma" => (0x5a, 0xb0, 0x6a),
        "pdf" | "doc" | "docx" | "odt" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "txt" | "md" | "csv" | "rtf" => (0x5a, 0x8f, 0xd0),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "iso" | "img" | "vhdx" | "vhd" | "qcow2" => (0x9a, 0x6a, 0xc8),
        "exe" | "dll" | "msi" | "so" | "sys" | "appimage" => (0x3a, 0xa8, 0xa8),
        _ => (0x8a, 0x8f, 0x98),
    };
    Color::from_rgb_u8(r, g, b)
}

fn luminance(c: Color) -> f32 {
    (0.2126 * c.red() as f32 + 0.7152 * c.green() as f32 + 0.0722 * c.blue() as f32) / 255.0
}

fn seconds(s: f64) -> String {
    if s < 10.0 { format!("{s:.1} s") } else if s < 120.0 { format!("{s:.0} s") } else { format!("{}:{:02} min", (s / 60.0) as u64, (s % 60.0) as u64) }
}

fn group(n: u64) -> String {
    super::group(n)
}

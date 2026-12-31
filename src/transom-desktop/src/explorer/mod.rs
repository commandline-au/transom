//! File Explorer: `transom-explorer [folder]`.
//!
//! Folders are shown with drive letters (design 2.4): C:\Users\... for the
//! user's files, C:\Programs, C:\Config and D:, E: ... for other drives;
//! "This PC" lists the drives. Deleted files go to the Recycle Bin
//! (trash.rs). Cut, copy and paste work between File Explorer windows
//! (through a small file in the session's runtime folder); the paths also
//! go on the clipboard as text.

pub mod ops;
pub mod sizes;
mod sizes_window;
mod thumbs;
pub(crate) mod trash;

use crate::fsview::{self, Loc};
use crate::{Choice, CopyWindow, ExplorerWindow, FileRow, Icons, NavItem, PropLine};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::SystemTime;
use transom_config::drives::{self, Drive};

#[derive(Clone, PartialEq, Debug)]
enum View {
    Loc(Loc),
    Bin,
}

#[derive(Clone)]
struct Row {
    name: String,
    loc: Option<Loc>,
    folder: bool,
    size: u64,
    modified: Option<SystemTime>,
    drive: Option<Drive>,
    trash: Option<trash::Entry>,
}

impl Row {
    fn path(&self) -> Option<&Path> {
        self.loc.as_ref().and_then(Loc::path)
    }
}

#[derive(Clone)]
enum Act {
    /// A program in trial mode trusted (docs/security.md).
    TrustProgram(PathBuf),
    /// File history's copies of a file or folder.
    PreviousVersions(PathBuf),
    Open(usize),
    Cut,
    Copy,
    /// The chosen items' full Windows-style paths to the clipboard, in quotes.
    CopyPath,
    Paste,
    Rename,
    Delete,
    Properties,
    NewFolder,
    Terminal,
    /// A terminal in this folder (a folder's own menu).
    TerminalIn(PathBuf),
    Restore,
    Purge,
    OpenInNew(usize),
    Eject(char),
    /// A network drive taken away (R13).
    Disconnect(char),
    /// Check a drive for errors (and offer to repair them), as chkdsk.
    CheckDrive(char),
    DriveProperties(char),
    InstallProgram(PathBuf),
    QuillCheck(PathBuf),
    QupidEdit(PathBuf),
    /// A Windows program's registered action on a file (verb key).
    BottleVerb(PathBuf, String),
    /// Open a file with another program: a bottle's (its id) or an app's.
    OpenWithBottle(PathBuf, String),
    OpenWithApp(PathBuf, crate::shell::apps::App),
    /// The navigation pane's menu, by row.
    NavOpen(usize),
    NavOpenInNew(usize),
    NavPaste(PathBuf),
    NavProperties(usize),
    NavCopyPath(usize),
    /// Show folder sizes: a window scanning these (titled so).
    FolderSizes(String, Vec<PathBuf>),
    EmptyBin,
    /// The desktop's background: this picture, or this folder's pictures in
    /// turn; None for Transom's own.
    Wallpaper(Option<PathBuf>),
    /// An archive's Extract all (R14).
    ExtractAll(PathBuf),
    /// The chosen items into a new zip beside them (R14).
    Compress,
}

enum Ask {
    Delete(Vec<PathBuf>),
    Conflict(Vec<PathBuf>, PathBuf, bool),
    EmptyBin,
    Purge(Vec<trash::Entry>),
    Info,
    /// After a check that found problems: repair them on this drive.
    Repair(char),
    /// A BitLocker drive's password or recovery key (dialog-input).
    Unlock(char),
    /// A network share's name for signing in to it (R13), then its password.
    NetUser(String),
    NetPassword(String, String),
    /// A removable drive a limited account may not use (R13): allow it
    /// until it's unplugged (0) or always (1), asked for an administrator.
    Allow(char),
    /// Extract all (R14): the folder to extract to (dialog-input); then an
    /// archive's password, with the folder chosen.
    Extract(PathBuf),
    ExtractPassword(PathBuf, PathBuf),
}

struct Explorer {
    w: slint::Weak<ExplorerWindow>,
    view: View,
    history: Vec<View>,
    pos: usize,
    drives: Vec<Drive>,
    all: Vec<Row>,
    rows: Vec<Row>,
    selected: Vec<bool>,
    anchor: Option<usize>,
    sort: (i32, bool),
    icons_view: bool,
    show_hidden: bool,
    search: String,
    menu: Vec<Option<Act>>,
    ask: Option<Ask>,
    watch: Option<smithay_client_toolkit_free::Watch>,
    /// Copies and moves in progress (and finished ones with problems to
    /// show), each with the timer that shows its progress.
    copies: Vec<(CopyWindow, slint::Timer)>,
    /// The Properties sheet's counting, stopped when the sheet closes.
    counting: Option<Arc<AtomicBool>>,
    /// Drives coming and going (transom-volumes rewrites /run/transom/drives.ini).
    drives_watch: Option<smithay_client_toolkit_free::Watch>,
    /// While This PC is shown, its drives' free space is read again every
    /// few seconds, in the background (a copy or delete in another window,
    /// or a program, changes it; until 1.0's third build it showed what it
    /// was when This PC opened, until a drive came or went: the M4700's C:
    /// said 5 GB free with 180 GB free).
    space_timer: Option<slint::Timer>,
    space_reading: Arc<AtomicBool>,
    /// The drives were just read (read_space): load needn't again.
    drives_fresh: bool,
    /// The navigation pane's tree: folders opened with their arrow, and the
    /// folder (if any) behind each row.
    expanded: std::collections::HashSet<PathBuf>,
    /// Those opened only to show the folder in the list (not by their
    /// arrow): closed again when it goes elsewhere, as Windows does.
    auto_open: std::collections::HashSet<PathBuf>,
    nav_paths: Vec<Option<PathBuf>>,
    /// C: (a view of Users, Programs and Config, not one folder): whether
    /// its arrow is open, and its row in the pane.
    c_open: bool,
    c_row: Option<usize>,
    /// The items being dragged.
    dragged: Vec<PathBuf>,
    /// A drag that left the window (Wayland drag and drop, to another
    /// window or program) is under way.
    out_drag: bool,
    /// Files from another window or program are over this one.
    in_drag: bool,
    /// Pictures' thumbnails (Large icons), with the date each was made for;
    /// the ones asked for; and the folder's turn, so a thread making them
    /// for a folder left behind stops.
    thumbs: std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, Image)>,
    thumbs_asked: std::collections::HashSet<PathBuf>,
    thumbs_turn: Arc<std::sync::atomic::AtomicU64>,
    thumbs_for: Option<View>,
}

/// Where dragged items would go.
#[derive(Clone, Debug, PartialEq)]
enum DropTo {
    Folder(PathBuf),
    Bin,
}

/// Move or copy for a drop, as Windows decides: Ctrl copies, Shift moves;
/// otherwise items move within one drive and are copied to another.
fn drop_moves(items: &[PathBuf], dest: &Path, ctrl: bool, shift: bool) -> bool {
    if ctrl {
        return false;
    }
    if shift {
        return true;
    }
    use std::os::unix::fs::MetadataExt;
    let dev = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
    let to = dev(dest);
    to.is_some() && items.iter().all(|i| dev(i.parent().unwrap_or(Path::new("/"))) == to)
}

/// An inotify watch on the shown folder, so the list follows changes.
mod smithay_client_toolkit_free {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::path::Path;
    use transom_ui::reexports::calloop::{generic::Generic, Interest, Mode, PostAction, RegistrationToken};

    pub struct Watch {
        token: RegistrationToken,
    }

    impl Watch {
        pub fn new(dir: &Path, changed: impl Fn() + 'static) -> Option<Watch> {
            let c = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()).ok()?;
            let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
            if fd < 0 {
                return None;
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            let mask = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_ATTRIB;
            if unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask) } < 0 {
                return None;
            }
            let token = transom_ui::loop_handle()
                .insert_source(Generic::new(owned, Interest::READ, Mode::Level), move |_, f, _| {
                    let mut buf = [0u8; 4096];
                    while unsafe { libc::read(f.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) } > 0 {}
                    changed();
                    Ok(PostAction::Continue)
                })
                .ok()?;
            Some(Watch { token })
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            transom_ui::loop_handle().remove(self.token);
        }
    }
}

thread_local! {
    static E: RefCell<Option<Explorer>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&mut Explorer) + 'static) {
    // Callbacks can arrive while the explorer is busy; they run just after.
    let pending = E.with(|e| match e.try_borrow_mut() {
        Ok(mut e) => {
            if let Some(e) = e.as_mut() {
                f(e);
            }
            None
        }
        Err(_) => Some(f),
    });
    if let Some(f) = pending {
        slint::Timer::single_shot(std::time::Duration::ZERO, move || with(f));
    }
}

fn clipboard_file() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join("transom-file-clipboard")
}

/// Files cut or copied: (cut?, paths).
fn file_clipboard() -> Option<(bool, Vec<PathBuf>)> {
    let text = std::fs::read_to_string(clipboard_file()).ok()?;
    let mut lines = text.lines();
    let cut = lines.next()? == "cut";
    let paths: Vec<PathBuf> = lines.map(PathBuf::from).filter(|p| p.exists()).collect();
    (!paths.is_empty()).then_some((cut, paths))
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    // `--sizes FOLDER` (or a drive, C: too): only a Folder sizes window.
    if let Some(i) = args.iter().position(|a| a == "--sizes") {
        let drives = drives::list();
        let target = args.get(i + 1).cloned().unwrap_or_else(|| fsview::home().to_string_lossy().into_owned());
        let trimmed = target.trim_end_matches(['\\', '/']);
        let act = match drives.iter().find(|d| trimmed.eq_ignore_ascii_case(&format!("{}:", d.letter))) {
            Some(d) => sizes_of_drive(d),
            None => {
                let p = drives::from_windows(&target, &drives).ok_or_else(|| format!("{target}: there is no such folder"))?;
                Act::FolderSizes(drives::to_windows(&p, &drives), vec![p])
            }
        };
        if let Act::FolderSizes(title, roots) = act {
            sizes_window::open(title, roots)?;
        }
        return slint::run_event_loop().map_err(|e| e.to_string());
    }
    let w = ExplorerWindow::new().map_err(|e| e.to_string())?;
    crate::scheme_icons::apply(&w.global::<Icons>(), &w.global::<crate::Brand>());
    let drives = drives::list();
    let start = args.iter().find(|a| !a.starts_with('-')).and_then(|a| Loc::parse(a, &drives)).map(|l| match l {
        Loc::Real(p) if p.is_file() && crate::archive::is_archive(&p) => Loc::Archive(p, String::new()),
        l => l,
    }).unwrap_or(Loc::Real(fsview::home()));
    // Copies of archives' files from windows that have closed.
    std::thread::spawn(crate::archive::clear_old_temp);
    E.with(|e| {
        *e.borrow_mut() = Some(Explorer {
            w: w.as_weak(),
            view: View::Loc(start.clone()),
            history: vec![View::Loc(start)],
            pos: 0,
            drives,
            all: Vec::new(),
            rows: Vec::new(),
            selected: Vec::new(),
            anchor: None,
            sort: (0, false),
            icons_view: false,
            thumbs: std::collections::HashMap::new(),
            thumbs_asked: std::collections::HashSet::new(),
            thumbs_turn: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            thumbs_for: None,
            show_hidden: false,
            search: String::new(),
            menu: Vec::new(),
            ask: None,
            watch: None,
            copies: Vec::new(),
            counting: None,
            drives_watch: None,
            space_timer: None,
            space_reading: Arc::new(AtomicBool::new(false)),
            drives_fresh: false,
            expanded: std::collections::HashSet::new(),
            auto_open: std::collections::HashSet::new(),
            nav_paths: Vec::new(),
            c_open: false,
            c_row: None,
            dragged: Vec::new(),
            out_drag: false,
            in_drag: false,
        })
    });
    w.on_navigate(|t| with(move |e| e.navigate_text(&t)));
    w.on_archive_tip_done(|off| if off { transom_config::tips::set_on(false) } else { transom_config::tips::dismiss("archive") });
    w.on_back(|| with(|e| e.step(-1)));
    w.on_forward(|| with(|e| e.step(1)));
    w.on_up(|| with(|e| e.up()));
    w.on_refresh(|| with(|e| e.load()));
    w.on_search_changed(|t| {
        let t = t.to_string();
        with(move |e| {
            e.search = t;
            e.fill();
        })
    });
    w.on_row_clicked(|i, ctrl, shift| with(move |e| e.click(i, ctrl, shift)));
    w.on_row_opened(|i| with(move |e| e.open(i as usize)));
    w.on_row_menu(|i, x, y| with(move |e| e.row_menu(i as usize, x, y)));
    w.on_background_menu(|x, y| with(move |e| e.background_menu(x, y)));
    w.on_menu_chosen(|i| with(move |e| e.menu_chosen(i as usize)));
    w.on_menu_closed(|| with(|e| e.close_menu()));
    w.on_command(|c| {
        let c = c.to_string();
        with(move |e| e.command(&c))
    });
    w.on_sort_by(|c| {
        with(move |e| {
            e.sort = if e.sort.0 == c { (c, !e.sort.1) } else { (c, false) };
            e.fill();
        })
    });
    w.on_rename_done(|ok| with(move |e| e.rename_done(ok)));
    w.on_dialog_answer(|i| with(move |e| e.answer(i as usize)));
    w.on_nav_toggle(|i| with(move |e| e.nav_toggle(i as usize)));
    w.on_nav_menu(|i, x, y| with(move |e| e.nav_menu(i as usize, x, y)));
    w.on_drag_begin(|| {
        let mut ok = false;
        E.with(|e| {
            if let Ok(mut e) = e.try_borrow_mut() {
                if let Some(e) = e.as_mut() {
                    ok = e.drag_begin();
                }
            }
        });
        ok
    });
    w.on_drag_moved(|| with(|e| e.drag_moved()));
    // Files dragged between windows and programs (R12).
    transom_ui::on_file_drag(|ev| {
        let mut a = transom_ui::DropAction::None;
        E.with(|e| {
            if let Ok(mut e) = e.try_borrow_mut() {
                if let Some(e) = e.as_mut() {
                    a = e.file_drag(ev);
                }
            }
        });
        a
    });
    w.on_drag_drop(|| with(|e| e.drag_drop()));
    w.on_key(|text, ctrl, shift| {
        let mut used = false;
        let text = text.to_string();
        E.with(|e| {
            if let Ok(mut e) = e.try_borrow_mut() {
                if let Some(e) = e.as_mut() {
                    used = e.key(&text, ctrl, shift);
                }
            }
        });
        used
    });
    // A new colour scheme recolours Transom's own icons (Home, This PC).
    transom_ui::on_desktop_changed(|_| {
        with(|e| {
            let w = e.win();
            crate::scheme_icons::apply(&w.global::<Icons>(), &w.global::<crate::Brand>());
            e.fill_nav();
            e.load();
        })
    });
    // `--check D` (the desktop's "needs checking" notification): checks
    // drive D: once the window is up.
    let check = args.iter().position(|a| a == "--check").and_then(|i| args.get(i + 1)).and_then(|l| l.chars().next()).map(|c| c.to_ascii_uppercase());
    with(move |e| {
        if let Some(l) = check {
            e.check_drive(l, false);
        }
    });
    with(|e| {
        e.fill_nav();
        e.load();
        // A drive plugged in or ejected shows at once (found on the Dell
        // M4700: a USB drive appeared only in a new window).
        let dir = Path::new(transom_config::drives::MOUNTED).parent().unwrap_or(Path::new("/run/transom")).to_path_buf();
        e.drives_watch = smithay_client_toolkit_free::Watch::new(&dir, || {
            slint::Timer::single_shot(std::time::Duration::from_millis(300), || with(|e| e.drives_changed()));
        });
    });
    // The event loop ends with the last window: a copy's window keeps it
    // going after this one is closed.
    w.show().map_err(|e| e.to_string())?;
    slint::run_event_loop().map_err(|e| e.to_string())
}

impl Explorer {
    fn win(&self) -> ExplorerWindow {
        self.w.upgrade().expect("window")
    }

    fn icons(&self) -> (Image, Image, Image, Image, Image) {
        let w = self.win();
        let i = w.global::<Icons>();
        (i.get_folder(), i.get_file(), i.get_text(), i.get_recycle(), i.get_pc())
    }

    fn fill_nav(&mut self) {
        let w = self.win();
        let icons = w.global::<Icons>();
        let folder_icon = icons.get_folder();
        let d = self.drives.clone();
        let mut nav = Vec::new();
        let mut paths = Vec::new();
        let push = |nav: &mut Vec<NavItem>, paths: &mut Vec<Option<PathBuf>>, name: String, icon: Image, location: String, indent: i32, path: Option<PathBuf>, expandable: bool| {
            let expanded = expandable && path.as_ref().is_some_and(|p| self.expanded.contains(p));
            nav.push(NavItem { name: name.into(), icon, location: location.into(), indent, expandable, expanded });
            paths.push(path);
        };
        let home = fsview::home();
        push(&mut nav, &mut paths, "Home".into(), icons.get_home(), drives::to_windows(&home, &d), 0, Some(home.clone()), false);
        for (name, path, icon) in fsview::user_folders() {
            if path.is_dir() {
                let x = has_subfolders(&path, self.show_hidden);
                push(&mut nav, &mut paths, name.into(), crate::filedialog::icon_named(&icons, icon), drives::to_windows(&path, &d), 1, Some(path.clone()), x);
                self.tree(&mut nav, &mut paths, &path, 2, &folder_icon, &d);
            }
        }
        push(&mut nav, &mut paths, "Recycle Bin".into(), icons.get_recycle(), "Recycle Bin".into(), 0, None, false);
        push(&mut nav, &mut paths, "This PC".into(), icons.get_pc(), "This PC".into(), 0, None, false);
        self.c_row = None;
        for dr in &d {
            let loc = dr.path.as_ref().map_or("C:\\".to_string(), |p| drives::to_windows(p, &d));
            if dr.path.is_none() {
                // C: opens to its three folders (Users, Programs, Config).
                self.c_row = Some(nav.len());
                nav.push(NavItem { name: fsview::drive_name(dr).into(), icon: crate::filedialog::drive_icon(&icons, dr), location: loc.into(), indent: 1, expandable: true, expanded: self.c_open });
                paths.push(None);
                if self.c_open {
                    for (name, real) in drives::C_FOLDERS {
                        let real = PathBuf::from(real);
                        if real.is_dir() {
                            let x = has_subfolders(&real, self.show_hidden);
                            push(&mut nav, &mut paths, (*name).to_string(), folder_icon.clone(), drives::to_windows(&real, &d), 2, Some(real.clone()), x);
                            self.tree(&mut nav, &mut paths, &real, 3, &folder_icon, &d);
                        }
                    }
                }
                continue;
            }
            let x = dr.path.as_ref().is_some_and(|p| has_subfolders(p, self.show_hidden));
            push(&mut nav, &mut paths, fsview::drive_name(dr), crate::filedialog::drive_icon(&icons, dr), loc, 1, dr.path.clone(), x);
            if let Some(p) = &dr.path {
                self.tree(&mut nav, &mut paths, p, 2, &folder_icon, &d);
            }
        }
        self.nav_paths = paths;
        w.set_nav(ModelRc::new(VecModel::from(nav)));
    }

    /// The folders inside an opened folder of the tree, and theirs if open.
    fn tree(&self, nav: &mut Vec<NavItem>, paths: &mut Vec<Option<PathBuf>>, dir: &Path, indent: i32, icon: &Image, d: &[Drive]) {
        if !self.expanded.contains(dir) || indent > 24 {
            return;
        }
        for sub in subfolders(dir, self.show_hidden) {
            let x = has_subfolders(&sub, self.show_hidden);
            let name = sub.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let expanded = x && self.expanded.contains(&sub);
            nav.push(NavItem { name: name.into(), icon: icon.clone(), location: drives::to_windows(&sub, d).into(), indent, expandable: x, expanded });
            paths.push(Some(sub.clone()));
            self.tree(nav, paths, &sub, indent + 1, icon, d);
        }
    }

    fn nav_toggle(&mut self, i: usize) {
        if self.c_row == Some(i) {
            self.c_open = !self.c_open;
            return self.fill_nav();
        }
        let Some(Some(p)) = self.nav_paths.get(i).cloned() else { return };
        // Opened or closed by the person: it stays as they left it.
        self.auto_open.remove(&p);
        if !self.expanded.remove(&p) {
            self.expanded.insert(p);
        } else {
            // Closing a folder closes the ones inside it too.
            self.expanded.retain(|x| !x.starts_with(&p));
            self.auto_open.retain(|x| !x.starts_with(&p));
        }
        self.fill_nav();
    }

    fn view_text(&self) -> String {
        match &self.view {
            View::Bin => "Recycle Bin".into(),
            View::Loc(l) => l.display(&self.drives),
        }
    }

    fn go(&mut self, v: View) {
        self.history.truncate(self.pos + 1);
        self.history.push(v.clone());
        self.pos = self.history.len() - 1;
        self.view = v;
        self.search.clear();
        self.win().set_search("".into());
        self.load();
    }

    fn navigate_text(&mut self, t: &str) {
        if t.trim().eq_ignore_ascii_case("recycle bin") {
            return self.go(View::Bin);
        }
        // A network share (R13): opened as one of the person's drives, with
        // their domain sign-in first, else a name and password.
        if let Some((server, share, rest)) = drives::parse_unc(t) {
            return self.open_share(&format!("\\\\{server}\\{share}"), &rest, None);
        }
        match Loc::parse(t, &self.drives) {
            Some(Loc::Real(p)) if p.is_file() && crate::archive::is_archive(&p) => self.go(View::Loc(Loc::Archive(p, String::new()))),
            Some(Loc::Real(p)) if p.is_file() => {
                let _ = crate::open::open(&p);
            }
            // A drive a limited account may not use (the navigation pane):
            // ask, as double-clicking it does, rather than show it empty.
            Some(Loc::Real(p)) if fsview::limited_me() && self.drives.iter().any(|d| d.blocked && d.path.as_deref() == Some(p.as_path())) => {
                let d = self.drives.iter().find(|d| d.blocked && d.path.as_deref() == Some(p.as_path())).cloned().unwrap();
                let text = format!("{} needs an administrator before you can use it. Allow it until it's unplugged, or always (it goes on this computer's list of allowed drives)?", fsview::drive_name(&d));
                self.dialog("Use this drive", &text, &["Allow until it's unplugged", "Always allow this drive", "Cancel"], Ask::Allow(d.letter));
            }
            Some(l) => self.go(View::Loc(l)),
            None => self.message("File Explorer", &format!("Transom can't find '{t}'. Check the spelling and try again.")),
        }
    }

    fn step(&mut self, d: i32) {
        let p = self.pos as i32 + d;
        if p < 0 || p as usize >= self.history.len() {
            return;
        }
        self.pos = p as usize;
        self.view = self.history[self.pos].clone();
        self.load();
    }

    fn up(&mut self) {
        let up = match &self.view {
            View::Loc(l) => l.parent(&self.drives).map(View::Loc),
            View::Bin => None,
        };
        if let Some(v) = up {
            self.go(v);
        }
    }

    /// The mounted drives changed: the navigation pane follows, and This PC
    /// (or a folder on a drive that went) is read again.
    /// This PC's free space read again (space_timer), off the event loop: a
    /// failing USB disk is slow to answer. Shown only if it changed.
    fn read_space(&mut self) {
        if self.space_reading.swap(true, Ordering::Relaxed) {
            return;
        }
        let reading = self.space_reading.clone();
        std::thread::spawn(move || {
            let now = drives::list();
            reading.store(false, Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(move || {
                with(|e| {
                    let space = |d: &[Drive]| d.iter().map(|d| (d.letter, d.size, d.free / (1 << 20))).collect::<Vec<_>>();
                    if e.view == View::Loc(Loc::ThisPc) && space(&now) != space(&e.drives) {
                        e.drives = now;
                        e.drives_fresh = true;
                        e.reload_keep_selection();
                    }
                })
            });
        });
    }

    fn drives_changed(&mut self) {
        let now = drives::list();
        let key = |d: &[Drive]| d.iter().map(|d| (d.letter, d.label.clone(), d.path.clone())).collect::<Vec<_>>();
        if key(&now) == key(&self.drives) {
            return;
        }
        self.drives = now;
        self.fill_nav();
        let gone = match &self.view {
            View::Loc(Loc::Real(p)) => !p.exists(),
            _ => false,
        };
        if gone {
            self.go(View::Loc(Loc::ThisPc));
        } else if self.view == View::Loc(Loc::ThisPc) {
            self.reload_keep_selection();
        }
    }

    /// Reads the folder again.
    fn load(&mut self) {
        // Another folder: thumbnails being made for the last one stop.
        if self.thumbs_for.as_ref() != Some(&self.view) {
            self.thumbs_turn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.thumbs_asked.clear();
            self.thumbs_for = Some(self.view.clone());
            if self.thumbs.len() > 4000 {
                self.thumbs.clear();
            }
        }
        // The drives (their free space is read from each, which a failing
        // USB disk makes slow): for This PC, or the first time; otherwise
        // the drive watch keeps them up to date (drives_changed).
        if self.drives.is_empty() || (matches!(self.view, View::Loc(Loc::ThisPc)) && !self.drives_fresh) {
            self.drives = drives::list();
        }
        self.drives_fresh = false;
        if matches!(self.view, View::Loc(Loc::ThisPc)) {
            if self.space_timer.is_none() {
                let t = slint::Timer::default();
                t.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(5), || with(|e| e.read_space()));
                self.space_timer = Some(t);
            }
        } else {
            self.space_timer = None;
        }
        self.all = match &self.view {
            View::Bin => trash::list()
                .into_iter()
                .map(|t| Row { name: t.original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), loc: None, folder: t.folder, size: t.size, modified: None, drive: None, trash: Some(t) })
                .collect(),
            View::Loc(l) => match fsview::list(l, &self.drives, self.show_hidden) {
                Ok(v) => v.into_iter().map(|i| Row { name: i.name, loc: Some(i.loc), folder: i.folder, size: i.size, modified: i.modified, drive: i.drive, trash: None }).collect(),
                Err(e) => {
                    self.message("File Explorer", &format!("{e}."));
                    Vec::new()
                }
            },
        };
        // Follow changes in a real folder.
        self.watch = None;
        if let View::Loc(Loc::Real(p)) = &self.view {
            // Bursts of changes become one refresh.
            self.watch = smithay_client_toolkit_free::Watch::new(p, refresh_soon);
        }
        if let View::Bin = &self.view {
            self.watch = smithay_client_toolkit_free::Watch::new(&trash::dir().join("info"), refresh_soon);
        }
        // The tree opens down to the folder shown, and closes what it
        // opened for the folder before, as Windows' does.
        let shown = match &self.view {
            View::Loc(Loc::Real(p)) => Some(p.clone()),
            _ => None,
        };
        let roots: Vec<PathBuf> = fsview::user_folders().into_iter().map(|f| f.1).chain(self.drives.iter().filter_map(|d| d.path.clone())).collect();
        if follow(&mut self.expanded, &mut self.auto_open, shown.as_deref(), &roots) {
            self.fill_nav();
        }
        let w = self.win();
        let text = self.view_text();
        w.set_location(text.clone().into());
        let title = match &self.view {
            View::Loc(Loc::Real(p)) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(text),
            _ => text,
        };
        w.set_heading(format!("{title} - File Explorer").into());
        w.set_can_back(self.pos > 0);
        w.set_can_forward(self.pos + 1 < self.history.len());
        w.set_can_up(matches!(&self.view, View::Loc(l) if l.parent(&self.drives).is_some()));
        w.set_in_bin(self.view == View::Bin);
        w.set_in_archive(matches!(self.view, View::Loc(Loc::Archive(..))));
        w.set_this_pc(self.view == View::Loc(Loc::ThisPc));
        w.set_no_terminal(fsview::installed_only_me());
        // Inside an archive the first time: the tip (R14).
        w.set_show_archive_tip(matches!(self.view, View::Loc(Loc::Archive(..))) && transom_config::tips::should_show("archive"));
        self.anchor = None;
        self.fill();
    }

    fn reload_keep_selection(&mut self) {
        let chosen: Vec<String> = self.rows.iter().zip(&self.selected).filter(|(_, s)| **s).map(|(r, _)| r.name.clone()).collect();
        let keep = (self.pos, self.view.clone());
        self.load();
        // The tree shows this folder's folders too (a new folder made here
        // appeared there only once its drive was closed and opened again:
        // the Dell M4700).
        if matches!(&self.view, View::Loc(Loc::Real(_))) {
            self.fill_nav();
        }
        if keep.1 == self.view {
            for (i, r) in self.rows.iter().enumerate() {
                if chosen.contains(&r.name) {
                    self.selected[i] = true;
                }
            }
            self.show_rows();
        }
    }

    /// Filters and sorts the rows, then shows them.
    fn fill(&mut self) {
        let q = self.search.to_lowercase();
        let mut rows: Vec<Row> = self.all.iter().filter(|r| q.is_empty() || r.name.to_lowercase().contains(&q)).cloned().collect();
        let (col, desc) = self.sort;
        rows.sort_by(|a, b| {
            let o = match col {
                1 => a.modified.cmp(&b.modified),
                2 => kind(a).cmp(&kind(b)),
                3 => a.size.cmp(&b.size),
                _ => std::cmp::Ordering::Equal,
            }
            .then_with(|| fsview::natural_cmp(&a.name, &b.name));
            // Folders first whichever way names sort, as Explorer does.
            let o = if desc { o.reverse() } else { o };
            b.folder.cmp(&a.folder).then(o)
        });
        if self.view == View::Loc(Loc::ThisPc) {
            rows.sort_by_key(|r| r.drive.as_ref().map(|d| d.letter));
        }
        self.selected = vec![false; rows.len()];
        self.rows = rows;
        self.show_rows();
    }

    fn show_rows(&mut self) {
        let w = self.win();
        let icons = w.global::<Icons>();
        let (folder, file, text, _, _) = self.icons();
        let (script, picture) = (icons.get_script(), icons.get_picture());
        let cut: Vec<PathBuf> = file_clipboard().filter(|c| c.0).map(|c| c.1).unwrap_or_default();
        let mut wanted: Vec<PathBuf> = Vec::new();
        let model: Vec<FileRow> = self
            .rows
            .iter()
            .zip(&self.selected)
            .map(|(r, sel)| {
                let name = Path::new(&r.name);
                let icon = match (&r.drive, r.folder) {
                    (Some(d), _) => crate::filedialog::drive_icon(&icons, d),
                    (None, true) => folder.clone(),
                    // Large icons: a picture shows itself once its
                    // thumbnail is made (thumbs.rs); the picture icon till then.
                    _ if crate::photos::is_picture(name) => {
                        let path = r.path().filter(|p| self.icons_view && r.trash.is_none() && !thumbs::is_cache(p)).map(Path::to_path_buf);
                        match path.as_ref().and_then(|p| self.thumbs.get(p).filter(|t| t.0 == r.modified)) {
                            Some(t) => t.1.clone(),
                            None => {
                                if let Some(p) = path.filter(|p| !self.thumbs_asked.contains(p)) {
                                    wanted.push(p);
                                }
                                picture.clone()
                            }
                        }
                    }
                    _ if name.extension().is_some_and(|e| e.eq_ignore_ascii_case("qll")) => script.clone(),
                    _ if crate::open::mime_of(name) == "text/plain" => text.clone(),
                    _ => file.clone(),
                };
                let (used, space) = match &r.drive {
                    Some(d) if d.size > 0 => (1.0 - d.free as f32 / d.size as f32, format!("{} free of {}", fsview::size_text(d.free), fsview::size_text(d.size))),
                    _ => (-1.0, String::new()),
                };
                FileRow {
                    name: r.name.clone().into(),
                    kind: kind(r).into(),
                    modified: match &r.trash {
                        Some(t) => drives::to_windows(t.original.parent().unwrap_or(Path::new("/")), &self.drives),
                        None => r.modified.map(crate::time::date_time).unwrap_or_default(),
                    }
                    .into(),
                    // A drive not opened (waiting, or locked by BitLocker) has no size to show.
                    size: if r.drive.as_ref().is_some_and(|d| d.waiting) { SharedString::new() } else if r.drive.is_some() { fsview::size_text(r.drive.as_ref().unwrap().size).into() } else if r.folder { SharedString::new() } else { fsview::size_text(r.size).into() },
                    icon,
                    selected: *sel,
                    used,
                    space: space.into(),
                    cut: r.path().is_some_and(|p| cut.iter().any(|c| c == p)),
                }
            })
            .collect();
        w.set_rows(ModelRc::new(VecModel::from(model)));
        if !wanted.is_empty() {
            self.make_thumbs(wanted);
        }
        w.set_icons_view(self.icons_view);
        w.set_show_hidden(self.show_hidden);
        w.set_sort_column(self.sort.0);
        w.set_descending(self.sort.1);
        w.set_can_paste(file_clipboard().is_some() && matches!(self.view, View::Loc(Loc::Real(_))));
        self.status();
    }

    /// Makes pictures' thumbnails in a thread of its own, a few at a time
    /// shown as they come; it stops when another folder is shown.
    fn make_thumbs(&mut self, paths: Vec<PathBuf>) {
        use std::sync::atomic::Ordering;
        self.thumbs_asked.extend(paths.iter().cloned());
        let turn = self.thumbs_turn.clone();
        let mine = turn.load(Ordering::Relaxed);
        std::thread::spawn(move || {
            let mut batch = Vec::new();
            let mut last = std::time::Instant::now();
            for (n, p) in paths.iter().enumerate() {
                if turn.load(Ordering::Relaxed) != mine {
                    return;
                }
                let modified = std::fs::metadata(p).and_then(|m| m.modified()).ok();
                if let Some(px) = thumbs::make(p) {
                    batch.push((p.clone(), modified, px));
                }
                if !batch.is_empty() && (last.elapsed() > std::time::Duration::from_millis(250) || n + 1 == paths.len()) {
                    let done = std::mem::take(&mut batch);
                    last = std::time::Instant::now();
                    let turn = turn.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if turn.load(Ordering::Relaxed) != mine {
                            return;
                        }
                        with(move |e| {
                            // Kept to a few thousand (about 150 MB), however
                            // big the folder.
                            if e.thumbs.len() > 4000 {
                                e.thumbs.clear();
                            }
                            for (p, m, px) in done {
                                e.thumbs.insert(p, (m, Image::from_rgba8(px)));
                            }
                            e.show_rows();
                        });
                    });
                }
            }
        });
    }

    fn status(&self) {
        let n = self.rows.len();
        let sel: Vec<&Row> = self.rows.iter().zip(&self.selected).filter(|(_, s)| **s).map(|(r, _)| r).collect();
        let mut s = format!("{n} {}", if n == 1 { "item" } else { "items" });
        if !sel.is_empty() {
            s += &format!("    {} selected", sel.len());
            let files: u64 = sel.iter().filter(|r| !r.folder).map(|r| r.size).sum();
            if sel.iter().all(|r| !r.folder) {
                s += &format!("  {}", fsview::size_text(files));
            }
        }
        // A drive mounted read-only because it wasn't closed properly says
        // so, or a paste onto it would just fail.
        if let View::Loc(Loc::Real(p)) = &self.view {
            if let Some(d) = self.drives.iter().find(|d| d.needs_check && d.path.as_ref().is_some_and(|dp| p.starts_with(dp))) {
                s += &format!("    {}: is read-only: it wasn't closed properly. To write to it, right-click it in This PC and choose Check and repair.", d.letter);
            }
        }
        let w = self.win();
        w.set_status(s.into());
        w.set_has_selection(!sel.is_empty());
    }

    fn chosen(&self) -> Vec<usize> {
        self.selected.iter().enumerate().filter(|(_, s)| **s).map(|(i, _)| i).collect()
    }

    /// A row's full Windows-style path (`D:\\` for a drive, `C:\\Users\\...`
    /// for a file); None for the Recycle Bin's entries.
    fn windows_path(&self, r: &Row) -> Option<String> {
        if r.trash.is_some() {
            return None;
        }
        if let Some(d) = &r.drive {
            return Some(format!("{}:\\", d.letter));
        }
        r.path().map(|p| drives::to_windows(p, &self.drives))
    }

    fn chosen_paths(&self) -> Vec<PathBuf> {
        self.chosen().into_iter().filter_map(|i| self.rows[i].path().map(Path::to_path_buf)).collect()
    }

    fn click(&mut self, i: i32, ctrl: bool, shift: bool) {
        if i < 0 {
            self.selected.iter_mut().for_each(|s| *s = false);
            self.anchor = None;
        } else {
            let i = i as usize;
            // A click can arrive after the list was made shorter (a reload).
            if i >= self.selected.len() {
                return;
            }
            if shift && self.anchor.is_some_and(|a| a < self.selected.len()) {
                let a = self.anchor.unwrap();
                let (lo, hi) = (a.min(i), a.max(i));
                if !ctrl {
                    self.selected.iter_mut().for_each(|s| *s = false);
                }
                for j in lo..=hi {
                    self.selected[j] = true;
                }
            } else if ctrl {
                self.selected[i] = !self.selected[i];
                self.anchor = Some(i);
            } else {
                self.selected.iter_mut().for_each(|s| *s = false);
                self.selected[i] = true;
                self.anchor = Some(i);
            }
        }
        self.show_selection();
    }

    /// Shows a changed selection by changing only the rows whose selection
    /// changed. Replacing the whole list (show_rows) recreates every row,
    /// and a row made between the two clicks of a double-click never sees
    /// the double-click: folders didn't open (found on the HP dv6).
    fn show_selection(&mut self) {
        let w = self.win();
        let rows = w.get_rows();
        if rows.row_count() != self.selected.len() {
            return self.show_rows();
        }
        for (i, sel) in self.selected.iter().enumerate() {
            if let Some(mut r) = rows.row_data(i) {
                if r.selected != *sel {
                    r.selected = *sel;
                    rows.set_row_data(i, r);
                }
            }
        }
        self.status();
    }

    fn open(&mut self, i: usize) {
        let Some(r) = self.rows.get(i).cloned() else { return };
        if r.trash.is_some() {
            return self.properties();
        }
        // A BitLocker drive: its password or recovery key unlocks it,
        // read-only (transom-volumes, through authd).
        if let Some(d) = r.drive.as_ref().filter(|d| d.locked) {
            let text = format!("{} is locked with BitLocker. Enter its password, or its 48-digit recovery key (from the Microsoft account it was saved to, a printout or a USB drive). It opens read-only.", fsview::drive_name(&Drive { locked: false, waiting: false, ..d.clone() }));
            self.dialog("Unlock this drive", &text, &["Unlock", "Cancel"], Ask::Unlock(d.letter));
            let w = self.win();
            w.set_dialog_input("".into());
            w.set_dialog_secret(true);
            return;
        }
        // A removable drive a limited account may not use (R13): an
        // administrator allows it, until it's unplugged or always.
        if let Some(d) = r.drive.as_ref().filter(|d| d.blocked && fsview::limited_me()) {
            let text = format!("{} needs an administrator before you can use it. Allow it until it's unplugged, or always (it goes on this computer's list of allowed drives)?", fsview::drive_name(d));
            self.dialog("Use this drive", &text, &["Allow until it's unplugged", "Always allow this drive", "Cancel"], Ask::Allow(d.letter));
            return;
        }
        // A drive waiting to be opened (a USB drive with a Linux file
        // system): transom-volumes mounts it (authd: no password at the
        // computer), then it opens. One on a disk not approved yet (R13)
        // is approved by an administrator first (`transom mount` asks, on
        // the secure prompt).
        if let Some(d) = r.drive.as_ref().filter(|d| d.waiting) {
            let (l, w) = (d.letter, self.w.clone());
            std::thread::spawn(move || {
                let out = std::process::Command::new("transom").args(["mount", &l.to_string()]).stdin(std::process::Stdio::null()).output();
                let err = match out {
                    Ok(o) if o.status.success() => None,
                    Ok(o) => Some(String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string()),
                    Err(e) => Some(e.to_string()),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let _ = w;
                    with(move |e| {
                        e.load();
                        e.fill_nav();
                        match err {
                            Some(t) => e.message("File Explorer", &t),
                            None => e.go(View::Loc(Loc::Real(std::path::PathBuf::from(format!("{}/{l}", transom_config::drives::VOLUMES))))),
                        }
                    })
                });
            });
            return;
        }
        match r.loc {
            // An archive opens as a folder, here (R14).
            Some(Loc::Real(p)) if !r.folder && crate::archive::is_archive(&p) => self.go(View::Loc(Loc::Archive(p, String::new()))),
            Some(Loc::Archive(f, inner)) if !r.folder => self.open_from_archive(f, inner, r.size),
            Some(Loc::Real(p)) if !r.folder => {
                if let Err(e) = crate::open::open(&p) {
                    self.message("File Explorer", &e);
                }
            }
            Some(l) => self.go(View::Loc(l)),
            None => {}
        }
    }

    // ---- Menus, dialogs ---------------------------------------------------

    fn show_menu<S: AsRef<str>>(&mut self, items: Vec<(S, Option<Act>)>, x: f32, y: f32) {
        let w = self.win();
        let model: Vec<Choice> = items.iter().map(|(t, a)| Choice { text: t.as_ref().into(), enabled: a.is_some(), separator: t.as_ref().is_empty() }).collect();
        self.menu = items.into_iter().map(|(_, a)| a).collect();
        w.set_menu(ModelRc::new(VecModel::from(model)));
        w.set_menu_x(x);
        w.set_menu_y(y);
        w.set_menu_open(true);
    }

    /// The one folder chosen, if one folder alone is (and nothing else).
    fn chosen_folder(&self) -> Option<PathBuf> {
        let mut chosen = self.selected.iter().enumerate().filter(|(_, s)| **s).map(|(i, _)| i);
        let (Some(i), None) = (chosen.next(), chosen.next()) else { return None };
        self.rows.get(i).filter(|r| r.folder).and_then(|r| r.path()).filter(|p| p.is_dir()).map(Path::to_path_buf)
    }

    fn close_menu(&mut self) {
        self.win().set_menu_open(false);
    }

    fn row_menu(&mut self, i: usize, x: f32, y: f32) {
        if !self.selected.get(i).copied().unwrap_or(false) {
            self.click(i as i32, false, false);
        }
        let paste = file_clipboard().is_some().then_some(Act::Paste);
        // Items made at run time (a file's registered actions, Open with),
        // added after the first ones.
        let mut extra_items: Vec<(String, Option<Act>)> = Vec::new();
        let items: Vec<(&str, Option<Act>)> = match &self.view {
            View::Bin => vec![("Restore", Some(Act::Restore)), ("Delete permanently", Some(Act::Purge)), ("", None), ("Properties", Some(Act::Properties))],
            View::Loc(Loc::ThisPc) => {
                let mut v = vec![("Open", Some(Act::Open(i))), ("Open in new window", Some(Act::OpenInNew(i)))];
                match self.rows.get(i).and_then(|r| r.drive.as_ref()) {
                    // Not opened yet: only Open (it isn't mounted to eject or check).
                    Some(d) if d.locked => v.truncate(1),
                    Some(d) if d.waiting => v.truncate(1),
                    Some(d) if d.letter == 'C' => v.push(("Check and repair at next restart…", Some(Act::CheckDrive('C')))),
                    // A network drive (R13): disconnected, not ejected or checked.
                    Some(d) if d.network.is_some() => v.push(("Disconnect", Some(Act::Disconnect(d.letter)))),
                    Some(d) => {
                        v.push(("Eject", Some(Act::Eject(d.letter))));
                        v.push(("Check and repair…", Some(Act::CheckDrive(d.letter))));
                    }
                    None => {}
                }
                if let Some(d) = self.rows.get(i).and_then(|r| r.drive.as_ref()).filter(|d| !d.waiting) {
                    v.extend([("", None), ("Show folder sizes", Some(sizes_of_drive(d)))]);
                }
                v.extend([("", None), ("Copy as path", Some(Act::CopyPath)), ("", None), ("Properties", Some(Act::Properties))]);
                v
            }
            // Inside an archive (R14): read-only.
            View::Loc(Loc::Archive(f, _)) => {
                let f = f.clone();
                vec![("Open", Some(Act::Open(i))), ("", None), ("Copy", Some(Act::Copy)), ("", None), ("Extract all…", Some(Act::ExtractAll(f)))]
            }
            View::Loc(Loc::CRoot) => {
                let sizes = self.rows.get(i).and_then(|r| r.path()).map(|p| Act::FolderSizes(drives::to_windows(p, &self.drives), vec![p.to_path_buf()]));
                let mut v = vec![("Open", Some(Act::Open(i))), ("Open in new window", Some(Act::OpenInNew(i)))];
                if let Some(p) = self.rows.get(i).and_then(|r| r.path()).filter(|_| !fsview::installed_only_me()) {
                    v.push(("Open in Terminal", Some(Act::TerminalIn(p.to_path_buf()))));
                }
                v.extend([("", None), ("Copy", Some(Act::Copy)), ("Copy as path", Some(Act::CopyPath)), ("", None), ("Show folder sizes", sizes), ("", None), ("Properties", Some(Act::Properties))]);
                v
            }
            _ => {
                let folder = self.rows.get(i).is_some_and(|r| r.folder);
                let mut v = vec![("Open", Some(Act::Open(i)))];
                if folder {
                    v.push(("Open in new window", Some(Act::OpenInNew(i))));
                    // As Windows 11 has it, after Open in new window (not for
                    // a limited account, R13).
                    if let Some(p) = self.rows.get(i).and_then(|r| r.path()).filter(|_| !fsview::installed_only_me()) {
                        v.push(("Open in Terminal", Some(Act::TerminalIn(p.to_path_buf()))));
                    }
                }
                // A file: what Windows programs registered for its type
                // (Quill's Run, Edit with qupid, Check for errors), then
                // Open with: Notepad, the bottles' programs, apps for its type.
                if let Some(p) = self.rows.get(i).filter(|r| !r.folder).and_then(|r| r.path()).map(Path::to_path_buf) {
                    let home = fsview::home();
                    let types = transom_config::bottle::file_types_for(&home, &p);
                    let mut extra: Vec<(String, Option<Act>)> = Vec::new();
                    // A Windows program not installed: Open runs it where it
                    // is; Install copies it in for everyone (as before).
                    if crate::open::mime_of(&p) == "application/x-ms-dos-executable" && transom_config::bottle::owning(&p).is_none() {
                        extra.push(("Install…".into(), Some(Act::InstallProgram(p.clone()))));
                    }
                    // In trial mode (docs/security.md): the person can trust it.
                    if crate::open::mime_of(&p) == "application/x-ms-dos-executable" && transom_config::bottle::in_trial(&home, &p) {
                        extra.push(("Trust this program".into(), Some(Act::TrustProgram(p.clone()))));
                    }
                    // Quill for Transom's own: Check for errors (Open runs it).
                    let native = crate::open::mime_of(&p) == "text/x-quill" && std::path::Path::new("/usr/bin/quill").exists();
                    if native {
                        if std::path::Path::new("/usr/bin/qupid").exists() {
                            extra.push(("Edit with qupid".into(), Some(Act::QupidEdit(p.clone()))));
                        }
                        extra.push(("Check for errors".into(), Some(Act::QuillCheck(p.clone()))));
                    }
                    // A Windows program's actions for the type; beside a
                    // Transom program's, named as the Windows ones.
                    for t in types.iter().take(1) {
                        for verb in &t.verbs {
                            let label = if native { format!("{} (Windows)", verb.label) } else { verb.label.clone() };
                            extra.push((label, Some(Act::BottleVerb(p.clone(), verb.key.clone()))));
                        }
                    }
                    if let Some(np) = crate::shell::apps::load().into_iter().find(|a| a.id == "transom-notepad") {
                        extra.push(("Open with Notepad".into(), Some(Act::OpenWithApp(p.clone(), np))));
                    }
                    for b in transom_config::bottle::list().into_iter().flatten().take(6) {
                        extra.push((format!("Open with {}", b.name), Some(Act::OpenWithBottle(p.clone(), b.id.clone()))));
                    }
                    let mime = crate::open::mime_of(&p);
                    for app in crate::shell::apps::load().into_iter().filter(|a| a.mime.iter().any(|m| *m == mime) && a.id != "transom-notepad").take(3) {
                        extra.push((format!("Open with {}", app.name), Some(Act::OpenWithApp(p.clone(), app))));
                    }
                    extra_items = extra;
                }
                // Archives (R14), as Windows 11's menu has them.
                let archive = self.rows.get(i).filter(|r| !r.folder).and_then(|r| r.path()).filter(|p| crate::archive::is_archive(p)).map(Path::to_path_buf);
                if let Some(p) = archive {
                    v.push(("Extract all…", Some(Act::ExtractAll(p))));
                }
                v.push(("Compress to ZIP file", Some(Act::Compress)));
                v.extend([("", None), ("Cut", Some(Act::Cut)), ("Copy", Some(Act::Copy)), ("Copy as path", Some(Act::CopyPath))]);
                if folder {
                    v.push(("Paste", paste));
                }
                // The desktop's background, as Windows offers on pictures.
                let path = self.rows.get(i).and_then(|r| r.path().map(Path::to_path_buf));
                if let Some(p) = path {
                    if folder {
                        v.extend([("", None), ("Show folder sizes", Some(Act::FolderSizes(drives::to_windows(&p, &self.drives), vec![p.clone()])))]);
                        v.extend([("", None), ("Use for desktop slideshow", Some(Act::Wallpaper(Some(p))))]);
                    } else if is_picture(&p) {
                        v.extend([("", None), ("Set as desktop background", Some(Act::Wallpaper(Some(p))))]);
                    }
                }
                // File history's copies (docs/security.md), for the
                // people's own files when a backup drive is chosen.
                if let Some(p) = self.rows.get(i).and_then(|r| r.path().map(Path::to_path_buf)).filter(|p| p.starts_with("/users/")) {
                    if transom_config::security().backup_drive.is_some() {
                        v.extend([("", None), ("Previous versions…", Some(Act::PreviousVersions(p)))]);
                    }
                }
                v.extend([("", None), ("Rename", Some(Act::Rename)), ("Delete", Some(Act::Delete)), ("", None), ("Properties", Some(Act::Properties))]);
                v
            }
        };
        // The run-time items go after Open.
        // (Only files have them, and files have no Open in new window.)
        let mut all: Vec<(String, Option<Act>)> = Vec::new();
        for (t, a) in items {
            let open = matches!(a, Some(Act::Open(_)));
            all.push((t.to_string(), a));
            if open {
                all.append(&mut extra_items);
            }
        }
        all.append(&mut extra_items);
        self.show_menu(all, x, y);
    }

    /// Right-click on the navigation pane: what Windows offers there, for
    /// the folder or drive clicked (not the one shown).
    fn nav_menu(&mut self, i: usize, x: f32, y: f32) {
        let Some(item) = self.win().get_nav().row_data(i) else { return };
        let path = self.nav_paths.get(i).cloned().flatten();
        let mut items: Vec<(&str, Option<Act>)> = vec![("Open", Some(Act::NavOpen(i)))];
        if item.location != "Recycle Bin" {
            items.push(("Open in new window", Some(Act::NavOpenInNew(i))));
        }
        if let Some(p) = path.clone().filter(|p| p.is_dir() && !fsview::installed_only_me()) {
            items.push(("Open in Terminal", Some(Act::TerminalIn(p))));
        }
        if item.location == "Recycle Bin" {
            items.extend([("", None), ("Empty Recycle Bin", Some(Act::EmptyBin))]);
        }
        // C: (a view of Users, Programs and Config, with no folder of its
        // own): checked at the next restart; its Properties (it had neither).
        if self.c_row == Some(i) {
            let c = self.drives.iter().find(|d| d.letter == 'C').map(sizes_of_drive);
            items.extend([("", None), ("Check and repair at next restart…", Some(Act::CheckDrive('C'))), ("", None), ("Copy as path", Some(Act::NavCopyPath(i))), ("Show folder sizes", c), ("", None), ("Properties", Some(Act::DriveProperties('C')))]);
        }
        if let Some(p) = &path {
            let drive = self.drives.iter().find(|d| d.path.as_ref() == Some(p)).cloned();
            let readonly = self.drives.iter().any(|d| d.readonly && d.path.as_ref().is_some_and(|dp| p.starts_with(dp)));
            let paste = (file_clipboard().is_some() && !readonly).then(|| Act::NavPaste(p.clone()));
            items.extend([("", None), ("Paste", paste), ("Copy as path", Some(Act::NavCopyPath(i)))]);
            if let Some(d) = drive.clone().filter(|d| d.removable) {
                items.push(("Eject", Some(Act::Eject(d.letter))));
            }
            if let Some(d) = drive {
                items.push(("Check and repair…", Some(Act::CheckDrive(d.letter))));
            }
            items.extend([("", None), ("Show folder sizes", Some(Act::FolderSizes(drives::to_windows(p, &self.drives), vec![p.clone()])))]);
            items.extend([("", None), ("Properties", Some(Act::NavProperties(i)))]);
        }
        self.show_menu(items, x, y);
    }

    fn background_menu(&mut self, x: f32, y: f32) {
        if let View::Loc(Loc::Archive(f, _)) = &self.view {
            let f = f.clone();
            return self.show_menu(vec![("Extract all…", Some(Act::ExtractAll(f)))], x, y);
        }
        if !matches!(self.view, View::Loc(Loc::Real(_))) {
            return;
        }
        let paste = file_clipboard().is_some().then_some(Act::Paste);
        let here = match &self.view {
            View::Loc(Loc::Real(p)) => Some(Act::FolderSizes(drives::to_windows(p, &self.drives), vec![p.clone()])),
            _ => None,
        };
        let mut items = vec![("Paste", paste), ("", None), ("New folder", Some(Act::NewFolder)), ("Open in Terminal", Some(Act::Terminal)), ("", None), ("Show folder sizes", here), ("", None), ("Properties", Some(Act::Properties))];
        // No Terminal for a limited account (R13).
        if crate::fsview::installed_only_me() {
            items.retain(|(n, _)| *n != "Open in Terminal");
        }
        if !transom_ui::desktop().wallpaper.is_empty() {
            items.extend([("", None), ("Transom's own desktop background", Some(Act::Wallpaper(None)))]);
        }
        self.show_menu(items, x, y);
    }

    fn menu_chosen(&mut self, i: usize) {
        self.close_menu();
        let Some(a) = self.menu.get(i).cloned().flatten() else { return };
        match a {
            Act::Open(i) => self.open(i),
            Act::OpenInNew(i) => {
                if let Some(Loc::Real(p)) = self.rows.get(i).and_then(|r| r.loc.clone()) {
                    let _ = transom_ui::spawn("transom-explorer", &[&p.to_string_lossy()]);
                } else if let Some(l) = self.rows.get(i).and_then(|r| r.loc.clone()) {
                    let _ = transom_ui::spawn("transom-explorer", &[&l.display(&self.drives)]);
                }
            }
            Act::Cut => self.command("cut"),
            Act::Copy => self.command("copy"),
            Act::ExtractAll(f) => self.ask_extract(f),
            Act::Compress => self.compress(),
            Act::CopyPath => self.command("copy-path"),
            Act::FolderSizes(title, roots) => {
                if let Err(e) = sizes_window::open(title, roots) {
                    self.message("Folder sizes", &e);
                }
            }
            Act::NavCopyPath(i) => {
                let text = if self.c_row == Some(i) {
                    Some("C:\\".to_string())
                } else {
                    self.nav_paths.get(i).cloned().flatten().map(|p| drives::to_windows(&p, &self.drives))
                };
                if let Some(t) = text {
                    transom_ui::set_clipboard(&quoted_paths(&[t]));
                }
            }
            Act::Paste => {
                // Pasting onto a selected folder pastes into it.
                let into = self.chosen().first().and_then(|i| self.rows[*i].path().filter(|_| self.rows[*i].folder).map(Path::to_path_buf));
                self.paste(into);
            }
            Act::Rename => self.command("rename"),
            Act::Delete => self.command("delete"),
            Act::Properties => self.properties(),
            Act::NewFolder => self.command("new-folder"),
            Act::Terminal => self.command("terminal-here"),
            Act::TerminalIn(p) => open_terminal(&p),
            Act::Restore => self.command("restore"),
            Act::Purge => self.command("delete"),
            Act::Wallpaper(p) => {
                let value = p.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                if let Err(e) = transom_ui::set_desktop("wallpaper", &value) {
                    self.message("Desktop background", &e);
                }
            }
            Act::NavOpen(i) => {
                if let Some(n) = self.win().get_nav().row_data(i) {
                    self.navigate_text(&n.location);
                }
            }
            Act::NavOpenInNew(i) => {
                let target = match self.nav_paths.get(i).cloned().flatten() {
                    Some(p) => p.to_string_lossy().into_owned(),
                    None => self.win().get_nav().row_data(i).map(|n| n.location.to_string()).unwrap_or_default(),
                };
                let _ = transom_ui::spawn("transom-explorer", &[&target]);
            }
            Act::NavPaste(p) => self.paste(Some(p)),
            Act::QupidEdit(p) => {
                let _ = transom_ui::spawn("qupid", &[&p.to_string_lossy()]);
            }
            Act::QuillCheck(p) => {
                let _ = transom_ui::spawn("quill", &["--check", &p.to_string_lossy()]);
            }
            Act::TrustProgram(p) => {
                std::thread::spawn(move || {
                    let out = std::process::Command::new("transom-bottle").arg("trust").arg(&p).output();
                    let (ok, text) = match out {
                        Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr).trim_start_matches("transom-bottle: "))),
                        Err(e) => (false, e.to_string()),
                    };
                    let _ = std::process::Command::new("transom-notify").args(["--app", "Security", if ok { "Program trusted" } else { "Not trusted" }, text.trim()]).status();
                });
            }
            Act::PreviousVersions(p) => {
                let _ = transom_ui::spawn("transom-security", &["versions", &p.to_string_lossy()]);
            }
            Act::InstallProgram(p) => {
                if let Err(e) = crate::open::install(&p) {
                    self.message("Install", &e);
                }
            }
            Act::DriveProperties(l) => {
                if let Some(d) = self.drives.iter().find(|d| d.letter == l).cloned() {
                    self.drive_properties(&d);
                }
            }
            Act::NavProperties(i) => {
                let Some(p) = self.nav_paths.get(i).cloned().flatten() else { return };
                if let Some(d) = self.drives.iter().find(|d| d.path.as_ref() == Some(&p)).cloned() {
                    self.drive_properties(&d);
                } else {
                    let title = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| drives::to_windows(&p, &self.drives));
                    let icon = self.win().get_nav().row_data(i).map(|n| n.icon).unwrap_or_else(|| self.icons().0);
                    self.show_properties(title, icon, String::new(), Some(vec![p]));
                }
            }
            Act::EmptyBin => self.command("empty-bin"),
            Act::CheckDrive(l) => self.check_drive(l, false),
            Act::BottleVerb(p, key) => {
                let _ = transom_ui::spawn("transom-bottle", &["verb", &p.to_string_lossy(), &key]);
            }
            Act::OpenWithBottle(p, id) => {
                let _ = transom_ui::spawn("transom-bottle", &["open-with", &id, &p.to_string_lossy()]);
            }
            Act::OpenWithApp(p, app) => {
                let _ = crate::shell::apps::launch(&app, Some(&p.to_string_lossy()));
            }
            Act::Disconnect(l) => {
                let r = crate::fsview::authd_ask(&["net-unmount", &l.to_string()]);
                self.load();
                self.fill_nav();
                if let Err(e) = r {
                    self.message("File Explorer", &e);
                }
            }
            Act::Eject(l) => {
                // transom-volumes lets go of it (authd: no password at the computer).
                let w = self.w.clone();
                std::thread::spawn(move || {
                    let out = std::process::Command::new("transom").args(["eject", &l.to_string()]).stdin(std::process::Stdio::null()).output();
                    let text = match out {
                        Ok(o) if o.status.success() => format!("{l}: can be removed now."),
                        Ok(o) => String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string(),
                        Err(e) => e.to_string(),
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        let _ = w;
                        with(move |e| {
                            e.load();
                            e.fill_nav();
                            e.message("Eject", &text);
                        })
                    });
                });
            }
        }
    }

    fn dialog(&mut self, title: &str, text: &str, buttons: &[&str], ask: Ask) {
        let w = self.win();
        clear_sheet(&w);
        w.set_dialog_text(text.into());
        w.set_dialog_buttons(ModelRc::new(VecModel::from(buttons.iter().map(|b| SharedString::from(*b)).collect::<Vec<_>>())));
        w.set_dialog_title(title.into());
        self.ask = Some(ask);
    }

    fn message(&mut self, title: &str, text: &str) {
        self.dialog(title, text, &["OK"], Ask::Info);
    }

    fn answer(&mut self, i: usize) {
        let w = self.win();
        w.set_dialog_title("".into());
        let secret = w.get_dialog_input().to_string();
        w.set_dialog_input("".into());
        w.set_dialog_secret(false);
        w.set_dialog_plain(false);
        if let Some(c) = self.counting.take() {
            c.store(true, Ordering::Relaxed);
        }
        let Some(ask) = self.ask.take() else { return };
        match (ask, i) {
            (Ask::Delete(paths), 0) => {
                let mut errors = Vec::new();
                for p in paths {
                    let r = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
                    if let Err(e) = r {
                        errors.push(format!("{}: {}", p.file_name().unwrap_or_default().to_string_lossy(), fsview::plain_error(&e)));
                    }
                }
                self.after(errors);
            }
            (Ask::Repair(l), 0) => self.check_drive(l, true),
            (Ask::Unlock(l), 0) if !secret.is_empty() => self.unlock(l, secret),
            (Ask::Allow(l), i) if i < 2 => self.allow(l, i == 1),
            (Ask::NetUser(unc), 0) if !secret.trim().is_empty() => {
                let user = secret.trim().to_string();
                self.dialog("Enter network credentials", &format!("The password for {user} on {unc}."), &["OK", "Cancel"], Ask::NetPassword(unc, user));
                let w = self.win();
                w.set_dialog_input("".into());
                w.set_dialog_secret(true);
            }
            (Ask::NetPassword(unc, user), 0) => self.open_share(&unc, "", Some((user, secret))),
            (Ask::Extract(f), 0) => match drives::from_windows(secret.trim(), &self.drives) {
                Some(dest) if crate::archive::encrypted(&f) => self.ask_password(f, dest),
                Some(dest) => self.run_extract(f, dest, None),
                None => self.message("Extract compressed folder", &format!("'{}' isn't a folder Transom can extract to.", secret.trim())),
            },
            (Ask::ExtractPassword(f, dest), 0) => self.run_extract(f, dest, Some(secret)),
            (Ask::Conflict(paths, dest, moving), i) if i < 3 => {
                let mode = [ops::Conflict::Replace, ops::Conflict::Skip, ops::Conflict::KeepBoth][i];
                self.transfer(paths, dest, moving, mode);
            }
            (Ask::EmptyBin, 0) => {
                let errors: Vec<String> = trash::list().iter().filter_map(|t| trash::remove(t).err().map(|e| fsview::plain_error(&e))).collect();
                self.after(errors);
            }
            (Ask::Purge(entries), 0) => {
                let errors: Vec<String> = entries.iter().filter_map(|t| trash::remove(t).err().map(|e| fsview::plain_error(&e))).collect();
                self.after(errors);
            }
            _ => {}
        }
    }

    /// Opens a network share as a drive (an existing one of the person's,
    /// or mounted now) and goes to `rest` inside it. Without `creds` the
    /// person's Kerberos ticket is tried; refused, a name is asked for.
    fn open_share(&mut self, unc: &str, rest: &str, creds: Option<(String, String)>) {
        let existing = drives::list().into_iter().find(|d| d.network.as_ref().is_some_and(|n| n.unc.eq_ignore_ascii_case(unc)));
        let letter = match existing {
            Some(d) => Ok(d.letter.to_string()),
            None => {
                let (user, pw) = creds.clone().unwrap_or_default();
                let (dom, name) = user.split_once('\\').map_or((String::new(), user.clone()), |(d, n)| (d.to_string(), n.to_string()));
                crate::fsview::authd_ask(&["net-mount", "*", unc, &name, &dom, &pw])
            }
        };
        match letter {
            Ok(l) => {
                self.load();
                self.fill_nav();
                let mut p = PathBuf::from(format!("{}/{}", drives::VOLUMES, l.trim()));
                for part in rest.split('\\').filter(|x| !x.is_empty()) {
                    p.push(part);
                }
                self.go(View::Loc(Loc::Real(p)));
            }
            Err(e) if creds.is_none() && e.contains("access denied") => {
                self.dialog("Enter network credentials", &format!("Enter your name and password for {unc}. The name: DOMAIN\\name, or name."), &["Next", "Cancel"], Ask::NetUser(unc.to_string()));
                let w = self.win();
                w.set_dialog_input("".into());
                w.set_dialog_secret(false);
                // (R14: the name field was missing, as only password fields existed.)
                w.set_dialog_plain(true);
                w.set_dialog_hint("DOMAIN\\name".into());
            }
            Err(e) => self.message("File Explorer", &e),
        }
    }

    /// Asks for an administrator to allow a removable drive for limited
    /// accounts (authd, on the secure prompt), then opens it.
    fn allow(&mut self, letter: char, always: bool) {
        std::thread::spawn(move || {
            let l = letter.to_string();
            let r = crate::installer::request(&["drive-allow", &l, if always { "always" } else { "once" }]);
            let _ = slint::invoke_from_event_loop(move || {
                with(move |e| {
                    e.load();
                    e.fill_nav();
                    match r {
                        Ok(_) => e.go(View::Loc(Loc::Real(PathBuf::from(format!("{}/{letter}", transom_config::drives::VOLUMES))))),
                        Err(err) if err.contains("cancelled") => {}
                        Err(err) => e.message("Not allowed", &format!("{letter}: {err}")),
                    }
                });
            });
        });
    }

    /// Unlocks a BitLocker drive (authd and transom-volumes; the secret
    /// goes over authd's socket, never on a command line), then opens it.
    fn unlock(&mut self, letter: char, secret: String) {
        std::thread::spawn(move || {
            let l = letter.to_string();
            let r = crate::installer::request(&["drive-unlock", &l, &secret]);
            let _ = slint::invoke_from_event_loop(move || {
                with(move |e| {
                    e.load();
                    e.fill_nav();
                    match r {
                        Ok(_) => e.go(View::Loc(Loc::Real(PathBuf::from(format!("{}/{letter}", transom_config::drives::VOLUMES))))),
                        Err(err) => e.message("Not unlocked", &format!("{letter}: {err}")),
                    }
                });
            });
        });
    }

    fn after(&mut self, errors: Vec<String>) {
        self.reload_keep_selection();
        if !errors.is_empty() {
            let n = errors.len();
            let mut text = errors.into_iter().take(6).collect::<Vec<_>>().join("\n");
            if n > 6 {
                text += &format!("\n... and {} more", n - 6);
            }
            self.message("Some items couldn't be done", &text);
        }
    }

    // ---- Commands -----------------------------------------------------------

    fn command(&mut self, c: &str) {
        let dir = match &self.view {
            View::Loc(Loc::Real(p)) => Some(p.clone()),
            _ => None,
        };
        match c {
            "view" => {
                self.icons_view = !self.icons_view;
                self.show_rows();
            }
            "hidden" => {
                self.show_hidden = !self.show_hidden;
                self.load();
            }
            "terminal" | "terminal-here" if fsview::installed_only_me() => {}
            // The toolbar's button: in the folder chosen, when one folder
            // alone is (where people looked for it, R17),
            // else in the folder shown. The background's menu: always the
            // folder shown.
            "terminal" | "terminal-here" => {
                let chosen = (c == "terminal").then(|| self.chosen_folder()).flatten();
                if let Some(d) = chosen.or(dir) {
                    open_terminal(&d);
                }
            }
            "new-folder" => {
                let Some(d) = dir else { return };
                let mut p = d.join("New folder");
                let mut n = 2;
                while p.exists() {
                    p = d.join(format!("New folder ({n})"));
                    n += 1;
                }
                match std::fs::create_dir(&p) {
                    Ok(()) => {
                        let name = p.file_name().unwrap().to_string_lossy().into_owned();
                        self.load();
                        self.fill_nav();
                        if let Some(i) = self.rows.iter().position(|r| r.name == name) {
                            self.click(i as i32, false, false);
                            self.start_rename(i);
                        }
                    }
                    Err(e) => self.message("File Explorer", &format!("A new folder couldn't be made here: {}.", fsview::plain_error(&e))),
                }
            }
            // From an archive (R14): copied out first (Cut can't take from it).
            "cut" | "copy" if matches!(self.view, View::Loc(Loc::Archive(..))) => {
                if let (View::Loc(Loc::Archive(f, _)), "copy") = (self.view.clone(), c) {
                    self.copy_from_archive(f);
                }
            }
            "cut" | "copy" => {
                let paths = self.chosen_paths();
                if paths.is_empty() {
                    return;
                }
                let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
                let _ = std::fs::write(clipboard_file(), format!("{c}\n{text}\n"));
                transom_ui::set_clipboard(&text);
                self.show_rows();
            }
            "copy-path" => {
                let paths: Vec<String> = self.chosen().into_iter().filter_map(|i| self.windows_path(&self.rows[i])).collect();
                if !paths.is_empty() {
                    transom_ui::set_clipboard(&quoted_paths(&paths));
                }
            }
            "paste" => self.paste(None),
            "rename" => {
                if let Some(i) = self.chosen().first().copied() {
                    self.start_rename(i);
                }
            }
            "delete" | "delete-permanently" => {
                if self.view == View::Bin {
                    let entries: Vec<trash::Entry> = self.chosen().into_iter().filter_map(|i| self.rows[i].trash.clone()).collect();
                    if !entries.is_empty() {
                        let n = entries.len();
                        self.dialog("Delete permanently", &format!("Are you sure you want to delete {}? This can't be undone.", if n == 1 { "this item".to_string() } else { format!("these {n} items") }), &["Yes", "No"], Ask::Purge(entries));
                    }
                    return;
                }
                let paths = self.chosen_paths();
                if paths.is_empty() {
                    return;
                }
                let permanent = c == "delete-permanently" || paths.iter().any(|p| !trash::can_take(p));
                if permanent {
                    let n = paths.len();
                    let what = if n == 1 { format!("'{}'", paths[0].file_name().unwrap_or_default().to_string_lossy()) } else { format!("these {n} items") };
                    let why = if c == "delete-permanently" { "" } else { " This drive has no Recycle Bin." };
                    self.dialog("Delete permanently", &format!("Are you sure you want to permanently delete {what}?{why} This can't be undone."), &["Yes", "No"], Ask::Delete(paths));
                } else {
                    let errors: Vec<String> = paths.iter().filter_map(|p| trash::put(p).err().map(|e| format!("{}: {}", p.file_name().unwrap_or_default().to_string_lossy(), fsview::plain_error(&e)))).collect();
                    self.after(errors);
                }
            }
            "restore" => {
                let errors: Vec<String> = self.chosen().into_iter().filter_map(|i| self.rows[i].trash.clone()).filter_map(|t| trash::restore(&t).err().map(|e| fsview::plain_error(&e))).collect();
                self.after(errors);
            }
            "empty-bin" => {
                if !trash::list().is_empty() {
                    self.dialog("Empty Recycle Bin", "Are you sure you want to permanently delete everything in the Recycle Bin?", &["Yes", "No"], Ask::EmptyBin);
                }
            }
            _ => {}
        }
    }

    fn paste(&mut self, into: Option<PathBuf>) {
        let Some((cut, paths)) = file_clipboard() else { return };
        let dest = match (into, &self.view) {
            (Some(d), _) => d,
            (None, View::Loc(Loc::Real(p))) => p.clone(),
            _ => return,
        };
        self.put(paths, dest, cut);
        if cut {
            let _ = std::fs::remove_file(clipboard_file());
        }
    }

    /// Copies or moves items into a folder, asking first if names clash.
    fn put(&mut self, paths: Vec<PathBuf>, dest: PathBuf, cut: bool) {
        let clash = paths.iter().any(|p| p.parent() != Some(dest.as_path()) && p.file_name().is_some_and(|n| dest.join(n).exists()));
        if clash {
            self.dialog(
                "Replace or skip files",
                "The destination already has items with the same names. Folders are merged.\n\nSkip identical files: files already there with the same size and date are left; the rest are copied (this finishes a copy that stopped part-way).",
                &["Replace them", "Skip identical files", "Keep both"],
                Ask::Conflict(paths, dest, cut),
            );
        } else {
            self.transfer(paths, dest, cut, ops::Conflict::KeepBoth);
        }
    }

    // ---- Dragging ----------------------------------------------------------

    /// A drag starts from the selection (the item pressed is selected by
    /// then). Only files and folders of a real folder can be dragged.
    fn drag_begin(&mut self) -> bool {
        let paths = match self.view.clone() {
            View::Loc(Loc::Real(_)) => self.chosen_paths(),
            // Out of an archive (R14): a copy of the items, made now, so up
            // to 64 MB (more: Copy, or Extract all, which show progress).
            View::Loc(Loc::Archive(f, _)) => match self.copies_now(&f, 64 << 20) {
                Some(v) => v,
                None => return false,
            },
            _ => return false,
        };
        self.close_menu();
        if paths.is_empty() {
            return false;
        }
        let label = match paths.as_slice() {
            [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            many => format!("{} items", many.len()),
        };
        self.dragged = paths;
        let w = self.win();
        w.set_drag_label(label.into());
        w.set_drag_hint("".into());
        // The compositor's drag and drop from the start (R12): the drop may
        // be on another window, even one over this one, or another
        // program; this window hears of it again as files dragged over it.
        transom_ui::start_file_drag(w.window(), self.dragged.clone());
        self.out_drag = true;
        true
    }

    /// The folder (or the Recycle Bin) under the pointer, if the dragged
    /// items can go there.
    fn drop_target(&self) -> Option<DropTo> {
        let w = self.win();
        let row = w.get_drag_row();
        let nav = w.get_drag_nav();
        let to = if row >= 0 {
            let r = self.rows.get(row as usize)?;
            if r.folder {
                DropTo::Folder(r.path()?.to_path_buf())
            } else {
                // A file: the folder it is in (the folder shown), as on
                // Windows; for a drag from this list that is where it is.
                match &self.view {
                    View::Loc(Loc::Real(p)) => DropTo::Folder(p.clone()),
                    _ => return None,
                }
            }
        } else if nav >= 0 {
            match self.nav_paths.get(nav as usize)? {
                Some(p) => DropTo::Folder(p.clone()),
                None if w.get_nav().row_data(nav as usize).is_some_and(|n| n.location == "Recycle Bin") => DropTo::Bin,
                None => return None,
            }
        } else if w.get_drag_files() {
            // The list's empty part: the folder shown (for a drag from
            // another window; one from this list is already there).
            match &self.view {
                View::Loc(Loc::Real(p)) => DropTo::Folder(p.clone()),
                _ => return None,
            }
        } else {
            return None;
        };
        if let DropTo::Folder(dest) = &to {
            // Not into itself or one of its own folders, nor where it is.
            if self.dragged.iter().any(|p| dest.starts_with(p)) || self.dragged.iter().all(|p| p.parent() == Some(dest.as_path())) {
                return None;
            }
            if self.drives.iter().any(|d| d.readonly && d.path.as_ref().is_some_and(|dp| dest.starts_with(dp))) {
                return None;
            }
        }
        Some(to)
    }

    fn drag_moved(&mut self) {
        let w = self.win();
        if !w.get_dragging() {
            return;
        }
        let hint = match self.drop_target() {
            None => String::new(),
            Some(DropTo::Bin) => "Move to Recycle Bin".into(),
            Some(DropTo::Folder(dest)) => {
                let verb = if drop_moves(&self.dragged, &dest, w.get_drag_ctrl(), w.get_drag_shift()) { "Move" } else { "Copy" };
                let name = match self.drives.iter().find(|d| d.path.as_deref() == Some(dest.as_path())) {
                    Some(d) => fsview::drive_name(d),
                    None => dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| drives::to_windows(&dest, &self.drives)),
                };
                format!("{verb} to {name}")
            }
        };
        w.set_drag_hint(hint.into());
    }

    /// What a drop does where the pointer is, by Windows' rules. Ctrl and
    /// Shift count only for this window's own drag (the keyboard stays with
    /// the window a drag came from); the Recycle Bin takes only this
    /// window's own selection.
    fn external_action(&self) -> transom_ui::DropAction {
        let w = self.win();
        let (ctrl, shift) = if self.out_drag { (w.get_drag_ctrl(), w.get_drag_shift()) } else { (false, false) };
        match self.drop_target() {
            Some(DropTo::Folder(dest)) if drop_moves(&self.dragged, &dest, ctrl, shift) => transom_ui::DropAction::Move,
            Some(DropTo::Folder(_)) => transom_ui::DropAction::Copy,
            Some(DropTo::Bin) if self.out_drag => transom_ui::DropAction::Move,
            _ => transom_ui::DropAction::None,
        }
    }

    fn file_drag(&mut self, ev: transom_ui::FileDrag) -> transom_ui::DropAction {
        use transom_ui::FileDrag;
        let w = self.win();
        let mine = |win: &slint::Window| std::ptr::eq(win, w.window());
        match ev {
            FileDrag::Over { window, paths, x, y } if mine(window) => {
                if !paths.is_empty() || !self.in_drag {
                    self.dragged = paths.to_vec();
                    let label = match paths {
                        [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                        [] => String::new(),
                        many => format!("{} items", many.len()),
                    };
                    w.set_drag_label(label.into());
                }
                self.in_drag = true;
                if !self.out_drag {
                    w.set_drag_ctrl(false);
                    w.set_drag_shift(false);
                }
                w.set_drag_x(x);
                w.set_drag_y(y);
                w.set_dragging(!self.dragged.is_empty());
                self.drag_moved();
                if self.dragged.is_empty() { transom_ui::DropAction::None } else { self.external_action() }
            }
            FileDrag::Left { window } if mine(window) => {
                self.in_drag = false;
                if !self.out_drag {
                    self.dragged.clear();
                }
                w.set_dragging(false);
                w.set_drag_row(-1);
                w.set_drag_nav(-1);
                transom_ui::DropAction::None
            }
            FileDrag::Dropped { window, paths, .. } if mine(window) => {
                self.in_drag = false;
                self.dragged = paths.to_vec();
                let action = self.external_action();
                // Done while `dragging` is still set: the list's empty part
                // counts as a target only during a drag.
                if action == transom_ui::DropAction::None {
                    w.set_drag_row(-1);
                    w.set_drag_nav(-1);
                    self.dragged.clear();
                } else {
                    self.drag_drop();
                }
                w.set_dragging(false);
                action
            }
            FileDrag::Ended => {
                self.out_drag = false;
                if !self.in_drag {
                    self.dragged.clear();
                    w.set_dragging(false);
                    w.set_drag_row(-1);
                    w.set_drag_nav(-1);
                }
                transom_ui::DropAction::None
            }
            _ => transom_ui::DropAction::None,
        }
    }

    fn drag_drop(&mut self) {
        let w = self.win();
        let target = self.drop_target();
        let paths = std::mem::take(&mut self.dragged);
        let (ctrl, shift) = (w.get_drag_ctrl(), w.get_drag_shift());
        w.set_drag_row(-1);
        w.set_drag_nav(-1);
        match target {
            None => {}
            // The dragged items are the selection: deleted as the Delete key does.
            Some(DropTo::Bin) => self.command("delete"),
            Some(DropTo::Folder(dest)) => {
                let moving = drop_moves(&paths, &dest, ctrl, shift);
                self.put(paths, dest, moving);
            }
        }
    }

    /// Copies or moves in the background, with its own progress window.
    fn transfer(&mut self, paths: Vec<PathBuf>, dest: PathBuf, moving: bool, mode: ops::Conflict) {
        let cw = match CopyWindow::new() {
            Ok(cw) => cw,
            Err(e) => return self.message("File Explorer", &e.to_string()),
        };
        let what = match paths.as_slice() {
            [p] => format!("'{}'", p.file_name().unwrap_or_default().to_string_lossy()),
            v => format!("{} items", v.len()),
        };
        let verb = if moving { "Moving" } else { "Copying" };
        cw.set_heading(format!("{verb} {what} to {}", drives::to_windows(&dest, &self.drives)).into());
        cw.set_detail("Getting ready ...".into());
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = {
            let cancel = cancel.clone();
            let weak = cw.as_weak();
            move || {
                cancel.store(true, Ordering::Relaxed);
                if let Some(w) = weak.upgrade() {
                    w.set_cancelling(true);
                }
            }
        };
        cw.on_cancel(stop.clone());
        let weak_close = cw.as_weak();
        cw.window().on_close_requested(move || {
            // Once finished (with problems listed), the X closes it, as OK
            // does. While copying, closing cancels; the window goes when the
            // copy has stopped.
            if weak_close.upgrade().is_some_and(|w| w.get_finished()) {
                return slint::CloseRequestResponse::HideWindow;
            }
            stop();
            slint::CloseRequestResponse::KeepWindowShown
        });
        let weak = cw.as_weak();
        cw.on_ok(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
        });
        if let Err(e) = cw.show() {
            return self.message("File Explorer", &e.to_string());
        }
        // Finished windows (hidden) are let go.
        self.copies.retain(|c| c.0.window().is_visible());
        // The copy reports to `latest`; the window shows the latest state
        // five times a second (dropping reports instead could leave a stale
        // one showing while the copy waits on a slow file).
        let latest: Arc<std::sync::Mutex<Option<ops::Progress>>> = Arc::new(std::sync::Mutex::new(None));
        let timer = slint::Timer::default();
        let what_done = if moving { "moved" } else { "copied" };
        {
            let latest = latest.clone();
            let weak = cw.as_weak();
            let started = std::time::Instant::now();
            // (when, bytes done) a few seconds back, for the speed.
            let samples = RefCell::new(std::collections::VecDeque::<(std::time::Instant, u64)>::new());
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(200), move || {
                let Some(p) = latest.lock().unwrap().clone() else { return };
                let Some(w) = weak.upgrade() else { return };
                if p.counting {
                    w.set_progress(-1.0);
                    w.set_percent("".into());
                    w.set_stats("".into());
                    w.set_detail(format!("Counting: {} files, {} so far", group(p.files), fsview::size_text(p.total)).into());
                    return;
                }
                let now = std::time::Instant::now();
                let mut s = samples.borrow_mut();
                s.push_back((now, p.done));
                while s.len() > 2 && now.duration_since(s[0].0).as_secs_f64() > 5.0 {
                    s.pop_front();
                }
                let (t0, d0) = s[0];
                let secs = now.duration_since(t0).as_secs_f64();
                let speed = if secs > 0.5 { p.done.saturating_sub(d0) as f64 / secs } else { 0.0 };
                let frac = if p.total > 0 { (p.done as f64 / p.total as f64).min(1.0) } else { 0.0 };
                let mut stats = format!("{} of {} {what_done}", fsview::size_text(p.done), fsview::size_text(p.total));
                if speed > 0.0 {
                    stats += &format!(", {}/s", fsview::size_text(speed as u64));
                    if started.elapsed().as_secs() >= 3 {
                        stats += &format!(", {}", time_left(p.total.saturating_sub(p.done) as f64 / speed));
                    }
                }
                w.set_progress(frac as f32);
                w.set_percent(format!("{}% complete", (frac * 100.0).floor() as u32).into());
                w.set_stats(stats.into());
                w.set_detail(format!("File {} of {}: {}", group((p.files_done + 1).min(p.files)), group(p.files), p.current).into());
            });
        }
        self.copies.push((cw.clone_strong(), timer));
        let weak = cw.as_weak();
        std::thread::spawn(move || {
            let report = |p: &ops::Progress| {
                *latest.lock().unwrap() = Some(p.clone());
            };
            // The computer doesn't go to sleep for being idle while a copy
            // runs (Windows' copies keep it awake too); the screen still
            // turns off. Let go when the copy ends.
            let awake = transom_config::power::stay_awake(if moving { "File Explorer moving files" } else { "File Explorer copying files" });
            let errors = ops::transfer(&paths, &dest, moving, mode, &cancel, &report);
            drop(awake);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade() {
                    if errors.is_empty() {
                        let _ = w.hide();
                    } else {
                        let n = errors.len();
                        let mut text = format!("{n} {} couldn't be {what_done}:\n", if n == 1 { "item" } else { "items" });
                        // The list scrolls; a very long one is cut short.
                        text += &errors.iter().take(500).cloned().collect::<Vec<_>>().join("\n");
                        if n > 500 {
                            text += &format!("\n... and {} more", n - 500);
                        }
                        w.set_problems(text.into());
                        w.set_finished(true);
                        // Room for the list: the window grows (it keeps its
                        // size otherwise), up to a size that fits any screen.
                        let lines = (n.min(500) + 1) as f32;
                        let height = (150.0 + lines * 20.0).clamp(240.0, 460.0);
                        let size = w.window().size().to_logical(w.window().scale_factor());
                        w.window().set_size(slint::LogicalSize::new(size.width.max(520.0), size.height.max(height)));
                    }
                }
                with(|e| {
                    // Its timer stops with the copy.
                    for c in &e.copies {
                        if !c.0.window().is_visible() || c.0.get_finished() {
                            c.1.stop();
                        }
                    }
                    e.reload_keep_selection()
                });
            });
        });
    }

    // ---- Archives (R14) -------------------------------------------------------

    /// The chosen rows' paths inside the archive shown.
    fn archive_chosen(&self) -> Vec<String> {
        self.chosen().into_iter().filter_map(|i| match &self.rows[i].loc {
            Some(Loc::Archive(_, inner)) => Some(inner.clone()),
            _ => None,
        }).collect()
    }

    /// A fresh folder for copies taken out of an archive.
    fn archive_temp() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        crate::archive::temp_dir().join(N.fetch_add(1, Ordering::Relaxed).to_string())
    }

    /// The chosen items copied out now (for a drag), if they are small.
    fn copies_now(&mut self, f: &Path, limit: u64) -> Option<Vec<PathBuf>> {
        let chosen = self.archive_chosen();
        if chosen.is_empty() {
            return None;
        }
        let all = crate::archive::entries(f).ok()?;
        let size: u64 = all.iter().filter(|e| chosen.iter().any(|c| e.path == *c || e.path.starts_with(&format!("{c}/")))).map(|e| e.size).sum();
        if size > limit {
            self.message("File Explorer", "These items are too big to drag out of the compressed folder. Copy them (Ctrl+C) and paste them, or use Extract all.");
            return None;
        }
        match crate::archive::extract(f, &chosen, &Self::archive_temp(), None, true, &|_| {}, &|| false) {
            Ok(v) => Some(v),
            Err(e) => {
                self.message("File Explorer", &format!("These items can't be taken out: {e}. Use Extract all."));
                None
            }
        }
    }

    /// Copy (Ctrl+C) inside an archive: the items are copied out (with
    /// progress), then put on the clipboard to paste anywhere.
    fn copy_from_archive(&mut self, f: PathBuf) {
        let chosen = self.archive_chosen();
        if chosen.is_empty() {
            return;
        }
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let tmp = Self::archive_temp();
        let (f2, tmp2) = (f.clone(), tmp.clone());
        self.archive_job(format!("Copying from '{name}'"), move |report, stop| crate::archive::extract(&f2, &chosen, &tmp2, None, true, report, stop), move |e, r| match r {
            Ok(paths) => {
                let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
                let _ = std::fs::write(clipboard_file(), format!("copy\n{text}\n"));
                transom_ui::set_clipboard(&text);
                e.show_rows();
            }
            Err(err) => e.message("File Explorer", &format!("These items couldn't be copied out of '{name}': {err}. Use Extract all.")),
        });
    }

    /// Opens a file inside an archive: a copy of it is taken out (into the
    /// person's cache) and opened, as Windows does; the archive isn't
    /// changed by anything done to the copy.
    fn open_from_archive(&mut self, f: PathBuf, inner: String, size: u64) {
        let tmp = Self::archive_temp();
        let open = |e: &mut Explorer, r: Result<Vec<PathBuf>, String>| match r {
            Ok(v) => {
                if let Some(p) = v.first() {
                    if let Err(err) = crate::open::open(p) {
                        e.message("File Explorer", &err);
                    }
                }
            }
            Err(err) if err.contains("password") => e.message("File Explorer", "This file is protected by a password: use Extract all, which asks for it."),
            Err(err) => e.message("File Explorer", &format!("This file can't be opened: {err}.")),
        };
        // Small files at once; bigger ones with progress.
        if size < 32 << 20 {
            let r = crate::archive::extract(&f, std::slice::from_ref(&inner), &tmp, None, true, &|_| {}, &|| false);
            return open(self, r);
        }
        let name = inner.rsplit('/').next().unwrap_or(&inner).to_string();
        self.archive_job(format!("Opening '{name}'"), move |report, stop| crate::archive::extract(&f, &[inner], &tmp, None, true, report, stop), open);
    }

    /// Extract all: where to, as Windows asks (a folder of the archive's
    /// name beside it).
    fn ask_extract(&mut self, f: PathBuf) {
        let dest = drives::to_windows(&crate::archive::default_folder(&f), &self.drives);
        self.dialog("Extract compressed folder", "Files will be extracted to this folder:", &["Extract", "Cancel"], Ask::Extract(f));
        let w = self.win();
        w.set_dialog_input(dest.into());
        w.set_dialog_secret(false);
        w.set_dialog_plain(true);
        w.set_dialog_hint("C:\\Users\\...".into());
    }

    fn ask_password(&mut self, f: PathBuf, dest: PathBuf) {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.dialog("Password needed", &format!("'{name}' is protected by a password. Enter it to extract the files."), &["OK", "Cancel"], Ask::ExtractPassword(f, dest));
        let w = self.win();
        w.set_dialog_input("".into());
        w.set_dialog_secret(true);
    }

    fn run_extract(&mut self, f: PathBuf, dest: PathBuf, password: Option<String>) {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let heading = format!("Extracting '{name}' to {}", drives::to_windows(&dest, &self.drives));
        let (f2, d2, pw) = (f.clone(), dest.clone(), password.clone());
        self.archive_job(heading, move |report, stop| crate::archive::extract(&f2, &[], &d2, pw.as_deref(), false, report, stop), move |e, r| match r {
            // The files extracted, shown (Windows' "Show extracted files").
            Ok(_) => e.go(View::Loc(Loc::Real(dest))),
            // The password wasn't known before (some archives hide even
            // their list), or was wrong: asked (again).
            Err(err) if err.contains("password") => e.ask_password(f, dest),
            Err(err) => e.message("Extract compressed folder", &format!("'{name}' couldn't be extracted: {err}.")),
        });
    }

    /// Compress to ZIP file: a zip of the chosen items beside them, named
    /// after the first, then renamed in place as Windows lets you.
    fn compress(&mut self) {
        let View::Loc(Loc::Real(dir)) = self.view.clone() else { return };
        let items = self.chosen_paths();
        if items.is_empty() {
            return;
        }
        let zip = crate::archive::zip_name(&items, &dir);
        let name = zip.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let z2 = zip.clone();
        self.archive_job(format!("Compressing to '{name}'"), move |report, stop| crate::archive::compress(&items, &z2, report, stop).map(|_| Vec::new()), move |e, r| match r {
            Ok(_) => {
                e.load();
                if let Some(i) = e.rows.iter().position(|r| r.name == name) {
                    e.click(i as i32, false, false);
                    e.start_rename(i);
                }
            }
            Err(err) => e.message("Compress to ZIP file", &format!("The zip couldn't be made: {err}.")),
        });
    }

    /// Work on an archive in the background, with the copy window showing
    /// its progress and Cancel; `done` runs here when it ends.
    fn archive_job<W, D>(&mut self, heading: String, work: W, done: D)
    where
        W: FnOnce(&dyn Fn(&crate::archive::Progress), &dyn Fn() -> bool) -> Result<Vec<PathBuf>, String> + Send + 'static,
        D: FnOnce(&mut Explorer, Result<Vec<PathBuf>, String>) + Send + 'static,
    {
        let cw = match CopyWindow::new() {
            Ok(cw) => cw,
            Err(e) => return self.message("File Explorer", &e.to_string()),
        };
        cw.set_heading(heading.into());
        cw.set_detail("Getting ready ...".into());
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let cancel = cancel.clone();
            let weak = cw.as_weak();
            cw.on_cancel(move || {
                cancel.store(true, Ordering::Relaxed);
                if let Some(w) = weak.upgrade() {
                    w.set_cancelling(true);
                }
            });
        }
        let cancel2 = cancel.clone();
        cw.window().on_close_requested(move || {
            cancel2.store(true, Ordering::Relaxed);
            slint::CloseRequestResponse::KeepWindowShown
        });
        let _ = cw.show();
        self.copies.retain(|c| c.0.window().is_visible());
        let latest: Arc<std::sync::Mutex<Option<crate::archive::Progress>>> = Arc::new(std::sync::Mutex::new(None));
        let timer = slint::Timer::default();
        {
            let latest = latest.clone();
            let weak = cw.as_weak();
            timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(200), move || {
                let Some(p) = latest.lock().unwrap().clone() else { return };
                let Some(w) = weak.upgrade() else { return };
                let frac = if p.total_bytes > 0 { (p.done_bytes as f64 / p.total_bytes as f64).min(1.0) } else { 0.0 };
                w.set_progress(frac as f32);
                w.set_percent(format!("{}% complete", (frac * 100.0).floor() as u32).into());
                w.set_stats(format!("{} of {}", fsview::size_text(p.done_bytes), fsview::size_text(p.total_bytes)).into());
                w.set_detail(p.current.into());
            });
        }
        self.copies.push((cw.clone_strong(), timer));
        let weak = cw.as_weak();
        std::thread::spawn(move || {
            let report = |p: &crate::archive::Progress| *latest.lock().unwrap() = Some(p.clone());
            let stop = || cancel.load(Ordering::Relaxed);
            let awake = transom_config::power::stay_awake("File Explorer working on a compressed folder");
            let r = work(&report, &stop);
            drop(awake);
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = weak.upgrade() {
                    let _ = w.hide();
                }
                with(move |e| {
                    for c in &e.copies {
                        if !c.0.window().is_visible() {
                            c.1.stop();
                        }
                    }
                    // Cancelled: nothing more to say.
                    if matches!(&r, Err(err) if err == "cancelled") {
                        return e.reload_keep_selection();
                    }
                    done(e, r);
                });
            });
        });
    }

    /// Checks a drive (`transom admin drive check`, approved on the secure
    /// prompt), or repairs it, in the background; the result is shown, with
    /// Repair offered when a check found problems.
    pub(crate) fn check_drive(&mut self, letter: char, repair: bool) {
        let doing = if repair { "Repairing" } else { "Checking" };
        if letter == 'C' {
            // In use: checked and repaired at the next start (authd marks it).
            self.dialog("Check C:", "Asking for C: to be checked and repaired at the next restart ...", &[], Ask::Info);
        } else {
            self.dialog(&format!("{doing} {letter}:"), &format!("{doing} drive {letter}: ... It is closed meanwhile, and this can take a while on a large drive."), &[], Ask::Info);
        }
        let verb = if repair { "repair" } else { "check" };
        std::thread::spawn(move || {
            let out = std::process::Command::new("transom").args(["admin", "drive", verb, &letter.to_string()]).stdin(std::process::Stdio::null()).output();
            let (ok, text) = match out {
                Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().trim_start_matches("transom: ").to_string()),
                Err(e) => (false, e.to_string()),
            };
            let _ = slint::invoke_from_event_loop(move || {
                with(move |e| {
                    e.win().set_dialog_title("".into());
                    let problems = ok && !repair && text.lines().next().is_some_and(|l| l.contains("problems found"));
                    let title = if letter == 'C' { "Check C:".to_string() } else if repair { format!("Repair of {letter}:") } else { format!("Check of {letter}:") };
                    if problems {
                        e.dialog(&title, &text, &["Repair", "Close"], Ask::Repair(letter));
                    } else {
                        e.message(&title, &text);
                    }
                    e.load();
                    e.fill_nav();
                })
            });
        });
    }

    fn start_rename(&mut self, i: usize) {
        if !matches!(self.view, View::Loc(Loc::Real(_))) {
            return;
        }
        let w = self.win();
        w.set_rename_text(self.rows[i].name.clone().into());
        w.set_renaming(i as i32);
    }

    fn rename_done(&mut self, ok: bool) {
        let w = self.win();
        let i = w.get_renaming();
        w.set_renaming(-1);
        if !ok || i < 0 {
            return;
        }
        let Some(from) = self.rows.get(i as usize).and_then(|r| r.path().map(Path::to_path_buf)) else { return };
        let name = w.get_rename_text().trim().to_string();
        if name.is_empty() || name == self.rows[i as usize].name {
            return;
        }
        if name.contains('/') || name == "." || name == ".." {
            return self.message("Rename", "A file name can't contain '/'.");
        }
        let to = from.with_file_name(&name);
        if to.exists() && !to.to_string_lossy().eq_ignore_ascii_case(&from.to_string_lossy()) {
            return self.message("Rename", &format!("There is already an item called '{name}' here."));
        }
        if let Err(e) = std::fs::rename(&from, &to) {
            return self.message("Rename", &format!("'{}' couldn't be renamed: {}.", self.rows[i as usize].name, fsview::plain_error(&e)));
        }
        self.load();
        self.fill_nav();
        if let Some(j) = self.rows.iter().position(|r| r.name == name) {
            self.click(j as i32, false, false);
        }
    }

    fn properties(&mut self) {
        let chosen = self.chosen();
        let rows: Vec<Row> = chosen.iter().map(|i| self.rows[*i].clone()).collect();
        // The icon the row shows (a picture's thumbnail, a drive's own).
        let shown = |i: usize| self.win().get_rows().row_data(i).map(|r| r.icon);
        let (folder, file, ..) = self.icons();
        let icon = match chosen.as_slice() {
            [i] => shown(*i).unwrap_or(file),
            [] => folder,
            _ => file,
        };
        let (title, text, count) = match rows.as_slice() {
            [] => match &self.view {
                View::Loc(Loc::Real(p)) => (p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.view_text()), String::new(), Some(vec![p.clone()])),
                _ => return,
            },
            [r] if r.drive.is_some() => return self.drive_properties(&r.drive.clone().unwrap()),
            [r] if r.trash.is_some() => {
                let t = r.trash.as_ref().unwrap();
                (r.name.clone(), format!("Original location: {}\nDeleted: {}\nSize: {}", drives::to_windows(t.original.parent().unwrap_or(Path::new("/")), &self.drives), t.deleted, fsview::size_text(ops::size_of(&[trash::dir().join("files").join(&t.id)]))), None)
            }
            _ => {
                let paths: Vec<PathBuf> = rows.iter().filter_map(|r| r.path().map(Path::to_path_buf)).collect();
                let title = if rows.len() == 1 { rows[0].name.clone() } else { format!("{} items", rows.len()) };
                (title, String::new(), Some(paths))
            }
        };
        self.show_properties(title, icon, text, count);
    }

    /// A drive's sheet: its type and file system, and a ring of used space
    /// with the figures beside it.
    fn drive_properties(&mut self, d: &Drive) {
        let icon = crate::filedialog::drive_icon(&self.win().global::<Icons>(), d);
        self.show_properties(fsview::drive_name(d), icon, drive_text(d), None);
        let w = self.win();
        if d.size > 0 {
            let used = d.size.saturating_sub(d.free);
            w.set_prop_ring(ring_path(used as f64 / d.size as f64).into());
            let key = [("Used space", used, 1), ("Free space", d.free, 2), ("Capacity", d.size, 0)]
                .into_iter()
                .map(|(label, n, swatch)| PropLine { label: label.into(), value: format!("{} ({} bytes)", fsview::size_text(n), group(n)).into(), swatch })
                .collect::<Vec<_>>();
            w.set_prop_key(ModelRc::new(VecModel::from(key)));
        }
    }

    /// The Properties sheet: `text` ("Label: value" lines) as it is, or
    /// (with `count`) the sizes of those files and folders, counted in the
    /// background.
    fn show_properties(&mut self, title: String, icon: Image, text: String, count: Option<Vec<PathBuf>>) {
        let w = self.win();
        clear_sheet(&w);
        w.set_dialog_text("".into());
        w.set_dialog_buttons(ModelRc::new(VecModel::from(vec![SharedString::from("OK")])));
        w.set_prop_icon(icon);
        w.set_prop_name(title.clone().into());
        w.set_dialog_title(format!("{title} properties").into());
        self.ask = Some(Ask::Info);
        let Some(paths) = count else {
            w.set_properties(prop_lines(&text));
            return;
        };
        // The sheet shows at once; sizes fill in as a folder is counted
        // (a big folder took long enough that the click seemed lost).
        w.set_properties(prop_lines(&describe(&paths, &self.drives, ops::Count::default(), false)));
        let cancel = Arc::new(AtomicBool::new(false));
        self.counting = Some(cancel.clone());
        let drives = self.drives.clone();
        let weak = self.w.clone();
        std::thread::spawn(move || {
            let show = |c: ops::Count, done: bool| {
                let text = describe(&paths, &drives, c, done);
                let weak = weak.clone();
                let cancel = cancel.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(w) = weak.upgrade() {
                        w.set_properties(prop_lines(&text));
                    }
                });
            };
            let last = std::cell::Cell::new(std::time::Instant::now());
            let c = ops::count(&paths, &cancel, &|c| {
                if last.get().elapsed().as_millis() >= 200 {
                    last.set(std::time::Instant::now());
                    show(c, false);
                }
            });
            show(c, true);
        });
    }

    fn key(&mut self, text: &str, ctrl: bool, shift: bool) -> bool {
        use slint::platform::Key;
        let k = |key: Key| SharedString::from(key).to_string();
        let lower = text.to_lowercase();
        if !self.win().get_dialog_title().is_empty() {
            if text == k(Key::Escape) || text == k(Key::Return) {
                let n = slint::Model::row_count(&self.win().get_dialog_buttons());
                self.answer(if text == k(Key::Return) { 0 } else { n.saturating_sub(1) });
                return true;
            }
            return false;
        }
        match () {
            _ if text == k(Key::Return) => {
                if let Some(i) = self.chosen().first().copied() {
                    self.open(i);
                }
            }
            _ if text == k(Key::F2) => self.command("rename"),
            _ if text == k(Key::F5) => self.load(),
            _ if text == k(Key::Delete) => self.command(if shift { "delete-permanently" } else { "delete" }),
            _ if text == k(Key::Backspace) => self.step(-1),
            _ if text == k(Key::Escape) => {
                self.close_menu();
                self.click(-1, false, false);
            }
            _ if text == k(Key::UpArrow) || text == k(Key::DownArrow) => {
                let n = self.rows.len();
                if n == 0 {
                    return true;
                }
                let cur = self.anchor.unwrap_or(0) as i32;
                let next = if text == k(Key::UpArrow) { (cur - 1).max(0) } else { (cur + 1).min(n as i32 - 1) };
                self.click(next, false, false);
            }
            _ if ctrl && lower == "a" => {
                self.selected.iter_mut().for_each(|s| *s = true);
                self.show_rows();
            }
            _ if ctrl && shift && lower == "c" => self.command("copy-path"),
            _ if ctrl && lower == "c" => self.command("copy"),
            _ if ctrl && lower == "x" => self.command("cut"),
            _ if ctrl && lower == "v" => self.command("paste"),
            _ if ctrl && shift && lower == "n" => self.command("new-folder"),
            _ if ctrl && lower == "n" => {
                let _ = transom_ui::spawn("transom-explorer", &[&self.view_text()]);
            }
            _ => return false,
        }
        true
    }
}

fn kind(r: &Row) -> String {
    let item = fsview::Item { name: r.name.clone(), loc: r.loc.clone().unwrap_or(Loc::ThisPc), folder: r.folder, size: r.size, modified: r.modified, drive: r.drive.clone() };
    crate::filedialog::kind_of(&item)
}

/// Show folder sizes on a drive: its folder, or for C: (a view) the
/// folders it shows.
fn sizes_of_drive(d: &Drive) -> Act {
    let title = format!("{}:\\", d.letter);
    match &d.path {
        Some(p) => Act::FolderSizes(title, vec![p.clone()]),
        None => Act::FolderSizes(title, drives::C_FOLDERS.iter().map(|(_, r)| PathBuf::from(r)).collect()),
    }
}

/// Copy as path's text: each path in double quotes, one a line, as
/// Windows does (no line break after the last).
fn quoted_paths(paths: &[String]) -> String {
    paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join("\n")
}

/// A picture the desktop can show (PNG or JPEG).
fn is_picture(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A drive's Properties sheet.
fn drive_text(d: &Drive) -> String {
    if d.blocked && fsview::limited_me() {
        return "Type: Removable disk\nStatus: needs an administrator before limited accounts can use it. Open it to ask.".into();
    }
    if d.approval {
        return format!("Type: Local disk\nDisk: {}\nStatus: not approved on this computer yet. Open it: an administrator approves it, for everyone.", d.disk);
    }
    let mut text = format!("Type: {}\nFile system: {}", if d.removable { "Removable disk" } else { "Local disk" }, if d.fs.is_empty() { "ext4" } else { &d.fs });
    if d.locked {
        return text + "\nStatus: locked by BitLocker (open it to unlock it)";
    }
    if d.unlocked {
        text += "\nBitLocker: unlocked (read-only; Eject locks it again)";
    }
    if d.readonly {
        text += "\nRead-only: yes";
    }
    text
}

/// Empties the Properties sheet's parts (a question uses the same box).
fn clear_sheet(w: &ExplorerWindow) {
    w.set_properties(ModelRc::default());
    w.set_prop_name("".into());
    w.set_prop_ring("".into());
    w.set_prop_key(ModelRc::default());
}

/// "Label: value" lines as the sheet's rows (a line without ": " is a
/// value with no label).
fn prop_lines(text: &str) -> ModelRc<PropLine> {
    let v: Vec<PropLine> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| match l.split_once(": ") {
            Some((a, b)) => PropLine { label: a.into(), value: b.into(), swatch: 0 },
            None => PropLine { label: "".into(), value: l.into(), swatch: 0 },
        })
        .collect();
    ModelRc::new(VecModel::from(v))
}

/// The used-space arc on a 100 x 100 grid (radius 45 round the middle),
/// from the top, clockwise, for `share` (0 to 1) of the ring; empty for
/// nothing, a whole circle (two halves) for all of it.
fn ring_path(share: f64) -> String {
    let share = share.clamp(0.0, 1.0);
    if share < 0.0005 {
        return String::new();
    }
    if share > 0.9995 {
        return "M 50 5 A 45 45 0 1 1 50 95 A 45 45 0 1 1 50 5".into();
    }
    let a = share * std::f64::consts::TAU;
    let (x, y) = (50.0 + 45.0 * a.sin(), 50.0 - 45.0 * a.cos());
    format!("M 50 5 A 45 45 0 {} 1 {x:.2} {y:.2}", if share > 0.5 { 1 } else { 0 })
}

/// The folders directly inside `dir`, in name order.
fn subfolders(dir: &Path, hidden: bool) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| hidden || !fsview::is_hidden(&e.file_name().to_string_lossy()))
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    v.sort_by(|a, b| fsview::natural_cmp(&a.file_name().unwrap_or_default().to_string_lossy(), &b.file_name().unwrap_or_default().to_string_lossy()));
    v
}

/// Whether a folder has folders inside (for its arrow); only the first
/// thousand entries are looked at, so a huge folder doesn't hold the pane up.
/// The navigation tree following the folder shown (`shown`; None for This
/// PC, the Recycle Bin and the like): the folders above it, up to the
/// root it is in (a user folder or a drive), are opened and noted in `auto`
/// unless the person had opened them; those noted for an earlier folder
/// that aren't above this one are closed again. Folders the person opened
/// with their arrow are left as they are. Returns whether the tree changed.
fn follow(expanded: &mut std::collections::HashSet<PathBuf>, auto: &mut std::collections::HashSet<PathBuf>, shown: Option<&Path>, roots: &[PathBuf]) -> bool {
    let mut needed: Vec<PathBuf> = Vec::new();
    if let Some(p) = shown {
        if let Some(root) = roots.iter().filter(|r| p.starts_with(r) && p != r.as_path()).max_by_key(|r| r.components().count()) {
            let mut a = p.parent();
            while let Some(dir) = a {
                needed.push(dir.to_path_buf());
                if dir == root.as_path() {
                    break;
                }
                a = dir.parent();
            }
        }
    }
    let mut changed = false;
    let stale: Vec<PathBuf> = auto.iter().filter(|a| !needed.contains(a)).cloned().collect();
    for a in stale {
        auto.remove(&a);
        changed |= expanded.remove(&a);
    }
    for n in needed {
        if expanded.insert(n.clone()) {
            auto.insert(n);
            changed = true;
        }
    }
    changed
}

fn has_subfolders(dir: &Path, hidden: bool) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    rd.flatten().take(1000).any(|e| (hidden || !fsview::is_hidden(&e.file_name().to_string_lossy())) && e.file_type().map(|t| t.is_dir()).unwrap_or(false))
}

/// "12,345".
fn group(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, ch) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// "about 32 minutes left", as Windows words it.
fn time_left(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s {
        0..=4 => "a few seconds left".into(),
        5..=59 => format!("about {s} seconds left"),
        60..=119 => "about 1 minute left".into(),
        120..=3599 => format!("about {} minutes left", (s + 30) / 60),
        _ => {
            let (h, m) = (s / 3600, (s % 3600 + 30) / 60);
            let h_text = if h == 1 { "1 hour".to_string() } else { format!("{h} hours") };
            match m {
                0 | 60 => format!("about {h_text} left"),
                1 => format!("about {h_text} 1 minute left"),
                m => format!("about {h_text} {m} minutes left"),
            }
        }
    }
}

/// Size, counts and dates for the Properties sheet; `done` is false while
/// the folders are still being counted.
fn describe(paths: &[PathBuf], drives: &[Drive], c: ops::Count, done: bool) -> String {
    let mut lines = Vec::new();
    if let [p] = paths {
        lines.push(format!("Location: {}", drives::to_windows(p.parent().unwrap_or(Path::new("/")), drives)));
    }
    let more = if done { "" } else { " (counting ...)" };
    lines.push(format!("Size: {} ({} bytes){more}", fsview::size_text(c.bytes), group(c.bytes)));
    if paths.iter().any(|p| p.is_dir()) {
        lines.push(format!("Contains: {} files, {} folders{more}", group(c.files), group(c.folders)));
    }
    if let [p] = paths {
        if let Ok(m) = std::fs::metadata(p) {
            if let Ok(t) = m.modified() {
                lines.push(format!("Modified: {}", crate::time::date_time(t)));
            }
            if let Ok(t) = m.accessed() {
                lines.push(format!("Accessed: {}", crate::time::date_time(t)));
            }
            use std::os::unix::fs::PermissionsExt;
            lines.push(format!("Read-only: {}", if m.permissions().mode() & 0o222 == 0 { "yes" } else { "no" }));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn tree_closes_what_navigating_opened() {
        use std::collections::HashSet;
        use std::path::PathBuf;
        let p = |s: &str| PathBuf::from(s);
        let roots = vec![p("/h/Documents"), p("/h/Pictures"), p("/volumes/D")];
        let (mut ex, mut auto) = (HashSet::new(), HashSet::new());
        // Into Documents\a\b\c: Documents, a and b open.
        assert!(super::follow(&mut ex, &mut auto, Some(&p("/h/Documents/a/b/c")), &roots));
        assert_eq!(ex, HashSet::from([p("/h/Documents"), p("/h/Documents/a"), p("/h/Documents/a/b")]));
        // Up to a: b closes again, the rest stays.
        assert!(super::follow(&mut ex, &mut auto, Some(&p("/h/Documents/a")), &roots));
        assert_eq!(ex, HashSet::from([p("/h/Documents")]));
        // The person opens a with its arrow (as nav_toggle does): it stays
        // open when the list goes to Pictures, Documents doesn't.
        auto.remove(&p("/h/Documents/a"));
        ex.insert(p("/h/Documents/a"));
        assert!(super::follow(&mut ex, &mut auto, Some(&p("/h/Pictures/x")), &roots));
        assert_eq!(ex, HashSet::from([p("/h/Documents/a"), p("/h/Pictures")]));
        // This PC: what navigating opened closes; nothing else changes.
        assert!(super::follow(&mut ex, &mut auto, None, &roots));
        assert_eq!(ex, HashSet::from([p("/h/Documents/a")]));
        assert!(!super::follow(&mut ex, &mut auto, None, &roots));
        // A folder the person had open isn't taken over (and closed) by navigating.
        ex.insert(p("/volumes/D"));
        assert!(!super::follow(&mut ex, &mut auto, Some(&p("/volumes/D/y")), &roots));
        assert!(!super::follow(&mut ex, &mut auto, None, &roots));
        assert!(ex.contains(&p("/volumes/D")));
    }

    #[test]
    fn space_ring_arcs() {
        assert_eq!(super::ring_path(0.0), "");
        assert_eq!(super::ring_path(0.25), "M 50 5 A 45 45 0 0 1 95.00 50.00");
        assert_eq!(super::ring_path(0.75), "M 50 5 A 45 45 0 1 1 5.00 50.00");
        assert!(super::ring_path(1.0).matches(" A ").count() == 2);
    }

    #[test]
    fn copy_as_path_quotes_each_path_on_its_own_line() {
        assert_eq!(super::quoted_paths(&["C:\\Users\\robin\\a b.txt".into()]), "\"C:\\Users\\robin\\a b.txt\"");
        assert_eq!(super::quoted_paths(&["D:\\".into(), "D:\\x".into()]), "\"D:\\\"\n\"D:\\x\"");
    }

    #[test]
    fn drops_move_within_a_drive_and_copy_to_another() {
        use std::path::PathBuf;
        let d = std::env::temp_dir().join(format!("transom-drop-{}", std::process::id()));
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("a.txt"), "a").unwrap();
        let items = vec![d.join("a.txt")];
        assert!(super::drop_moves(&items, &d.join("sub"), false, false));
        assert!(!super::drop_moves(&items, &d.join("sub"), true, false));
        // Another file system (/proc stands in for a USB drive).
        assert!(!super::drop_moves(&items, &PathBuf::from("/proc"), false, false));
        assert!(super::drop_moves(&items, &PathBuf::from("/proc"), false, true));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn numbers_and_times_as_windows_words_them() {
        assert_eq!(super::group(0), "0");
        assert_eq!(super::group(1234), "1,234");
        assert_eq!(super::group(1234567), "1,234,567");
        assert_eq!(super::time_left(3.0), "a few seconds left");
        assert_eq!(super::time_left(42.0), "about 42 seconds left");
        assert_eq!(super::time_left(90.0), "about 1 minute left");
        assert_eq!(super::time_left(32.0 * 60.0), "about 32 minutes left");
        assert_eq!(super::time_left(3600.0 + 25.0 * 60.0), "about 1 hour 25 minutes left");
        assert_eq!(super::time_left(7200.0), "about 2 hours left");
    }
}

thread_local! {
    /// A refresh for the folder's changes is due.
    static REFRESH_DUE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The folder changed: one refresh 300 ms later for the whole burst (each
/// change used to start a timer of its own, so copying a thousand files in
/// read the folder a thousand times).
fn refresh_soon() {
    if REFRESH_DUE.with(|d| d.replace(true)) {
        return;
    }
    slint::Timer::single_shot(std::time::Duration::from_millis(300), || {
        REFRESH_DUE.with(|d| d.set(false));
        with(|e| e.reload_keep_selection());
    });
}

/// Transom's Terminal, started in `dir`.
fn open_terminal(dir: &Path) {
    let _ = std::process::Command::new("transom-terminal").arg("--dir").arg(dir).current_dir(dir).spawn().map(|mut c| std::thread::spawn(move || c.wait()));
}

//! transom-shell: the wallpaper, the taskbar, the start menu and the
//! flyouts that open from the taskbar (design 6).
//!
//! The compositor starts it and starts it again if it stops, so a fault
//! here never takes windows down with it. Each part is a layer-shell
//! surface; the window list and the Windows-key actions come from the
//! compositor (see toplevels.rs).

pub mod apps;
mod anticheat;
mod bluetooth;
mod clipboard;
mod emoji;
pub(crate) mod wifi;
mod index;
mod links;
mod notify;
mod printpdf;
mod status;
mod system;
pub mod toplevels;
mod tray;
pub mod widgets;
mod alarms;

use std::sync::atomic::Ordering;
use crate::{BtDevice, SoundOutput, WifiNet, ClipItem, ClipPanel, EmojiCell, ClockFlyout, Day, Icons, MenuEntry, Note, Osd, PopupMenu, QuickSettings, RunBox, SearchResult, StartApp, StartMenu, TaskApp, Taskbar, Toast, TrayItem, Wallpaper, SharingItem};
use apps::App;
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use toplevels::Win;
use transom_ui::{Anchor, KeyboardMode, Layer, LayerOptions, Role};

const TASKBAR_HEIGHT: u32 = 48;
const GAP: i32 = 12;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Flyout {
    Start,
    Clock,
    Quick,
    Menu,
    Run,
    /// The emoji panel and clipboard history (R15).
    Clip,
}

/// What a taskbar button stands for.
struct TaskEntry {
    key: String,
    app: Option<App>,
    windows: Vec<Win>,
}

#[derive(Clone)]
enum MenuAction {
    Launch(App),
    LaunchDiscrete(App),
    Pin(String),
    Unpin(String),
    PinStart(String),
    UnpinStart(String),
    Close(Vec<Win>),
    Tray(String, String, i32),
    /// A Windows program's bottle (its folder name in C:\Programs).
    Uninstall(String),
    /// A program and its arguments (the desktop's menu: Settings pages).
    Run(String, Vec<String>),
    /// Safely remove a drive (the tray's eject icon, R15).
    Eject(char),
    /// A desktop widget's menu (R16): the widget's id and the command
    /// (widgets.rs); no id: the desktop's own (the gallery).
    Widget(String, String),
}

/// The bottle an app entry belongs to: `bottle.<id>`, or
/// `bottle.<id>.<program>` for its folder's other programs (an id may hold
/// dots itself, so it is matched against the installed ones).
fn bottle_of(app_id: &str) -> Option<String> {
    let rest = app_id.strip_prefix("bottle.")?;
    transom_config::bottle::list().into_iter().flatten().map(|b| b.id).filter(|id| rest == id || rest.starts_with(&format!("{id}."))).max_by_key(|id| id.len())
}

/// A notification kept in the notification centre.
struct NoteData {
    id: u32,
    app: String,
    summary: String,
    body: String,
    time: SystemTime,
    actions: Vec<(String, String)>,
}

#[derive(Clone)]
enum Hit {
    App(App),
    File(PathBuf, bool),
    Run(String),
}

struct Shell {
    /// Shares running: (id, app, what), for the taskbar.
    sharing: Vec<(u32, String, String)>,
    wallpaper: Wallpaper,
    taskbar: Taskbar,
    start: StartMenu,
    clock: ClockFlyout,
    quick: QuickSettings,
    menu: PopupMenu,
    run: RunBox,
    clip: ClipPanel,
    /// The emoji list, the recently used ones, and which are shown.
    emoji_groups: Vec<&'static str>,
    emoji_all: Vec<emoji::Emoji>,
    emoji_recent: Vec<String>,
    emoji_shown: Vec<String>,
    toast: Toast,
    open: Option<Flyout>,
    apps: Vec<App>,
    /// Window classes no app owned when the app list was last read (it is
    /// read again when the start menu opens, and when a window of another
    /// class no app owns turns up: an app just installed).
    unowned: Vec<String>,
    icons: HashMap<String, Image>,
    /// When the person's own app entries last changed (their folder's
    /// time), as the apps were read: a site app whose icon was changed in
    /// Jalousie shows the new one in the taskbar.
    apps_stamp: Option<SystemTime>,
    entries: Vec<TaskEntry>,
    menu_actions: Vec<Option<MenuAction>>,
    hits: Vec<Hit>,
    month_offset: i32,
    clock_timer: Timer,
    notes: Vec<NoteData>,
    toast_id: Option<u32>,
    /// The sound outputs quick settings lists.
    outputs: Vec<system::Output>,
    toast_timer: Timer,
    unread: i32,
    bus: Option<zbus::blocking::Connection>,
    tray_items: Vec<tray::Item>,
    osd: Osd,
    osd_timer: Timer,
    /// From transom-powerd.
    power_state: system::Power,
    /// The speaker's volume and mute, if there is a sound server.
    volume: Option<(u32, bool)>,
    /// The Bluetooth adapter's object path, and whether it is on.
    bluetooth: Option<(String, bool)>,
    /// The system bus connection the pairing agent lives on.
    bt_conn: Option<zbus::blocking::Connection>,
    bt_devices: Vec<bluetooth::Device>,
    bt_timer: Timer,
    /// The system bus connection iwd's password agent lives on (made the
    /// first time quick settings opens), the Wi-Fi adapter and its networks.
    wifi_conn: Option<zbus::blocking::Connection>,
    wifi: Option<wifi::Adapter>,
    wifi_nets: Vec<wifi::Net>,
    wifi_timer: Timer,
    /// The wallpaper on each screen other than the main one (the taskbar
    /// is on the main screen only).
    other_walls: Vec<(String, Wallpaper)>,
    /// What the wallpapers show now: (glow, picture), so a settings change
    /// that touches neither redraws nothing.
    wall_shown: (String, String),
    /// The pictures of a slideshow folder, and its timer.
    slides: Vec<PathBuf>,
    slide_timer: Timer,
    /// Drives already said to need checking (by UUID), so each is said once.
    told_check: Vec<String>,
    /// The drives the tray's eject icon offers (R15): letter and name.
    ejectable: Vec<(char, String)>,
    /// An update installed unattended, ready at the next restart (R15):
    /// its version, while the tray offers Restart to finish updating.
    update_ready: Option<String>,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

/// A Wi-Fi or Bluetooth question is out (one at a time).
static ASKING_WIFI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ASKING_BT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs `f` on the shell. Slint callbacks call back into here, so the
/// borrow is never held while Slint runs (see `later`).
fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

/// Runs `f` on the shell once the current event is handled (callbacks fire
/// while the shell may already be borrowed).
/// Follows /run/transom/drives.ini (written by transom-volumes), so a drive
/// that can only be read is said as it comes.
fn watch_drives() {
    std::thread::spawn(|| {
        let Ok(dir) = std::ffi::CString::new("/run/transom") else { return };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE) } < 0 {
            return;
        }
        let _ = slint::invoke_from_event_loop(|| later(|s| s.drives_changed()));
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            let _ = slint::invoke_from_event_loop(|| later(|s| s.drives_changed()));
        }
    });
}

/// Follows the person's own app entries (`~/.local/share/applications`):
/// a site app given another icon in Jalousie shows it in the taskbar at
/// once, not at the next window that opens or closes.
fn watch_own_apps() {
    let Some(dir) = apps::own_entries_dir() else { return };
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        let Ok(dir) = std::ffi::CString::new(dir.into_os_string().into_encoded_bytes()) else { return };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE | libc::IN_DELETE) } < 0 {
            return;
        }
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            let _ = slint::invoke_from_event_loop(|| later(|s| s.rebuild_taskbar()));
        }
    });
}

/// Follows the layout the compositor publishes
/// ($XDG_RUNTIME_DIR/transom-displays.ini): when another screen becomes the
/// main one (Settings' Display page), the compositor moves the taskbar there
/// and the old main screen gets a wallpaper of its own.
fn watch_displays() {
    std::thread::spawn(|| {
        let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
        let Ok(dir) = std::ffi::CString::new(dir.as_encoded_bytes().to_vec()) else { return };
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE) } < 0 {
            return;
        }
        let mut main = main_screen();
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            if !String::from_utf8_lossy(&buf[..n as usize]).contains("transom-displays.ini") {
                continue;
            }
            let now = main_screen();
            if now.is_some() && now != main {
                main = now;
                let _ = slint::invoke_from_event_loop(|| later(|s| s.screens_changed()));
            }
        }
    });
}

fn later(f: impl FnOnce(&mut Shell) + 'static) {
    Timer::single_shot(Duration::ZERO, move || {
        with(f);
    });
}

pub(crate) fn windows_changed() {
    later(|s| s.rebuild_taskbar());
    widgets::windows_changed();
}

pub(crate) fn action(name: &str) {
    let name = name.to_string();
    later(move |s| match name.as_str() {
        "start" => s.toggle(Flyout::Start),
        "search" => {
            s.open_flyout(Flyout::Start);
        }
        "run" => s.open_flyout(Flyout::Run),
        "clipboard" => s.open_clip(1),
        "emoji" => s.open_clip(0),
        "notifications" => s.toggle(Flyout::Clock),
        "quick-settings" => s.toggle(Flyout::Quick),
        "volume-up" => s.change_volume("5%+"),
        "volume-down" => s.change_volume("5%-"),
        "volume-mute" => s.change_volume("mute"),
        "mic-mute" => s.change_volume("mic"),
        "brightness-up" => s.change_brightness("up"),
        "brightness-down" => s.change_brightness("down"),
        _ => {}
    });
}

/// A pairing question from the agent ("" when it has been answered).
pub(crate) fn bluetooth_question(_device: &str, question: &str) {
    let q = question.to_string();
    later(move |s| s.quick.set_bt_question(q.into()));
}

pub(crate) fn power_changed(p: system::Power) {
    later(move |s| s.power_changed(p));
}

pub(crate) fn power_event(line: &str) {
    let line = line.to_string();
    later(move |s| s.power_event(&line));
}

/// A share began or ended (the compositor's transom_sharing_v1).
pub(crate) fn sharing_started(id: u32, app: String, what: String) {
    later(move |s| {
        s.sharing.retain(|x| x.0 != id);
        s.sharing.push((id, app, what));
        s.show_sharing();
    });
}

pub(crate) fn sharing_stopped(id: u32) {
    later(move |s| {
        s.sharing.retain(|x| x.0 != id);
        s.show_sharing();
    });
}

pub(crate) fn close_flyouts() {
    later(|s| s.close_flyouts());
}

/// Installs an update (authd asks, on the secure prompt, and checks it) and
/// says how it went.
fn install_update(url: String) {
    let say = |summary: &str, body: String| {
        let n = notify::Incoming { id: 0x7570, app: "Transom".into(), summary: summary.into(), body, actions: Vec::new(), timeout: 0 };
        let _ = slint::invoke_from_event_loop(move || notification(n));
    };
    std::thread::spawn(move || match crate::software::run_quiet("transom", &["admin", "update", "install", &url]) {
        Ok(text) => say("The update is installed", text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("Restart to finish updating.").trim().to_string()),
        Err(e) if e.contains("cancelled") => {}
        Err(e) => say("The update wasn't installed", e),
    });
}

fn layer(layer: Layer, anchor: Anchor, size: (u32, u32), keyboard: KeyboardMode, namespace: &str) -> LayerOptions {
    LayerOptions { layer, anchor, size, exclusive_zone: 0, margin: (0, 0, 0, 0), keyboard, namespace: namespace.into(), output: None }
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    if !toplevels::bind() {
        return Err("this is the desktop shell, which transom-compositor starts; the compositor running here didn't let it in".into());
    }
    let mk = |e: slint::PlatformError| e.to_string();
    // An update found by the start-up check (docs/updates.md): said once,
    // a while after the desktop appears (the check may still be running).
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(90));
        let Ok(text) = std::fs::read_to_string(transom_config::updates::AVAILABLE) else { return };
        // Installed automatically (R15): the tray says so once it is ready.
        if transom_config::Config::load(std::path::Path::new(transom_config::DEFAULTS), Some(std::path::Path::new(transom_config::OVERRIDES))).is_ok_and(|c| c.config.updates.auto) {
            return;
        }
        let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default();
        let n = notify::Incoming {
            id: 0x7570,
            app: "Transom".into(),
            summary: format!("Transom {} is available", get("version")),
            body: "Click here to install it: an administrator is asked, and you can go on working meanwhile.".into(),
            actions: vec![(format!("transom-update:{}", get("url")), "Install".into())],
            timeout: 0,
        };
        // From this thread, through the event loop (its timers are the UI
        // thread's: called straight from here, nothing was ever shown).
        let _ = slint::invoke_from_event_loop(move || notification(n));
    });
    // Games with anti-cheat (R15): said once each, a while after sign-in
    // and then every hour (anticheat.rs).
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(120));
        let mut next = 0u32;
        loop {
            for (name, kind) in anticheat::new_finds() {
                let (summary, body) = anticheat::notice(&name, kind);
                next += 1;
                let n = notify::Incoming { id: 0x6163_0000 + next, app: "Games".into(), summary, body, actions: Vec::new(), timeout: 0 };
                let _ = slint::invoke_from_event_loop(move || notification(n));
            }
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    });
    // transom-guard (docs/security.md): a program the tripwire paused is
    // asked about in a window of its own (transom-security prompt); File
    // history's notices come as notifications. Reconnects if the guard
    // restarts.
    std::thread::spawn(|| {
        use std::io::{BufRead, Write};
        let mut asked: Vec<String> = Vec::new();
        let mut told: Vec<String> = Vec::new();
        loop {
            if let Ok(mut c) = std::os::unix::net::UnixStream::connect(transom_config::guard::SOCKET) {
                if c.write_all(b"watch\n").is_ok() {
                    for line in std::io::BufReader::new(c).lines().map_while(Result::ok) {
                        let f: Vec<&str> = line.split('\t').collect();
                        match f.as_slice() {
                            ["event", id, _, _, _, name, count, "frozen", ex] if !asked.contains(&id.to_string()) => {
                                asked.push(id.to_string());
                                eprintln!("transom-shell: the tripwire paused {name} (event {id}); asking");
                                let _ = transom_ui::spawn("transom-security", &["prompt", id, name, count, ex]);
                            }
                            ["notice", what, n] => {
                                let (summary, body) = match *what {
                                    "backup-overdue" => ("Plug in your backup drive".to_string(), format!("File history hasn't made a backup for {n} days.")),
                                    "backup-never" => ("Plug in your backup drive".to_string(), "File history hasn't made a backup yet.".to_string()),
                                    "backup-full" => ("The backup drive is full".to_string(), "File history couldn't make a backup even after removing old versions. Use a bigger drive, or free some space.".to_string()),
                                    _ => continue,
                                };
                                if told.contains(&line) {
                                    continue;
                                }
                                told.push(line.clone());
                                let n = notify::Incoming { id: 0x6668, app: "File history".into(), summary, body, actions: Vec::new(), timeout: 20_000 };
                                let _ = slint::invoke_from_event_loop(move || notification(n));
                            }
                            _ => {}
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(10));
        }
    });
    // The NVIDIA driver couldn't be used this start (transom-config's
    // nvidia.rs): said once, soon after the desktop appears.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let Ok(text) = std::fs::read_to_string(transom_config::nvidia::NOTICE) else { return };
        let n = notify::Incoming {
            id: 0x6e76,
            app: "Transom".into(),
            summary: "The NVIDIA driver isn't in use".into(),
            body: text.trim().to_string(),
            actions: Vec::new(),
            // Long enough to read; it stays in the notification centre after.
            timeout: 20_000,
        };
        let _ = slint::invoke_from_event_loop(move || {
            eprintln!("transom-desktop: notice: the NVIDIA driver isn't in use");
            notification(n);
        });
    });
    transom_ui::next_role(Role::Layer(LayerOptions { exclusive_zone: -1, ..layer(Layer::Background, Anchor::all(), (0, 0), KeyboardMode::None, "wallpaper") }));
    let wallpaper = Wallpaper::new().map_err(mk)?;
    wallpaper.on_pressed(close_flyouts);
    wallpaper.on_menu(|x, y| later(move |s| s.desktop_menu(None, x, y)));
    widgets::attach(&wallpaper, "main");
    // The Clock app's alarms and timers ring through the shell (R16).
    alarms::start();
    transom_ui::next_role(Role::Layer(LayerOptions {
        exclusive_zone: TASKBAR_HEIGHT as i32,
        ..layer(Layer::Top, Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT, (0, TASKBAR_HEIGHT), KeyboardMode::None, "taskbar")
    }));
    let taskbar = Taskbar::new().map_err(mk)?;
    let flyout = |ns: &str| Role::Layer(layer(Layer::Top, Anchor::BOTTOM, (600, 600), KeyboardMode::Exclusive, ns));
    transom_ui::next_role(flyout("start-menu"));
    let start = StartMenu::new().map_err(mk)?;
    transom_ui::next_role(flyout("clock"));
    let clock = ClockFlyout::new().map_err(mk)?;
    transom_ui::next_role(flyout("quick-settings"));
    let quick = QuickSettings::new().map_err(mk)?;
    transom_ui::next_role(flyout("menu"));
    let menu = PopupMenu::new().map_err(mk)?;
    transom_ui::next_role(flyout("run"));
    let run = RunBox::new().map_err(mk)?;
    transom_ui::next_role(flyout("clipboard"));
    let clip = ClipPanel::new().map_err(mk)?;
    transom_ui::next_role(Role::Layer(LayerOptions { margin: (0, GAP, GAP, 0), ..layer(Layer::Overlay, Anchor::BOTTOM | Anchor::RIGHT, (364, 112), KeyboardMode::None, "notification") }));
    let toast = Toast::new().map_err(mk)?;
    transom_ui::next_role(Role::Layer(LayerOptions {
        margin: (0, 0, TASKBAR_HEIGHT as i32 + 24, 0),
        ..layer(Layer::Overlay, Anchor::BOTTOM, (260, 48), KeyboardMode::None, "osd")
    }));
    let osd = Osd::new().map_err(mk)?;

    wire(&taskbar, &start, &clock, &quick, &menu, &run, &toast);
    wire_clip(&clip);
    if !clipboard::bind() {
        eprintln!("transom-shell: the compositor doesn't offer data control: no clipboard history");
    }
    links::start();
    wallpaper.show().map_err(mk)?;
    taskbar.show().map_err(mk)?;
    // Closed by the compositor (their screen went away): shown again once
    // there is a screen (restore_main; also from screens_changed).
    let restore_soon = || {
        Timer::single_shot(Duration::from_millis(500), || {
            with(|s| s.restore_main());
        });
        slint::CloseRequestResponse::HideWindow
    };
    wallpaper.window().on_close_requested(restore_soon);
    taskbar.window().on_close_requested(restore_soon);

    let shell = Shell {
        sharing: Vec::new(),
        wallpaper,
        taskbar,
        start,
        clock,
        quick,
        menu,
        run,
        clip,
        emoji_groups: emoji::all().0,
        emoji_all: emoji::all().1,
        emoji_recent: recent_emoji(),
        emoji_shown: Vec::new(),
        toast,
        open: None,
        apps: apps::load(),
        unowned: Vec::new(),
        icons: HashMap::new(),
        apps_stamp: None,
        entries: Vec::new(),
        menu_actions: Vec::new(),
        hits: Vec::new(),
        month_offset: 0,
        clock_timer: Timer::default(),
        notes: Vec::new(),
        toast_id: None,
        outputs: Vec::new(),
        toast_timer: Timer::default(),
        unread: 0,
        bus: notify::start(),
        tray_items: Vec::new(),
        osd,
        osd_timer: Timer::default(),
        power_state: system::Power::default(),
        volume: None,
        bluetooth: None,
        bt_conn: None,
        bt_devices: Vec::new(),
        bt_timer: Timer::default(),
        wifi_conn: None,
        wifi: None,
        wifi_nets: Vec::new(),
        wifi_timer: Timer::default(),
        other_walls: Vec::new(),
        wall_shown: (String::new(), String::new()),
        slides: Vec::new(),
        slide_timer: Timer::default(),
        told_check: Vec::new(),
        ejectable: Vec::new(),
        update_ready: None,
    };
    system::watch_power();
    watch_drives();
    watch_displays();
    watch_own_apps();
    // The screen reader, when the person has it start at sign-in (R14).
    // Not started again if the shell restarts while it runs.
    // Or it was on at the sign-in screen (TRANSOM_SCREEN_READER).
    let wanted = transom_config::access::load().screen_reader || std::env::var_os("TRANSOM_SCREEN_READER").is_some();
    if wanted && !crate::screen_reader::running() {
        let _ = transom_ui::spawn("transom-screen-reader", &["on"]);
    }
    index::refresh(Duration::from_secs(60));
    // Print to PDF: documents printed to it arrive here to be saved.
    printpdf::start();
    if !tray::start() {
        eprintln!("transom-shell: no session bus, or another tray is running: other programs' tray icons won't show");
    }
    SHELL.with(|s| *s.borrow_mut() = Some(shell));
    with(|s| {
        s.settings_changed();
        s.tick();
    });
    transom_ui::on_desktop_changed(|_| {
        later(|s| s.settings_changed());
    });
    transom_ui::on_screens_changed(|_| later(|s| s.screens_changed()));
    later(|s| s.screens_changed());
    slint::run_event_loop_until_quit().map_err(|e| e.to_string())
}

fn recent_file() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
    home.join(".local/share/transom/recent-emoji")
}

fn recent_emoji() -> Vec<String> {
    std::fs::read_to_string(recent_file()).unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).map(|l| l.trim().to_string()).collect()
}

fn save_recent_emoji(list: &[String]) {
    let p = recent_file();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, list.join("\n") + "\n");
}

/// A copied picture, small enough for the history's list.
fn thumbnail(png: &[u8]) -> Option<Image> {
    let img = image::load_from_memory(png).ok()?;
    let img = if img.width() > 340 || img.height() > 80 { img.thumbnail(340, 80) } else { img };
    let rgba = img.to_rgba8();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
    Some(Image::from_rgba8(buf))
}

/// Something new was copied: the history's list, if it is showing.
pub(crate) fn clipboard_changed() {
    later(|s| {
        if s.open == Some(Flyout::Clip) {
            s.fill_clips();
        }
    });
}

fn wire_clip(clip: &ClipPanel) {
    clip.on_done(|| later(|s| s.close_flyouts()));
    clip.on_search(|_| later(|s| s.fill_emoji()));
    clip.on_choose_group(|g| {
        later(move |s| {
            s.clip.set_group(g);
            s.fill_emoji();
        })
    });
    clip.on_pick_emoji(|i| later(move |s| s.pick_emoji(i as usize)));
    clip.on_pick_clip(|i| later(move |s| s.pick_clip(i as usize)));
    clip.on_pin_clip(|i| {
        later(move |s| {
            clipboard::pin(i as usize);
            s.fill_clips();
        })
    });
    clip.on_delete_clip(|i| {
        later(move |s| {
            clipboard::delete(i as usize);
            s.fill_clips();
        })
    });
    clip.on_clear_clips(|| {
        later(|s| {
            clipboard::clear();
            s.fill_clips();
        })
    });
    clip.on_turn_on(|on| {
        later(move |s| {
            let _ = transom_ui::set_desktop("clipboard_history", if on { "yes" } else { "no" });
            if !on {
                clipboard::forget_unpinned();
            }
            s.fill_clips();
        })
    });
}

/// Connects the components' callbacks to the shell.
fn wire(taskbar: &Taskbar, start: &StartMenu, clock: &ClockFlyout, quick: &QuickSettings, menu: &PopupMenu, run: &RunBox, toast: &Toast) {
    toast.on_activate(|| later(|s| s.toast_clicked()));
    toast.on_dismiss(|| later(|s| s.toast_dismissed()));
    taskbar.on_start_clicked(|| later(|s| s.toggle(Flyout::Start)));
    taskbar.on_app_dropped(|i, dx| later(move |s| s.taskbar_reorder(i as usize, dx)));
    taskbar.on_search_clicked(|| later(|s| s.toggle(Flyout::Start)));
    taskbar.on_clock_clicked(|| later(|s| s.toggle(Flyout::Clock)));
    taskbar.on_status_clicked(|| later(|s| s.toggle(Flyout::Quick)));
    taskbar.on_show_desktop(|| {
        later(|s| s.close_flyouts());
        toplevels::show_desktop();
    });
    taskbar.on_app_clicked(|i| later(move |s| s.app_clicked(i as usize)));
    taskbar.on_app_menu(|i, x| later(move |s| s.taskbar_menu(i as usize, x)));
    taskbar.on_stop_sharing(|id| toplevels::stop_sharing(id as u32));
    taskbar.on_tray_clicked(|i, right| later(move |s| s.tray_clicked(i as usize, right)));

    start.on_done(|| later(|s| s.close_flyouts()));
    start.on_search_changed(|q| {
        let q = q.to_string();
        later(move |s| s.search(&q));
    });
    start.on_launch_pinned(|i| later(move |s| s.launch_pinned(i as usize)));
    start.on_launch_all(|i| later(move |s| s.launch_index(i as usize)));
    start.on_open_result(|i| later(move |s| s.open_hit(i as usize)));
    start.on_app_menu(|id, x, y| {
        let id = id.to_string();
        later(move |s| s.start_menu_menu(&id, x, y));
    });
    start.on_power(|what| {
        let what = what.to_string();
        later(move |s| s.power(&what));
    });

    clock.on_done(|| later(|s| s.close_flyouts()));
    clock.on_month_by(|d| later(move |s| {
        s.month_offset += d;
        s.fill_calendar();
    }));
    clock.on_clear_all(|| later(|s| s.clear_notes()));
    clock.on_dismiss(|i| later(move |s| s.dismiss_note(i as usize)));
    clock.on_activate(|i| later(move |s| s.activate_note(i as usize)));

    quick.on_done(|| later(|s| s.close_flyouts()));
    // Night light (R15): off, or back to what it was (on, or its schedule).
    quick.on_set_night_light(|on| {
        let d = transom_ui::desktop();
        if on {
            let back = if d.night_light_last.is_empty() { "on".to_string() } else { d.night_light_last.clone() };
            let _ = transom_ui::set_desktop("night_light", &back);
        } else {
            if d.night_light != "off" {
                let _ = transom_ui::set_desktop("night_light_last", &d.night_light);
            }
            let _ = transom_ui::set_desktop("night_light", "off");
        }
    });
    quick.on_set_dark(|on| {
        let _ = transom_ui::set_desktop("theme", if on { "dark" } else { "light" });
    });
    quick.on_set_left(|on| {
        let _ = transom_ui::set_desktop("taskbar", if on { "left" } else { "centre" });
    });
    quick.on_set_touchpad_tap(|on| {
        let _ = transom_ui::set_desktop("touchpad_tap", if on { "yes" } else { "no" });
    });
    quick.on_set_touchpad_reverse(|on| {
        let _ = transom_ui::set_desktop("touchpad_reverse_scroll", if on { "yes" } else { "no" });
    });
    quick.on_set_touchpad_off_with_mouse(|on| {
        let _ = transom_ui::set_desktop("touchpad_off_with_mouse", if on { "yes" } else { "no" });
    });
    quick.set_has_touchpad(has_touchpad());
    quick.set_schemes(ModelRc::new(VecModel::from(transom_ui::SCHEMES.iter().filter_map(|s| transom_ui::scheme_colours(s.0).map(|c| c.0)).collect::<Vec<_>>())));
    quick.on_set_scheme(|i| {
        if let Some(s) = transom_ui::SCHEMES.get(i as usize) {
            let _ = transom_ui::set_desktop("scheme", s.0);
            let _ = transom_ui::set_desktop("accent", s.1);
        }
    });
    quick.on_set_taskbar_clear(|on| {
        let _ = transom_ui::set_desktop("taskbar_clear", if on { "yes" } else { "no" });
    });
    quick.on_power(|what| {
        let what = what.to_string();
        later(move |s| s.power(&what));
    });
    quick.on_set_output(|i| {
        later(move |s| {
            if let Some(o) = s.outputs.get(i as usize) {
                system::set_output(o.id);
                s.refresh_outputs();
                // Each output has its own volume.
                s.update_volume();
            }
        })
    });
    quick.on_set_volume(|v| later(move |s| s.change_volume(&v.to_string())));
    quick.on_toggle_mute(|| later(|s| s.change_volume("mute")));
    quick.on_set_brightness(|v| later(move |s| s.change_brightness(&v.to_string())));
    quick.on_set_profile(|p| {
        let p = p.to_string();
        later(move |s| {
            if let Ok(st) = system::power_request(&format!("profile {p}")) {
                s.power_changed(st);
            }
        });
    });
    quick.on_set_flight_mode(|on| {
        later(move |s| {
            if let Err(e) = system::set_flight_mode(on) {
                eprintln!("transom-shell: flight mode: {e}");
            }
            s.refresh_quick();
        })
    });
    quick.on_open_bluetooth(|| later(|s| s.open_bluetooth()));
    quick.on_back(|| later(|s| s.close_page(true)));
    quick.on_open_wifi(|| later(|s| s.open_wifi()));
    quick.on_open_vpn(|| {
        let _ = transom_ui::spawn("transom-settings", &["vpn"]);
        later(|s| s.close_flyouts());
    });
    quick.on_tip_done(|off| {
        if off { transom_config::tips::set_on(false) } else { transom_config::tips::dismiss("quick-settings") }
        later(|s| s.place_quick());
    });
    quick.on_set_wifi(|on| later(move |s| s.set_wifi(on)));
    quick.on_wifi_activate(|i| later(move |s| s.wifi_network(i as usize, None, false)));
    quick.on_wifi_forget(|i| later(move |s| s.wifi_network(i as usize, None, true)));
    quick.on_wifi_join(|i, pass| later(move |s| s.wifi_network(i as usize, Some(pass.to_string()), false)));
    quick.on_wifi_join_enterprise(|i, method, user, pass, domain| {
        let (method, user, pass, domain) = (method.to_string(), user.to_string(), pass.to_string(), domain.to_string());
        later(move |s| s.wifi_join_new(Some(i as usize), None, &method, user, pass, domain))
    });
    quick.on_wifi_join_hidden(|name, kind, user, pass, domain| {
        let (name, kind, user, pass, domain) = (name.to_string(), kind.to_string(), user.to_string(), pass.to_string(), domain.to_string());
        later(move |s| s.wifi_join_new(None, Some(name), &kind, user, pass, domain))
    });
    quick.on_bt_answer(bluetooth::answer);
    quick.on_bt_activate(|i| later(move |s| s.bluetooth_device(i as usize, false)));
    quick.on_bt_forget(|i| later(move |s| s.bluetooth_device(i as usize, true)));
    quick.on_set_bluetooth(|on| {
        later(move |s| {
            if let Some((path, _)) = s.bluetooth.clone() {
                if let Err(e) = system::set_bluetooth(&path, on) {
                    eprintln!("transom-shell: Bluetooth: {e}");
                }
            }
            s.refresh_quick();
        })
    });

    menu.on_done(|| later(|s| s.close_flyouts()));
    menu.on_chosen(|i| later(move |s| s.menu_chosen(i as usize)));

    run.on_done(|| later(|s| s.close_flyouts()));
    run.on_run(|| later(|s| s.run_command()));
}

pub(crate) fn notification(n: notify::Incoming) {
    later(move |s| s.notification(n));
}

pub(crate) fn close_notification(id: u32, reason: u32) {
    later(move |s| s.close_note(id, reason));
}

pub(crate) fn tray_changed(item: tray::Item) {
    later(move |s| {
        // Read after its program had gone (its removal came first): it
        // would have stayed as a blank icon that did nothing.
        if !tray::is_registered(&item.key) {
            s.tray_items.retain(|i| i.key != item.key);
            s.fill_tray();
            return;
        }
        match s.tray_items.iter_mut().find(|i| i.key == item.key) {
            Some(i) => *i = item,
            None => {
                s.tray_items.push(item);
                // The tray's tip (R13), the first time an icon appears.
                if transom_config::tips::should_show("tray") && !TRAY_TIP.with(|t| t.replace(true)) {
                    s.notification(notify::Incoming {
                        id: TRAY_TIP_ID,
                        app: "Tips".into(),
                        summary: "Tip: the tray".into(),
                        body: "Programs' icons sit at the right of the taskbar, beside quick settings. A program like Steam keeps running there after its window is closed: quit it from its icon's menu to close it fully. Click to dismiss this tip.".into(),
                        actions: vec![("transom-tip:tray".into(), "Got it".into())],
                        timeout: 0,
                    });
                }
            }
        }
        s.fill_tray();
    });
}

thread_local! {
    static STEAM_ICONS: RefCell<std::collections::HashMap<u64, Option<Image>>> = RefCell::new(std::collections::HashMap::new());
}

/// A Steam game's icon (R14): its window is `steam_app_NNNN`, which no
/// installed app claims unless Steam made a start-menu entry for it (the
/// Flatpak's often doesn't). Steam keeps each game's small icon in its
/// library cache: `appcache/librarycache/NNNN/<hash>.jpg` (the folder's
/// own files; the folders in it hold its banners), or `NNNN_icon.jpg`
/// in older Steam versions. Steam installed either way.
fn steam_icon(app: u64) -> Option<Image> {
    if let Some(i) = STEAM_ICONS.with(|c| c.borrow().get(&app).cloned()) {
        return i;
    }
    let home = crate::fsview::home();
    let mut found: Option<std::path::PathBuf> = None;
    for base in [home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/appcache/librarycache"), home.join(".local/share/Steam/appcache/librarycache"), home.join(".steam/steam/appcache/librarycache")] {
        let old = base.join(format!("{app}_icon.jpg"));
        if old.is_file() {
            found = Some(old);
            break;
        }
        if let Ok(rd) = std::fs::read_dir(base.join(app.to_string())) {
            let mut jpgs: Vec<(u64, std::path::PathBuf)> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("jpg"))).filter_map(|p| Some((std::fs::metadata(&p).ok()?.len(), p))).collect();
            jpgs.sort();
            if let Some((_, p)) = jpgs.into_iter().next() {
                found = Some(p);
                break;
            }
        }
    }
    let img = found.and_then(|p| image::open(p).ok()).map(|i| {
        let rgba = i.thumbnail(64, 64).to_rgba8();
        Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
    });
    STEAM_ICONS.with(|c| c.borrow_mut().insert(app, img.clone()));
    img
}

/// The tray tip's notification (one of the desktop's own).
const TRAY_TIP_ID: u32 = u32::MAX - 7;

thread_local! {
    static TRAY_TIP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn tray_removed(key: &str) {
    let key = key.to_string();
    later(move |s| {
        s.tray_items.retain(|i| i.key != key);
        s.fill_tray();
    });
}

pub(crate) fn tray_menu(key: String, path: String, items: Vec<tray::MenuItem>) {
    later(move |s| s.show_tray_menu(key, path, items));
}

impl Shell {
    /// The taskbar's sharing signs: "Jalousie: Screen 1" with Stop each.
    fn show_sharing(&mut self) {
        let model: Vec<SharingItem> = self
            .sharing
            .iter()
            .map(|(id, app, what)| SharingItem { id: *id as i32, text: sharing_text(app, what).into() })
            .collect();
        self.taskbar.set_sharing(crate::rows::update(self.taskbar.get_sharing(), model, |a, b| a.id == b.id));
    }

    /// The screen's size (the wallpaper covers it all).
    /// The screen's size in logical pixels, which layer positions are given
    /// in. (It was the physical size: at 125% the taskbar's menu went below
    /// the screen's bottom, its height came out negative and the shell
    /// crashed, found on the Dell M4700.)
    fn screen(&self) -> (i32, i32) {
        let w = self.wallpaper.window();
        let s = w.size().to_logical(w.scale_factor());
        if s.width > 0.0 && s.height > 0.0 { (s.width.round() as i32, s.height.round() as i32) } else { (1280, 800) }
    }

    fn icon(&mut self, app: &App) -> Image {
        // Kept by app and icon: an app given another icon shows it.
        let key = format!("{}\n{}", app.id, app.icon);
        if let Some(i) = self.icons.get(&key) {
            return i.clone();
        }
        let icons = self.taskbar.global::<Icons>();
        // Transom's own apps carry their icons inside the program.
        let img = match app.id.as_str() {
            "transom-notepad" => icons.get_notepad(),
            "transom-calculator" => icons.get_calculator(),
            "transom-clock" => icons.get_clock(),
            "transom-speakers" => icons.get_speakers(),
            "transom-explorer" => icons.get_explorer(),
            "transom-terminal" => icons.get_terminal(),
            "transom-taskmgr" => icons.get_taskmgr(),
            "transom-software" => icons.get_software(),
            "transom-photos" => icons.get_photos(),
            "transom-snip" => icons.get_photos(),
            "transom-media" => icons.get_videos(),
            "transom-scan" => icons.get_scan(),
            "transom-settings" => icons.get_settings(),
            "transom-installer" => icons.get_disc(),
            // Jalousie is part of Transom: its icon takes the scheme's
            // accent too (the maintainer, on the Dell M4700), and so do
            // sites installed as apps that show Jalousie's icon.
            _ if app.id == "jalousie" || app.icon == "jalousie" => apps::icon_path(&app.icon)
                .and_then(|p| std::fs::read_to_string(&p).ok().and_then(|svg| crate::scheme_icons::themed(&svg)).or_else(|| Image::load_from_path(&p).ok()))
                .unwrap_or_else(|| icons.get_app()),
            _ => apps::icon_path(&app.icon).and_then(|p| Image::load_from_path(&p).ok()).unwrap_or_else(|| icons.get_app()),
        };
        self.icons.insert(key, img.clone());
        img
    }

    fn find_app(&self, id: &str) -> Option<App> {
        self.apps.iter().find(|a| a.id == id).cloned()
    }

    fn settings_changed(&mut self) {
        let d = transom_ui::desktop();
        self.taskbar.set_centre(!d.taskbar_left);
        self.taskbar.set_clear(d.taskbar_clear);
        self.quick.set_taskbar_clear(d.taskbar_clear);
        self.quick.set_scheme(transom_ui::SCHEMES.iter().position(|s| s.0 == d.scheme).map_or(-1, |i| i as i32));
        self.show_wallpaper(&d);
        self.quick.set_dark_mode(d.theme == transom_ui::Theme::Dark);
        self.quick.set_night_light(d.night_light != "off");
        self.quick.set_taskbar_left(d.taskbar_left);
        self.quick.set_touchpad_tap(d.touchpad_tap);
        self.quick.set_touchpad_reverse(d.touchpad_reverse_scroll);
        self.quick.set_touchpad_off_with_mouse(d.touchpad_off_with_mouse);
        // Transom's own icons (start button, its apps) in the scheme's accent.
        crate::scheme_icons::apply(&self.taskbar.global::<Icons>(), &self.taskbar.global::<crate::Brand>());
        self.icons.clear();
        self.rebuild_taskbar();
        self.fill_start();
    }

    // ---- The taskbar ----------------------------------------------------

    fn rebuild_taskbar(&mut self) {
        if self.apps_stamp != apps::own_entries_changed() {
            self.reload_apps();
        }
        let d = transom_ui::desktop();
        let unknown: Vec<String> = toplevels::windows().iter().map(|w| w.info.app_id.clone()).filter(|id| !id.is_empty() && !self.apps.iter().any(|a| apps::owns_window(a, id))).collect();
        if unknown.iter().any(|id| !self.unowned.contains(id)) {
            self.reload_apps();
            let still: Vec<String> = unknown.into_iter().filter(|id| !self.apps.iter().any(|a| apps::owns_window(a, id))).collect();
            self.unowned.extend(still);
        }
        let mut entries: Vec<TaskEntry> = Vec::new();
        for id in &d.pinned {
            if let Some(app) = self.find_app(id) {
                entries.push(TaskEntry { key: id.clone(), app: Some(app), windows: Vec::new() });
            }
        }
        for w in toplevels::windows() {
            if let Some(e) = entries.iter_mut().find(|e| e.app.as_ref().is_some_and(|a| apps::owns_window(a, &w.info.app_id)) || (e.app.is_none() && e.key == format!("window:{}", w.info.app_id))) {
                e.windows.push(w);
                continue;
            }
            let app = self.apps.iter().find(|a| apps::owns_window(a, &w.info.app_id)).cloned();
            let key = app.as_ref().map_or_else(|| format!("window:{}", w.info.app_id), |a| a.id.clone());
            entries.push(TaskEntry { key, app, windows: vec![w] });
        }
        let model: Vec<TaskApp> = entries
            .iter()
            .map(|e| TaskApp {
                key: e.key.clone().into(),
                name: e.app.as_ref().map(|a| a.name.clone()).or_else(|| e.windows.first().map(|w| w.info.title.clone())).unwrap_or_default().into(),
                icon: match &e.app {
                    Some(a) => self.icon(&a.clone()),
                    // A Steam game (R14): its icon from Steam's library.
                    None => e.key.strip_prefix("window:steam_app_").and_then(|n| n.parse::<u64>().ok()).and_then(steam_icon).unwrap_or_else(|| self.taskbar.global::<Icons>().get_app()),
                },
                windows: e.windows.len() as i32,
                active: e.windows.iter().any(|w| w.info.active),
                // A window of the app wants attention (not the one in front).
                attention: e.windows.iter().any(|w| w.info.attention && !w.info.active),
                pinned: d.pinned.contains(&e.key),
            })
            .collect();
        // The buttons as they are, for diagnosing (and the tests):
        // $XDG_RUNTIME_DIR/transom-taskbar.ini, one section per button.
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
            let text: String = entries
                .iter()
                .enumerate()
                .map(|(i, e)| format!("[button.{i}]\nkey = {}\npinned = {}\nwindows = {}\n\n", e.key, if d.pinned.contains(&e.key) { "yes" } else { "no" }, e.windows.len()))
                .collect();
            let path = std::path::Path::new(&dir).join("transom-taskbar.ini");
            let tmp = path.with_extension("ini.new");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
        self.entries = entries;
        self.taskbar.set_apps(crate::rows::update(self.taskbar.get_apps(), model, |a, b| a.key == b.key));
    }

    fn app_clicked(&mut self, i: usize) {
        self.close_flyouts();
        let Some(e) = self.entries.get(i) else { return };
        let Some(seat) = transom_ui::seat() else { return };
        if e.windows.is_empty() {
            if let Some(a) = &e.app {
                let _ = apps::launch(a, None);
            }
            return;
        }
        match e.windows.iter().position(|w| w.info.active && !w.info.minimized) {
            // The app's window is in front: clicking again minimises it,
            // or with several, brings the next one forward.
            Some(n) if e.windows.len() == 1 => e.windows[n].handle.set_minimized(),
            Some(n) => e.windows[(n + 1) % e.windows.len()].handle.activate(&seat),
            None => {
                let w = e.windows.iter().rev().find(|w| !w.info.minimized).unwrap_or(&e.windows[e.windows.len() - 1]);
                w.handle.activate(&seat);
            }
        }
    }

    /// A pinned app dragged along the taskbar `dx` pixels: it moves that
    /// many places (a button and its gap are 48 pixels), among the pinned
    /// apps (the maintainer, on the Dell M4700: the order couldn't be changed).
    fn taskbar_reorder(&mut self, i: usize, dx: f32) {
        let Some(key) = self.entries.get(i).map(|e| e.key.clone()) else { return };
        let mut pinned = transom_ui::desktop().pinned;
        let Some(from) = pinned.iter().position(|k| *k == key) else { return };
        let shift = (dx / 48.0).round() as i64;
        let to = (from as i64 + shift).clamp(0, pinned.len() as i64 - 1) as usize;
        if to == from {
            return;
        }
        let k = pinned.remove(from);
        pinned.insert(to, k);
        let _ = transom_ui::set_desktop("pinned", &pinned.join(", "));
    }

    fn taskbar_menu(&mut self, i: usize, x: f32) {
        let Some(e) = self.entries.get(i) else { return };
        let pinned = transom_ui::desktop().pinned.contains(&e.key);
        let mut items: Vec<(String, Option<MenuAction>)> = Vec::new();
        if let Some(a) = &e.app {
            items.push((a.name.clone(), Some(MenuAction::Launch(a.clone()))));
            items.push(if pinned { ("Unpin from taskbar".into(), Some(MenuAction::Unpin(a.id.clone()))) } else { ("Pin to taskbar".into(), Some(MenuAction::Pin(a.id.clone()))) });
        }
        if !e.windows.is_empty() {
            items.push((String::new(), None));
            let label = if e.windows.len() == 1 { "Close window" } else { "Close all windows" };
            items.push((label.into(), Some(MenuAction::Close(e.windows.clone()))));
        }
        let (_, h) = self.screen();
        let height = menu_height(&items);
        let opts = LayerOptions { margin: (h - TASKBAR_HEIGHT as i32 - height - 4, 0, 0, (x as i32 - 24).max(4)), ..layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (240, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(items, opts);
    }

    /// The desktop's right-click menu, as Windows' is how most people reach
    /// their display and personal settings (the maintainer, 2026-11-24).
    fn desktop_menu(&mut self, screen: Option<String>, x: f32, y: f32) {
        let run = |args: &[&str]| Some(MenuAction::Run("transom-settings".into(), args.iter().map(|a| a.to_string()).collect()));
        let gallery = format!("gallery {} {x} {y}", screen.clone().unwrap_or_default());
        let items: Vec<(String, Option<MenuAction>)> = vec![
            ("Add widgets…".into(), Some(MenuAction::Widget(String::new(), gallery))),
            ("Display settings".into(), run(&["display"])),
            ("Personalise".into(), run(&["personalise"])),
            (String::new(), None),
            ("Open in Terminal".into(), Some(MenuAction::Run("transom-terminal".into(), Vec::new()))),
        ];
        // No Terminal for a limited account (R13).
        let items: Vec<(String, Option<MenuAction>)> = if crate::fsview::installed_only_me() { items.into_iter().take(3).collect() } else { items };
        let height = menu_height(&items);
        // Kept on the screen when clicked near its right or bottom edge.
        let (w, h) = self.screen_of(screen.as_deref());
        let left = (x as i32).min(w - 244).max(4);
        let top = (y as i32).min(h - height - 4).max(4);
        let opts = LayerOptions { margin: (top, 0, 0, left), output: screen, ..layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (240, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(items, opts);
    }

    /// A desktop widget's menu (R16, widgets.rs): (text, command) pairs,
    /// an empty text a separator, at (x, y) on its screen.
    pub(crate) fn widget_menu(&mut self, id: &str, screen: Option<String>, x: f32, y: f32, items: Vec<(String, String)>) {
        let items: Vec<(String, Option<MenuAction>)> = items.into_iter().map(|(t, c)| if t.is_empty() { (t, None) } else { (t, Some(MenuAction::Widget(id.to_string(), c))) }).collect();
        let height = menu_height(&items);
        let (w, h) = self.screen_of(screen.as_deref());
        let left = (x as i32).min(w - 244).max(4);
        let top = (y as i32).min(h - height - 4).max(4);
        let opts = LayerOptions { margin: (top, 0, 0, left), output: screen, ..layer(Layer::Top, Anchor::TOP | Anchor::LEFT, (240, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(items, opts);
    }

    /// A screen's size as the shell sees it (the main one when None).
    fn screen_of(&self, name: Option<&str>) -> (i32, i32) {
        match name.and_then(|n| transom_ui::screens().into_iter().find(|s| s.name == n)) {
            Some(s) if s.size.0 > 0 => s.size,
            _ => self.screen(),
        }
    }

    fn start_menu_menu(&mut self, id: &str, x: f32, y: f32) {
        let Some(app) = self.find_app(id) else { return };
        let d = transom_ui::desktop();
        let mut items: Vec<(String, Option<MenuAction>)> = vec![("Open".into(), Some(MenuAction::Launch(app.clone())))];
        // Hybrid laptops: the game or program can go to the discrete GPU.
        if transom_config::gpu::discrete(&transom_config::gpu::list()).is_some() {
            items.push(("Open on the discrete GPU".into(), Some(MenuAction::LaunchDiscrete(app.clone()))));
        }
        items.push(if d.pinned.contains(&app.id) { ("Unpin from taskbar".into(), Some(MenuAction::Unpin(app.id.clone()))) } else { ("Pin to taskbar".into(), Some(MenuAction::Pin(app.id.clone()))) });
        items.push(if d.start_pinned.contains(&app.id) { ("Unpin from Start".into(), Some(MenuAction::UnpinStart(app.id.clone()))) } else { ("Pin to Start".into(), Some(MenuAction::PinStart(app.id.clone()))) });
        // An installed Windows program (and its folder's others, qupid's
        // entry included): Uninstall, as Windows' start menu offers.
        if let Some(b) = bottle_of(&app.id) {
            items.push(("Uninstall…".into(), Some(MenuAction::Uninstall(b))));
        }
        let (sx, sy) = self.start_origin();
        let height = menu_height(&items);
        let opts = LayerOptions { margin: (sy + y as i32, 0, 0, sx + x as i32), ..layer(Layer::Overlay, Anchor::TOP | Anchor::LEFT, (240, height as u32), KeyboardMode::Exclusive, "menu") };
        // The start menu stays open underneath.
        self.menu_actions = items.iter().map(|i| i.1.clone()).collect();
        self.menu.set_entries(menu_model(&items));
        transom_ui::set_layer_options(self.menu.window(), opts);
        let _ = self.menu.show();
    }

    fn show_menu(&mut self, items: Vec<(String, Option<MenuAction>)>, opts: LayerOptions) {
        self.close_flyouts();
        self.menu_actions = items.iter().map(|i| i.1.clone()).collect();
        self.menu.set_entries(menu_model(&items));
        transom_ui::set_layer_options(self.menu.window(), opts);
        let _ = self.menu.show();
        self.open = Some(Flyout::Menu);
    }

    fn menu_chosen(&mut self, i: usize) {
        let action = self.menu_actions.get(i).cloned().flatten();
        self.close_flyouts();
        let edit = |key: &str, f: &dyn Fn(&mut Vec<String>)| {
            let d = transom_ui::desktop();
            let mut list = if key == "pinned" { d.pinned } else { d.start_pinned };
            f(&mut list);
            let _ = transom_ui::set_desktop(key, &list.join(", "));
        };
        match action {
            Some(MenuAction::Launch(a)) => {
                let _ = apps::launch(&a, None);
            }
            Some(MenuAction::LaunchDiscrete(a)) => {
                let _ = apps::launch_discrete(&a);
            }
            Some(MenuAction::Pin(id)) => edit("pinned", &|l| {
                if !l.contains(&id) {
                    l.push(id.clone())
                }
            }),
            Some(MenuAction::Unpin(id)) => edit("pinned", &|l| l.retain(|x| *x != id)),
            Some(MenuAction::PinStart(id)) => edit("start_pinned", &|l| {
                if !l.contains(&id) {
                    l.push(id.clone())
                }
            }),
            Some(MenuAction::UnpinStart(id)) => edit("start_pinned", &|l| l.retain(|x| *x != id)),
            Some(MenuAction::Close(ws)) => {
                for w in ws {
                    w.handle.close();
                }
            }
            Some(MenuAction::Tray(key, path, id)) => tray::menu_clicked(&key, &path, id),
            Some(MenuAction::Run(prog, args)) => {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                if transom_ui::spawn(&prog, &args).is_ok() {
                    toplevels::launching();
                }
            }
            Some(MenuAction::Widget(id, cmd)) => {
                if id.is_empty() {
                    // "gallery SCREEN X Y": the gallery where the menu was.
                    let f: Vec<&str> = cmd.split(' ').collect();
                    let screen = f.get(1).filter(|s| !s.is_empty()).map(|s| s.to_string());
                    let num = |i: usize| f.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(40.0);
                    widgets::gallery(screen, num(2), num(3));
                } else {
                    widgets::command(id, cmd);
                }
            }
            Some(MenuAction::Eject(l)) => {
                // As File Explorer's Eject (transom-volumes, through authd: no
                // password at the computer); the tray has no window, so the
                // answer is a notification.
                std::thread::spawn(move || {
                    let out = std::process::Command::new("transom").args(["eject", &l.to_string()]).stdin(std::process::Stdio::null()).output();
                    let (ok, text) = match out {
                        Ok(o) if o.status.success() => (true, format!("{l}: can be removed now.")),
                        Ok(o) => (false, String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("transom: ").to_string()),
                        Err(e) => (false, e.to_string()),
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        later(move |s| {
                            let id = u32::MAX - 60 - (l as u32 - 'A' as u32);
                            s.notification(notify::Incoming { id, app: "Drives".into(), summary: if ok { "Safe to remove".into() } else { format!("{l}: wasn't ejected") }, body: text, actions: Vec::new(), timeout: if ok { -1 } else { 0 } });
                            s.drives_changed();
                        })
                    });
                });
            }
            Some(MenuAction::Uninstall(id)) => {
                self.close_flyouts();
                // transom-bottle asks on the secure prompt (authd refuses while
                // the program runs) and forgets this account's layer; the
                // outcome comes back as a notification.
                std::thread::spawn(move || {
                    let out = std::process::Command::new("transom-bottle").args(["remove", &id]).stdin(std::process::Stdio::null()).output();
                    let (ok, text) = match out {
                        Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
                        Err(e) => (false, e.to_string()),
                    };
                    let text: String = text.lines().filter(|l| !l.starts_with("Authorisation needed") && !l.starts_with("Approve or refuse")).collect::<Vec<_>>().join(" ").trim().trim_start_matches("transom-bottle: ").to_string();
                    let _ = slint::invoke_from_event_loop(move || {
                        later(move |s| {
                            s.notification(notify::Incoming { id: u32::MAX - 40, app: "Programs".into(), summary: if ok { "Uninstalled".into() } else { "Not uninstalled".into() }, body: text, actions: Vec::new(), timeout: 0 });
                            s.reload_apps();
                        })
                    });
                });
            }
            None => {}
        }
    }

    // ---- Flyouts ---------------------------------------------------------

    fn toggle(&mut self, f: Flyout) {
        if self.open == Some(f) {
            self.close_flyouts();
        } else {
            self.open_flyout(f);
        }
    }

    fn close_flyouts(&mut self) {
        widgets::close();
        self.close_page(false);
        let _ = self.start.hide();
        let _ = self.clock.hide();
        let _ = self.quick.hide();
        let _ = self.menu.hide();
        let _ = self.run.hide();
        let _ = self.clip.hide();
        self.open = None;
        self.taskbar.set_start_open(false);
    }

    /// Where the start menu's top-left corner is on screen.
    fn start_origin(&self) -> (i32, i32) {
        let (w, h) = self.screen();
        let (sw, sh) = self.start_size();
        let x = if transom_ui::desktop().taskbar_left { GAP } else { (w - sw) / 2 };
        (x, h - TASKBAR_HEIGHT as i32 - GAP - sh)
    }

    fn start_size(&self) -> (i32, i32) {
        let (_, h) = self.screen();
        (640, (h - TASKBAR_HEIGHT as i32 - 2 * GAP).min(700))
    }

    fn open_flyout(&mut self, f: Flyout) {
        self.close_flyouts();
        let (_, h) = self.screen();
        let left = transom_ui::desktop().taskbar_left;
        let bottom = (0, 0, GAP, 0);
        let right = (0, GAP, GAP, 0);
        match f {
            Flyout::Start => {
                let (sw, sh) = self.start_size();
                let anchor = if left { Anchor::BOTTOM | Anchor::LEFT } else { Anchor::BOTTOM };
                let margin = if left { (0, 0, GAP, GAP) } else { bottom };
                transom_ui::set_layer_options(self.start.window(), LayerOptions { margin, ..layer(Layer::Top, anchor, (sw as u32, sh as u32), KeyboardMode::Exclusive, "start-menu") });
                self.start.set_query("".into());
                self.start.set_show_all(false);
                self.start.set_power_open(false);
                self.reload_apps();
                self.fill_start();
                index::refresh(Duration::ZERO);
                let _ = self.start.show();
                self.start.invoke_focus_search();
                self.taskbar.set_start_open(true);
            }
            Flyout::Clock => {
                self.toast_id = None;
                let _ = self.toast.hide();
                self.unread = 0;
                self.taskbar.set_unread(0);
                self.fill_notes();
                let height = (h - TASKBAR_HEIGHT as i32 - 2 * GAP).min(720);
                transom_ui::set_layer_options(self.clock.window(), LayerOptions { margin: right, ..layer(Layer::Top, Anchor::BOTTOM | Anchor::RIGHT, (360, height as u32), KeyboardMode::Exclusive, "clock") });
                self.month_offset = 0;
                self.fill_calendar();
                let _ = self.clock.show();
            }
            Flyout::Quick => {
                let st = status::read();
                self.quick.set_show_tip(transom_config::tips::should_show("quick-settings"));
                self.quick.set_network_text(st.network_text.into());
                self.refresh_quick();
                self.place_quick();
                let _ = self.quick.show();
            }
            Flyout::Run => {
                self.run.set_command("".into());
                self.run.set_message("".into());
                transom_ui::set_layer_options(self.run.window(), LayerOptions { margin: (0, 0, GAP, GAP), ..layer(Layer::Top, Anchor::BOTTOM | Anchor::LEFT, (420, 220), KeyboardMode::Exclusive, "run") });
                let _ = self.run.show();
            }
            Flyout::Clip => {
                transom_ui::set_layer_options(self.clip.window(), LayerOptions { margin: bottom, ..layer(Layer::Top, Anchor::BOTTOM, (380, 470), KeyboardMode::Exclusive, "clipboard") });
                let _ = self.clip.show();
            }
            Flyout::Menu => {}
        }
        self.open = Some(f);
    }

    // ---- The emoji panel and clipboard history (R15) -------------------

    fn open_clip(&mut self, tab: i32) {
        if self.open == Some(Flyout::Clip) && self.clip.get_tab() == tab {
            self.close_flyouts();
            return;
        }
        self.clip.set_tab(tab);
        self.clip.set_query("".into());
        self.clip.set_group(0);
        self.fill_emoji();
        self.fill_clips();
        self.open_flyout(Flyout::Clip);
        if tab == 0 {
            self.clip.invoke_focus_search();
        }
    }

    /// The groups (Recently used first, when there are any) and the emoji
    /// of the group chosen, or those the search finds.
    fn fill_emoji(&mut self) {
        let recent = !self.emoji_recent.is_empty();
        let mut groups: Vec<SharedString> = Vec::new();
        if recent {
            groups.push("Recent".into());
        }
        groups.extend(self.emoji_groups.iter().map(|g| SharedString::from(g.split(" & ").next().unwrap_or(g))));
        self.clip.set_groups(ModelRc::new(VecModel::from(groups)));
        let query = self.clip.get_query().to_string();
        let group = self.clip.get_group();
        let cells: Vec<(String, String)> = if !query.trim().is_empty() {
            self.emoji_all.iter().filter(|e| emoji::matches(e.name, &query)).map(|e| (e.glyph.to_string(), e.name.to_string())).collect()
        } else if recent && group == 0 {
            self.emoji_recent.iter().map(|g| (g.clone(), self.emoji_all.iter().find(|e| e.glyph == g).map(|e| e.name.to_string()).unwrap_or_default())).collect()
        } else {
            let g = (group - if recent { 1 } else { 0 }).max(0) as usize;
            self.emoji_all.iter().filter(|e| e.group == g).map(|e| (e.glyph.to_string(), e.name.to_string())).collect()
        };
        self.emoji_shown = cells.iter().map(|c| c.0.clone()).collect();
        self.clip.set_emojis(ModelRc::new(VecModel::from(cells.into_iter().map(|(g, n)| EmojiCell { glyph: g.into(), name: n.into() }).collect::<Vec<_>>())));
    }

    fn fill_clips(&mut self) {
        let on = transom_ui::desktop().clipboard_history;
        self.clip.set_history_on(on);
        let items = if on { clipboard::items() } else { Vec::new() };
        let model: Vec<ClipItem> = items
            .iter()
            .map(|it| match &it.content {
                clipboard::Content::Text(_) => ClipItem { text: clipboard::summary(&it.content).into(), picture: Image::default(), is_picture: false, pinned: it.pinned },
                clipboard::Content::Png(png) => ClipItem { text: "Picture".into(), picture: thumbnail(png).unwrap_or_default(), is_picture: true, pinned: it.pinned },
            })
            .collect();
        self.clip.set_clips(ModelRc::new(VecModel::from(model)));
    }

    /// An emoji typed into the window that had the keyboard: through the
    /// clipboard (Ctrl+V), which then gets back what was on it.
    fn pick_emoji(&mut self, i: usize) {
        let Some(glyph) = self.emoji_shown.get(i).cloned() else { return };
        self.emoji_recent.retain(|g| *g != glyph);
        self.emoji_recent.insert(0, glyph.clone());
        self.emoji_recent.truncate(36);
        save_recent_emoji(&self.emoji_recent);
        self.close_flyouts();
        clipboard::read_current(move |saved| {
            clipboard::set(clipboard::Content::Text(glyph));
            toplevels::paste();
            if let Some(c) = saved {
                Timer::single_shot(Duration::from_millis(1000), move || clipboard::set(c));
            }
        });
    }

    fn pick_clip(&mut self, i: usize) {
        let Some(item) = clipboard::items().get(i).cloned() else { return };
        self.close_flyouts();
        clipboard::set(item.content);
        toplevels::paste();
    }

    // ---- The start menu --------------------------------------------------

    fn reload_apps(&mut self) {
        self.apps_stamp = apps::own_entries_changed();
        self.apps = apps::load();
    }

    fn start_app(&mut self, a: &App, letter: &str) -> StartApp {
        StartApp { id: a.id.clone().into(), name: a.name.clone().into(), icon: self.icon(a), letter: letter.into() }
    }

    fn fill_start(&mut self) {
        let d = transom_ui::desktop();
        let pinned: Vec<App> = d.start_pinned.iter().filter_map(|id| self.find_app(id)).collect();
        let pinned: Vec<StartApp> = pinned.iter().take(18).map(|a| self.start_app(a, "")).collect();
        let mut last = String::new();
        let all: Vec<App> = self.apps.clone();
        let mut model = Vec::new();
        for a in &all {
            let first = a.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            let first = if first.chars().all(char::is_alphabetic) { first } else { "#".into() };
            let letter = if first != last { first.clone() } else { String::new() };
            last = first;
            model.push(self.start_app(a, &letter));
        }
        self.start.set_pinned(ModelRc::new(VecModel::from(pinned)));
        self.start.set_all_apps(ModelRc::new(VecModel::from(model)));
        let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
        let name = full_name(&user).unwrap_or(user);
        self.start.set_user_initial(name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into());
        self.start.set_user_name(name.into());
    }

    fn launch_pinned(&mut self, i: usize) {
        let id = transom_ui::desktop().start_pinned.into_iter().filter(|id| self.find_app(id).is_some()).nth(i);
        if let Some(a) = id.and_then(|id| self.find_app(&id)) {
            self.close_flyouts();
            let _ = apps::launch(&a, None);
        }
    }

    fn launch_index(&mut self, i: usize) {
        if let Some(a) = self.apps.get(i).cloned() {
            self.close_flyouts();
            let _ = apps::launch(&a, None);
        }
    }

    fn search(&mut self, query: &str) {
        let mut scored: Vec<(u32, App)> = self.apps.iter().map(|a| (apps::score(a, query), a.clone())).filter(|(s, _)| *s > 0).collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| crate::fsview::natural_cmp(&a.1.name, &b.1.name)));
        let mut hits: Vec<Hit> = scored.into_iter().take(12).map(|(_, a)| Hit::App(a)).collect();
        hits.extend(index::search(query, 8).into_iter().map(|e| Hit::File(e.path, e.folder)));
        if !query.trim().is_empty() && !crate::fsview::installed_only_me() {
            hits.push(Hit::Run(query.trim().to_string()));
        }
        let (generic, folder_icon, text_icon, file_icon) = {
            let icons = self.taskbar.global::<Icons>();
            (icons.get_app(), icons.get_folder(), icons.get_text(), icons.get_file())
        };
        let model: Vec<SearchResult> = hits
            .clone()
            .iter()
            .map(|h| match h {
                Hit::App(a) => SearchResult { kind: "App".into(), id: a.id.clone().into(), name: a.name.clone().into(), detail: SharedString::new(), icon: self.icon(a) },
                Hit::File(p, folder) => SearchResult {
                    kind: if *folder { "Folder".into() } else { "File".into() },
                    id: SharedString::new(),
                    name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().into(),
                    detail: transom_config::drives::to_windows(p.parent().unwrap_or(p), &[]).into(),
                    icon: if *folder { folder_icon.clone() } else if crate::open::mime_of(p) == "text/plain" { text_icon.clone() } else { file_icon.clone() },
                },
                Hit::Run(c) => SearchResult { kind: "Run".into(), id: SharedString::new(), name: format!("Run \"{c}\"").into(), detail: "Run a command".into(), icon: generic.clone() },
            })
            .collect();
        self.hits = hits;
        self.start.set_results(ModelRc::new(VecModel::from(model)));
    }

    fn open_hit(&mut self, i: usize) {
        let Some(h) = self.hits.get(i).cloned() else { return };
        self.close_flyouts();
        match h {
            Hit::App(a) => {
                let _ = apps::launch(&a, None);
            }
            Hit::File(p, _) => {
                let _ = crate::open::open(&p);
            }
            Hit::Run(c) => {
                if let Err(e) = run_command(&c) {
                    self.open_flyout(Flyout::Run);
                    self.run.set_command(c.into());
                    self.run.set_message(e.into());
                }
            }
        }
    }

    fn run_command(&mut self) {
        let c = self.run.get_command().to_string();
        if c.trim().is_empty() {
            return;
        }
        match run_command(&c) {
            Ok(()) => self.close_flyouts(),
            Err(e) => self.run.set_message(e.into()),
        }
    }

    fn power(&mut self, what: &str) {
        self.close_flyouts();
        match what {
            "lock" => toplevels::lock(),
            "sign-out" => toplevels::sign_out(),
            // At the computer itself these need no password (design 3.3).
            "restart" => {
                let _ = transom_ui::spawn("transom", &["reboot"]);
            }
            "shut-down" => {
                let _ = transom_ui::spawn("transom", &["poweroff"]);
            }
            // Not power, but the same row of the quick settings.
            "settings" => {
                if transom_ui::spawn("transom-settings", &[]).is_ok() {
                    toplevels::launching();
                }
            }
            _ => {}
        }
    }

    // ---- Notifications ---------------------------------------------------

    fn notification(&mut self, n: notify::Incoming) {
        let app = if n.app.is_empty() { "Notification".to_string() } else { n.app.clone() };
        self.notes.retain(|x| x.id != n.id);
        self.notes.insert(0, NoteData { id: n.id, app: app.clone(), summary: n.summary.clone(), body: n.body.clone(), time: SystemTime::now(), actions: n.actions });
        self.notes.truncate(50);
        self.fill_notes();
        // While the notification centre is open, the new one just appears there.
        if self.open == Some(Flyout::Clock) {
            return;
        }
        self.toast.set_app(app.into());
        self.toast.set_summary(n.summary.into());
        self.toast.set_body(n.body.into());
        let _ = self.toast.show();
        // All of it redrawn: Slint's partial drawing could leave the last
        // notification's text (transom_ui::repaint_all).
        transom_ui::repaint_all(self.toast.window());
        self.toast_id = Some(n.id);
        self.unread += 1;
        self.taskbar.set_unread(self.unread);
        let ms = match n.timeout {
            t if t > 0 => t as u64,
            _ => 6000,
        };
        let id = n.id;
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_millis(ms), move || {
            with(|s| {
                if s.toast_id == Some(id) {
                    s.toast_id = None;
                    let _ = s.toast.hide();
                }
            });
        });
    }

    fn close_note(&mut self, id: u32, reason: u32) {
        // A tip closed by the person counts as "Got it" (R13).
        if id == TRAY_TIP_ID && reason == 2 {
            transom_config::tips::dismiss("tray");
        }
        self.notes.retain(|n| n.id != id);
        if self.toast_id == Some(id) {
            self.toast_id = None;
            let _ = self.toast.hide();
        }
        self.fill_notes();
        if let Some(b) = &self.bus {
            notify::closed(b, id, reason);
        }
    }

    fn fill_notes(&mut self) {
        let model: Vec<Note> = self.notes.iter().map(|n| Note { id: n.id as i32, app: n.app.clone().into(), summary: n.summary.clone().into(), body: n.body.clone().into(), time: crate::time::clock(n.time).into() }).collect();
        self.clock.set_notes(ModelRc::new(VecModel::from(model)));
    }

    fn clear_notes(&mut self) {
        let ids: Vec<u32> = self.notes.iter().map(|n| n.id).collect();
        for id in ids {
            self.close_note(id, 2);
        }
    }

    fn dismiss_note(&mut self, i: usize) {
        if let Some(id) = self.notes.get(i).map(|n| n.id) {
            self.close_note(id, 2);
        }
    }

    /// A click on a notification: its default action, then it goes.
    fn activate_note(&mut self, i: usize) {
        let Some(n) = self.notes.get(i) else { return };
        let id = n.id;
        let key = n.actions.iter().find(|a| a.0 == "default").or(n.actions.first()).map(|a| a.0.clone());
        // The desktop's own: a drive to check (File Explorer does it).
        if let Some(t) = key.as_deref().and_then(|k| k.strip_prefix("transom-tip:")) {
            transom_config::tips::dismiss(t);
        } else if let Some(url) = key.as_deref().and_then(|k| k.strip_prefix("transom-update:")) {
            install_update(url.to_string());
        } else if let Some(l) = key.as_deref().and_then(|k| k.strip_prefix("transom-check:")) {
            let _ = transom_ui::spawn("transom-explorer", &["This PC", "--check", l]);
        } else if let (Some(b), Some(k)) = (&self.bus, key) {
            notify::invoked(b, id, &k);
        }
        self.close_flyouts();
        self.close_note(id, 2);
    }

    fn toast_clicked(&mut self) {
        if let Some(i) = self.toast_id.and_then(|id| self.notes.iter().position(|n| n.id == id)) {
            self.activate_note(i);
        }
    }

    fn toast_dismissed(&mut self) {
        if let Some(id) = self.toast_id.take() {
            let _ = self.toast.hide();
            self.close_note(id, 2);
        }
    }

    // ---- Other programs' tray icons ----------------------------------------

    fn fill_tray(&mut self) {
        let generic = self.taskbar.global::<Icons>().get_app();
        let icons = self.taskbar.global::<Icons>();
        let own: Vec<TrayItem> = self
            .own_tray()
            .into_iter()
            .map(|k| match k {
                "eject" => TrayItem { id: "transom:eject".into(), icon: icons.get_usb(), title: "Safely remove hardware and eject media".into() },
                _ => TrayItem { id: "transom:update".into(), icon: icons.get_software(), title: "Restart to finish updating".into() },
            })
            .collect();
        let model: Vec<TrayItem> = own
            .into_iter()
            .chain(self
            .tray_items
            .iter()
            .filter(|i| !i.passive)
            .map(|i| {
                let icon = match &i.pixmap {
                    Some((w, h, rgba)) => {
                        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba, *w, *h);
                        Image::from_rgba8(buf)
                    }
                    // Its own icon folder first (IconThemePath: Steam's), then the theme.
                    None => tray::own_icon(&i.icon_theme_path, &i.icon_name).or_else(|| apps::icon_path(&i.icon_name)).and_then(|p| Image::load_from_path(&p).ok()).unwrap_or_else(|| generic.clone()),
                };
                TrayItem { id: i.key.clone().into(), icon, title: i.title.clone().into() }
            }))
            .collect();
        self.taskbar.set_tray(crate::rows::update(self.taskbar.get_tray(), model, |a, b| a.id == b.id));
    }

    fn tray_clicked(&mut self, i: usize, right: bool) {
        // Transom's own icons come first.
        let own = self.own_tray();
        let i = match own.get(i) {
            Some(&"eject") => return self.eject_menu(),
            Some(_) => return self.update_menu(),
            None => i - own.len(),
        };
        let Some(item) = self.tray_items.iter().filter(|i| !i.passive).nth(i).cloned() else { return };
        let (w, h) = self.screen();
        let (x, y) = (w - 200, h - TASKBAR_HEIGHT as i32);
        if !right {
            self.close_flyouts();
            tray::activate(&item.key, x, y);
        } else if let Some(path) = &item.menu {
            tray::fetch_menu(&item.key, path);
        } else {
            self.close_flyouts();
            tray::context_menu(&item.key, x, y);
        }
    }

    /// Transom's own tray icons, in order: eject (R15) and update ready.
    fn own_tray(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if !self.ejectable.is_empty() {
            v.push("eject");
        }
        if self.update_ready.is_some() {
            v.push("update");
        }
        v
    }

    /// The update icon's menu (R15): restart now, or later.
    fn update_menu(&mut self) {
        let v = self.update_ready.clone().unwrap_or_default();
        let entries: Vec<(String, Option<MenuAction>)> = vec![
            (format!("Restart now to finish updating (Transom {v})"), Some(MenuAction::Run("transom".into(), vec!["reboot".into()]))),
            ("Later (it starts at the next restart)".into(), None),
        ];
        let height = menu_height(&entries);
        let opts = LayerOptions { margin: (0, GAP, 4, 0), ..layer(Layer::Top, Anchor::BOTTOM | Anchor::RIGHT, (340, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(entries, opts);
    }

    /// An update installed unattended is ready (R15): the tray icon, and a
    /// notification the first time.
    fn check_update_ready(&mut self) {
        let text = std::fs::read_to_string("/run/transom/updates/ready").ok();
        let version = text.as_ref().map(|t| t.lines().find_map(|l| l.strip_prefix("version")?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default());
        if version == self.update_ready {
            return;
        }
        let first = self.update_ready.is_none();
        self.update_ready = version.clone();
        self.fill_tray();
        if let (true, Some(v)) = (first, version) {
            self.notification(notify::Incoming {
                id: 0x7571,
                app: "Transom".into(),
                summary: format!("Transom {v} is ready"),
                body: "It was installed in the background. Restart when it suits you to finish updating (the tray's icon, or the start menu's Restart); if it can't start, this system comes back.".into(),
                actions: Vec::new(),
                timeout: 0,
            });
        }
    }

    /// The eject icon's menu: each drive, as Windows lists them.
    fn eject_menu(&mut self) {
        let entries: Vec<(String, Option<MenuAction>)> = self.ejectable.iter().map(|(l, name)| (format!("Eject {name} ({l}:)"), Some(MenuAction::Eject(*l)))).collect();
        let height = menu_height(&entries);
        let opts = LayerOptions { margin: (0, GAP, 4, 0), ..layer(Layer::Top, Anchor::BOTTOM | Anchor::RIGHT, (300, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(entries, opts);
    }

    fn show_tray_menu(&mut self, key: String, path: String, items: Vec<tray::MenuItem>) {
        if items.is_empty() {
            return;
        }
        let entries: Vec<(String, Option<MenuAction>)> = items
            .into_iter()
            .map(|m| if m.separator { (String::new(), None) } else { (m.label, m.enabled.then(|| MenuAction::Tray(key.clone(), path.clone(), m.id))) })
            .collect();
        let height = menu_height(&entries);
        let opts = LayerOptions { margin: (0, GAP, 4, 0), ..layer(Layer::Top, Anchor::BOTTOM | Anchor::RIGHT, (260, height as u32), KeyboardMode::Exclusive, "menu") };
        self.show_menu(entries, opts);
    }

    // ---- Clock, calendar and status ---------------------------------------

    /// Updates the clock and the status icons, then sleeps until the next
    /// minute: the shell's only timer while nothing happens.
    fn tick(&mut self) {
        let now = SystemTime::now();
        self.taskbar.set_time(crate::time::clock(now).into());
        self.taskbar.set_date(crate::time::date(now).into());
        let st = status::read();
        self.taskbar.set_network(st.network.into());
        self.taskbar.set_network_text(st.network_text.into());
        self.update_volume();
        self.check_update_ready();
        let (.., sec, _) = crate::time::local(now);
        let wait = Duration::from_secs(60 - sec as u64) + Duration::from_millis(50);
        self.clock_timer.start(TimerMode::SingleShot, wait, || {
            with(|s| s.tick());
        });
    }

    // ---- Screens -----------------------------------------------------------

    /// The main screen's wallpaper and the taskbar, made once at sign-in,
    /// shown again if the compositor closed them (their screen went away;
    /// the compositor keeps them for the next screen itself, so this is for
    /// a compositor that closes them instead). Only while there is a screen,
    /// and only those it closed: never a second taskbar.
    fn restore_main(&mut self) {
        if transom_ui::screens().is_empty() {
            return;
        }
        if !transom_ui::has_surface(self.wallpaper.window()) {
            eprintln!("transom-shell: the wallpaper's surface was closed: showing it again");
            let _ = self.wallpaper.hide();
            let _ = self.wallpaper.show();
        }
        if !transom_ui::has_surface(self.taskbar.window()) {
            eprintln!("transom-shell: the taskbar's surface was closed: showing it again");
            let _ = self.taskbar.hide();
            let _ = self.taskbar.show();
        }
    }

    /// A wallpaper on every screen besides the main one.
    fn screens_changed(&mut self) {
        self.restore_main();
        let main = main_screen();
        let names: Vec<String> = transom_ui::screens().into_iter().map(|s| s.name).filter(|n| Some(n) != main.as_ref()).collect();
        // Gone screens' wallpapers go, and any the compositor closed are
        // made again (their screen went and came back).
        self.other_walls.retain(|(n, w)| names.contains(n) && transom_ui::has_surface(w.window()));
        for n in names {
            if self.other_walls.iter().any(|(o, _)| *o == n) {
                continue;
            }
            transom_ui::next_role(Role::Layer(LayerOptions { exclusive_zone: -1, output: Some(n.clone()), ..layer(Layer::Background, Anchor::all(), (0, 0), KeyboardMode::None, "wallpaper") }));
            if let Ok(w) = Wallpaper::new() {
                w.on_pressed(close_flyouts);
                let screen = n.clone();
                w.on_menu(move |x, y| {
                    let screen = screen.clone();
                    later(move |s| s.desktop_menu(Some(screen), x, y))
                });
                widgets::attach(&w, &n);
                let _ = w.show();
                self.other_walls.push((n, w));
            }
        }
        // The new ones show what the main one does.
        self.wall_shown = (String::new(), String::new());
        self.show_wallpaper(&transom_ui::desktop());
    }

    /// The wallpaper: Transom's own drawn one in the scheme's colours, or
    /// the person's picture, or a folder of pictures shown in turn
    /// (`[desktop] wallpaper`, `wallpaper_minutes`; desktop.md).
    fn show_wallpaper(&mut self, d: &transom_ui::Desktop) {
        let dark = d.theme == transom_ui::Theme::Dark;
        let glow_key = format!("{}-{}", d.scheme, dark);
        let pic_key = format!("{}-{}", d.wallpaper, d.wallpaper_minutes);
        let walls = || std::iter::once(&self.wallpaper).chain(self.other_walls.iter().map(|(_, w)| w));
        if self.wall_shown.0 != glow_key {
            let glow = transom_ui::scheme_colours(&d.scheme).and_then(|(a, b)| wallpaper_glow(dark, a, b));
            for w in walls() {
                match &glow {
                    Some(g) => {
                        w.set_glow(g.clone());
                        w.set_has_glow(true);
                    }
                    None => w.set_has_glow(false),
                }
            }
        }
        if self.wall_shown.1 != pic_key {
            self.slide_timer.stop();
            self.slides.clear();
            let path = transom_config::drives::from_windows(&d.wallpaper, &transom_config::drives::list()).unwrap_or_else(|| PathBuf::from(&d.wallpaper));
            if d.wallpaper.is_empty() {
                for w in walls() {
                    w.set_has_picture(false);
                }
            } else if path.is_dir() {
                self.slides = pictures_in(&path);
                if !self.slides.is_empty() {
                    let minutes = d.wallpaper_minutes.max(1) as u64;
                    self.slide_timer.start(TimerMode::Repeated, Duration::from_secs(minutes * 60), || later(|s| s.next_slide()));
                }
                self.next_slide();
            } else {
                self.show_picture(&path);
            }
        }
        self.wall_shown = (glow_key, pic_key);
    }

    /// A slideshow's next picture: by the clock, so it moves on at the same
    /// pace across restarts.
    fn next_slide(&mut self) {
        if self.slides.is_empty() {
            return;
        }
        let minutes = transom_ui::desktop().wallpaper_minutes.max(1) as u64;
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let i = (now / (minutes * 60)) as usize % self.slides.len();
        let p = self.slides[i].clone();
        self.show_picture(&p);
    }

    fn show_picture(&mut self, path: &std::path::Path) {
        // Read and made screen-sized in the background: a 24-megapixel photo
        // took the taskbar a moment to decode and ~100 MB to keep.
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            let px = wallpaper_pixels(&path);
            let _ = slint::invoke_from_event_loop(move || {
                later(move |s| {
                    let walls = std::iter::once(&s.wallpaper).chain(s.other_walls.iter().map(|(_, w)| w));
                    match px {
                        Some(px) => {
                            let img = Image::from_rgba8(px);
                            for w in walls {
                                w.set_picture(img.clone());
                                w.set_has_picture(true);
                            }
                        }
                        None => {
                            eprintln!("transom-shell: the wallpaper {} couldn't be read (PNG and JPEG pictures can)", path.display());
                            for w in walls {
                                w.set_has_picture(false);
                            }
                        }
                    }
                })
            });
        });
    }

    // ---- Sound, brightness, power ------------------------------------------

    fn power_changed(&mut self, p: system::Power) {
        self.taskbar.set_battery(p.battery.map_or(-1, |b| b as i32));
        self.taskbar.set_charging(p.state == "charging");
        self.quick.set_battery_text(p.battery_text().into());
        self.quick.set_brightness(p.brightness.map_or(-1, |b| b as i32));
        self.quick.set_has_modes(p.has_modes);
        self.quick.set_profile(p.profile.clone().into());
        self.power_state = p;
    }

    /// A drive mounted read-only because it wasn't closed properly (a USB
    /// drive pulled out while in use, or a crash during a copy).
    fn drives_changed(&mut self) {
        let drives = transom_config::drives::list();
        let new: Vec<_> = drives.iter().filter(|d| d.needs_check && !self.told_check.contains(&d.uuid)).cloned().collect();
        for d in new {
            self.told_check.push(d.uuid.clone());
            let name = if d.label.is_empty() { String::new() } else { format!(" ({})", d.label) };
            self.notification(notify::Incoming {
                id: u32::MAX - 16 - (d.letter as u32 - 'A' as u32),
                app: "Drives".into(),
                summary: format!("{}:{name} is read-only", d.letter),
                body: "It wasn't closed properly (pulled out while in use, or a crash). Its files can be read. Click here to check and repair it.".into(),
                actions: vec![(format!("transom-check:{}", d.letter), "Check now".into())],
                timeout: 0,
            });
        }
        self.told_check.retain(|u| drives.iter().any(|d| d.needs_check && d.uuid == *u));
        // The tray's eject icon, while a USB drive, phone or memory card is
        // open (as Windows' Safely Remove Hardware).
        let ejectable: Vec<(char, String)> = drives
            .iter()
            .filter(|d| d.removable && d.letter != 'C' && d.path.is_some() && d.network.is_none())
            .map(|d| (d.letter, if d.label.is_empty() { "USB drive".to_string() } else { d.label.clone() }))
            .collect();
        if ejectable != self.ejectable {
            self.ejectable = ejectable;
            self.fill_tray();
        }
    }

    /// `battery-low 9`, `battery-critical 4` ... from the power service.
    fn power_event(&mut self, line: &str) {
        let (what, n) = line.split_once(' ').unwrap_or((line, ""));
        let (summary, body) = match what {
            "battery-low" => ("Battery low", format!("{n}% left. Plug your PC in soon.")),
            "battery-critical" => ("Battery nearly empty", format!("{n}% left. Your PC is going to sleep or switching off to protect your work.")),
            _ => return,
        };
        // Ids from the top of the range, so they never clash with programs' own.
        let id = if what == "battery-low" { u32::MAX - 1 } else { u32::MAX - 2 };
        self.notification(notify::Incoming { id, app: "Power".into(), summary: summary.into(), body, actions: Vec::new(), timeout: 0 });
    }

    fn update_volume(&mut self) {
        self.volume = system::volume();
        let (v, m) = self.volume.map_or((-1, false), |(v, m)| (v as i32, m));
        self.taskbar.set_volume(v);
        self.taskbar.set_muted(m);
        self.quick.set_volume(v);
        self.quick.set_muted(m);
    }

    /// Where sound can come out, and where it does.
    fn refresh_outputs(&mut self) {
        self.outputs = system::outputs();
        let model: Vec<SoundOutput> = self.outputs.iter().map(|o| SoundOutput { name: o.name.clone().into(), chosen: o.chosen }).collect();
        self.quick.set_outputs(crate::rows::update(self.quick.get_outputs(), model, |a, b| a.name == b.name));
    }

    /// Fills the quick settings with the current state of every switch.
    fn refresh_quick(&mut self) {
        self.update_volume();
        self.refresh_outputs();
        self.quick.set_flight_mode(system::flight_mode().map_or(-1, |f| f as i32));
        self.bluetooth = system::bluetooth();
        self.quick.set_bluetooth(self.bluetooth.as_ref().map_or(-1, |(_, on)| *on as i32));
        if self.wifi_conn.is_none() {
            self.wifi_conn = wifi::start();
        }
        self.wifi = self.wifi_conn.as_ref().and_then(wifi::adapter);
        self.quick.set_wifi(self.wifi.as_ref().map_or(-1, |a| a.powered as i32));
        // VPN (R14): the tile shows once one is set up.
        let vpns = transom_config::vpn::list();
        self.quick.set_vpn(if vpns.is_empty() { -1 } else { vpns.iter().any(|v| v.state() == transom_config::vpn::State::Connected) as i32 });
    }

    /// "5%+", "5%-", "mute", "mic" or a percentage (the slider).
    fn change_volume(&mut self, how: &str) {
        match how {
            "mute" => system::toggle_mute(false),
            "mic" => {
                system::toggle_mute(true);
                let muted = system::mic_muted().unwrap_or(false);
                self.show_osd(if muted { "mic-muted" } else { "mic" }, if muted { 0 } else { 100 });
                return;
            }
            v => system::set_volume(v),
        }
        self.update_volume();
        // The slider shows the level itself; the keys get the indicator.
        if how.ends_with('+') || how.ends_with('-') || how == "mute" {
            if let Some((v, m)) = self.volume {
                self.show_osd(if m { "speaker-muted" } else { "speaker" }, if m { 0 } else { v as i32 });
            }
        }
    }

    fn change_brightness(&mut self, how: &str) {
        let Ok(p) = system::power_request(&format!("brightness {how}")) else { return };
        let level = p.brightness.map_or(0, |b| b as i32);
        self.power_changed(p);
        if how == "up" || how == "down" {
            self.show_osd("sun", level);
        }
    }

    /// Sizes quick settings for what it shows: the panel grows with the
    /// rows this computer has; the Bluetooth page is taller.
    fn place_quick(&mut self) {
        let p = &self.power_state;
        let radios = self.wifi.is_some() || self.bluetooth.is_some() || self.quick.get_flight_mode() >= 0;
        let height = if self.quick.get_page() != "main" {
            460
        } else {
            // As shell.slint's QuickSettings lays them out, 12 between.
            214 + if radios { 84 } else { 0 }
                + if self.quick.get_show_tip() { 128 } else if self.quick.get_has_touchpad() { 84 } else { 0 }
                + if p.brightness.is_some() { 44 } else { 0 }
                + if self.volume.is_some() { 44 } else { 0 }
                + if self.volume.is_some() && self.outputs.len() > 1 { 8 + 32 * self.outputs.len() as u32 } else { 0 }
                + if p.has_modes { 68 } else { 0 }
                + if p.battery.is_some() { 30 } else { 0 }
        };
        let right = (0, GAP, GAP, 0);
        transom_ui::set_layer_options(self.quick.window(), LayerOptions { margin: right, ..layer(Layer::Top, Anchor::BOTTOM | Anchor::RIGHT, (420, height), KeyboardMode::Exclusive, "quick-settings") });
    }

    // ---- Bluetooth devices ----------------------------------------------

    fn open_bluetooth(&mut self) {
        let Some((adapter, on)) = self.bluetooth.clone() else { return };
        if !on {
            let _ = system::set_bluetooth(&adapter, true);
            self.refresh_quick();
        }
        // The agent is registered now, not at start-up: Bluetooth may have
        // started (an adapter plugged in) since.
        if self.bt_conn.is_none() {
            self.bt_conn = bluetooth::start();
        }
        if let Some(c) = &self.bt_conn {
            bluetooth::discover(c, &adapter, true);
        }
        self.quick.set_bt_message("".into());
        self.quick.set_page("bluetooth".into());
        self.place_quick();
        self.fill_bluetooth();
        self.bt_timer.start(TimerMode::Repeated, Duration::from_secs(2), || {
            with(|s| s.fill_bluetooth());
        });
    }

    /// Back from the Wi-Fi or Bluetooth page to the main one.
    fn close_page(&mut self, stay_open: bool) {
        self.wifi_timer.stop();
        self.quick.set_wifi_ask(-1);
        self.close_bluetooth(stay_open);
        if self.quick.get_page() != "main" {
            self.quick.set_page("main".into());
            if stay_open {
                self.place_quick();
            }
        }
    }

    fn close_bluetooth(&mut self, stay_open: bool) {
        if self.quick.get_page() != "bluetooth" {
            return;
        }
        self.bt_timer.stop();
        if let (Some(c), Some((adapter, _))) = (&self.bt_conn, &self.bluetooth) {
            bluetooth::discover(c, adapter, false);
        }
        bluetooth::answer(false);
        self.quick.set_page("main".into());
        if stay_open {
            self.place_quick();
        }
    }

    /// Asks BlueZ for the devices in the background (as for Wi-Fi), then
    /// shows them.
    fn fill_bluetooth(&mut self) {
        let (Some(c), Some((adapter, _))) = (self.bt_conn.clone(), self.bluetooth.clone()) else { return };
        if ASKING_BT.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::spawn(move || {
            let devices = bluetooth::devices(&c, &adapter);
            ASKING_BT.store(false, Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(move || later(move |s| s.show_bluetooth(devices)));
        });
    }

    fn show_bluetooth(&mut self, devices: Vec<bluetooth::Device>) {
        if self.quick.get_page() != "bluetooth" {
            return;
        }
        self.bt_devices = devices;
        let model: Vec<BtDevice> = self
            .bt_devices
            .iter()
            .map(|d| BtDevice {
                name: d.name.clone().into(),
                status: if d.connected { "Connected" } else if d.paired { "Paired" } else { "" }.into(),
                connected: d.connected,
                paired: d.paired,
            })
            .collect();
        self.quick.set_bt_devices(crate::rows::update(self.quick.get_bt_devices(), model, |a, b| a.name == b.name));
    }

    /// Pairs and connects (or disconnects) a device, or forgets it. Pairing
    /// can wait on the person, so it runs in the background.
    fn bluetooth_device(&mut self, i: usize, forget: bool) {
        let (Some(c), Some((adapter, _)), Some(d)) = (self.bt_conn.clone(), self.bluetooth.clone(), self.bt_devices.get(i).cloned()) else { return };
        let doing = if forget { "Forgetting" } else if d.connected { "Disconnecting" } else if d.paired { "Connecting to" } else { "Pairing with" };
        self.quick.set_bt_message(format!("{doing} {}...", d.name).into());
        std::thread::spawn(move || {
            let r = if forget { bluetooth::forget(&c, &adapter, &d) } else { bluetooth::activate(&c, &d) };
            let msg = match r {
                Ok(()) => String::new(),
                Err(e) => format!("{}: {e}", d.name),
            };
            let _ = slint::invoke_from_event_loop(move || {
                later(move |s| {
                    s.quick.set_bt_message(msg.into());
                    s.fill_bluetooth();
                })
            });
        });
    }

    // ---- Wi-Fi networks --------------------------------------------------

    fn set_wifi(&mut self, on: bool) {
        if let (Some(c), Some(a)) = (&self.wifi_conn, &self.wifi) {
            if let Err(e) = wifi::set_powered(c, &a.device, on) {
                eprintln!("transom-shell: Wi-Fi: {e}");
            }
        }
        self.refresh_quick();
        if self.quick.get_page() == "wifi" {
            self.fill_wifi();
        }
    }

    fn open_wifi(&mut self) {
        if self.wifi.as_ref().is_some_and(|a| !a.powered) {
            self.set_wifi(true);
        }
        let Some(c) = &self.wifi_conn else { return };
        if let Some(st) = self.wifi.as_ref().and_then(|a| a.station.clone()) {
            wifi::scan(c, &st);
        }
        self.quick.set_wifi_message("".into());
        self.quick.set_wifi_ask(-1);
        self.quick.set_page("wifi".into());
        self.place_quick();
        self.fill_wifi();
        self.wifi_timer.start(TimerMode::Repeated, Duration::from_secs(3), || {
            with(|s| s.fill_wifi());
        });
    }

    /// Asks iwd for the radio and networks in the background (a hung iwd
    /// froze the taskbar and start menu while the page was open), then
    /// shows them.
    fn fill_wifi(&mut self) {
        let Some(c) = self.wifi_conn.clone() else { return };
        if ASKING_WIFI.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::spawn(move || {
            // The station appears a moment after the radio is switched on.
            let adapter = wifi::adapter(&c);
            let nets = adapter.as_ref().and_then(|a| a.station.as_deref()).map(|st| wifi::networks(&c, st)).unwrap_or_default();
            ASKING_WIFI.store(false, Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(move || later(move |s| s.show_wifi(adapter, nets)));
        });
    }

    fn show_wifi(&mut self, adapter: Option<wifi::Adapter>, nets: Vec<wifi::Net>) {
        self.wifi = adapter;
        self.quick.set_wifi(self.wifi.as_ref().map_or(-1, |a| a.powered as i32));
        // While a password (or a sign-in) is being typed the list is left
        // as it is: a new model makes its rows again, the box under the
        // network with them, and what was typed was lost (found in R12's
        // Wi-Fi tests: the list is read every 3 seconds).
        if self.quick.get_wifi_ask() >= 0 {
            return;
        }
        self.wifi_nets = nets;
        let model: Vec<WifiNet> = self
            .wifi_nets
            .iter()
            .map(|n| WifiNet {
                name: n.name.clone().into(),
                status: if n.connected {
                    "Connected"
                } else if n.known.is_some() {
                    "Saved"
                } else {
                    match n.kind.as_str() {
                        "open" => "Open: anyone can see what is sent",
                        "8021x" => "Enterprise: sign in with your user name",
                        _ => "Secured",
                    }
                }
                .into(),
                connected: n.connected,
                known: n.known.is_some(),
                secured: n.secured(),
                enterprise: n.enterprise(),
                bars: n.bars,
            })
            .collect();
        self.quick.set_wifi_nets(crate::rows::update(self.quick.get_wifi_nets(), model, |a, b| a.name == b.name));
    }

    /// Joins a network (asking for its password first when it needs one),
    /// leaves the joined one, or forgets a saved one. Joining takes a few
    /// seconds, so it runs in the background.
    fn wifi_network(&mut self, i: usize, password: Option<String>, forget: bool) {
        let (Some(c), Some(n)) = (self.wifi_conn.clone(), self.wifi_nets.get(i).cloned()) else { return };
        let station = self.wifi.as_ref().and_then(|a| a.station.clone()).unwrap_or_default();
        if !forget && !n.connected && (n.needs_password() || (n.enterprise() && n.known.is_none())) && password.is_none() {
            // A new try: the last one's message goes (the list moves up
            // with it, as in Windows' flyout).
            self.quick.set_wifi_message("".into());
            self.quick.set_wifi_method("peap".into());
            self.quick.set_wifi_ask(i as i32);
            return;
        }
        self.quick.set_wifi_ask(-1);
        let doing = if forget { "Forgetting" } else if n.connected { "Leaving" } else { "Joining" };
        self.quick.set_wifi_message(format!("{doing} {}...", n.name).into());
        std::thread::spawn(move || {
            let r = if forget {
                wifi::forget(&c, &n)
            } else if n.connected {
                wifi::disconnect(&c, &station)
            } else {
                wifi::connect(&c, &n, password)
            };
            let msg = match r {
                Ok(()) => String::new(),
                Err(e) => format!("{}: {e}", n.name),
            };
            let _ = slint::invoke_from_event_loop(move || {
                later(move |s| {
                    s.quick.set_wifi_message(msg.into());
                    s.fill_wifi();
                })
            });
        });
    }

    /// Joins an enterprise network from the list (`i`), or a hidden network
    /// by name (`kind`: open, psk, peap or ttls-pap), in the background.
    fn wifi_join_new(&mut self, i: Option<usize>, name: Option<String>, kind: &str, user: String, password: String, domain: String) {
        let Some(c) = self.wifi_conn.clone() else { return };
        let station = self.wifi.as_ref().and_then(|a| a.station.clone()).unwrap_or_default();
        let visible = i.and_then(|i| self.wifi_nets.get(i).cloned());
        let Some(name) = name.or_else(|| visible.as_ref().map(|n| n.name.clone())) else { return };
        let Some(security) = transom_config::wifi::Security::parse(kind) else { return };
        let profile = transom_config::wifi::Profile { name: name.trim().to_string(), security, password, identity: user, domain: domain.trim().to_string(), hidden: visible.is_none(), autoconnect: true };
        if let Err(e) = profile.check() {
            self.quick.set_wifi_message(format!("{}: {e}", if profile.name.is_empty() { "Hidden network" } else { &profile.name }).into());
            return;
        }
        self.quick.set_wifi_ask(-1);
        self.quick.set_wifi_message(format!("Joining {}...", profile.name).into());
        std::thread::spawn(move || {
            let msg = match wifi::join_new(&c, &station, &profile, visible.as_ref()) {
                Ok(()) => String::new(),
                Err(e) => format!("{}: {e}", profile.name),
            };
            let _ = slint::invoke_from_event_loop(move || {
                later(move |s| {
                    s.quick.set_wifi_message(msg.into());
                    s.fill_wifi();
                })
            });
        });
    }

    fn show_osd(&mut self, glyph: &str, level: i32) {
        let g = self.taskbar.global::<crate::Glyphs>();
        let d = match glyph {
            "speaker" => g.get_speaker(),
            "speaker-muted" => g.get_speaker_muted(),
            "mic-muted" => g.get_mic_muted(),
            "mic" => g.get_mic(),
            "sun" => g.get_sun(),
            _ => g.get_speaker(),
        };
        self.osd.set_glyph(d);
        self.osd.set_level(level);
        let _ = self.osd.show();
        self.osd_timer.start(TimerMode::SingleShot, Duration::from_millis(1500), || {
            with(|s| {
                let _ = s.osd.hide();
            });
        });
    }

    fn fill_calendar(&mut self) {
        let now = SystemTime::now();
        let (y, m, d, _, _, _, wd) = crate::time::local(now);
        self.clock.set_heading(format!("{} {} {}", crate::time::WEEKDAYS[wd as usize], d, crate::time::MONTHS[m as usize - 1]).into());
        let total = y * 12 + m as i32 - 1 + self.month_offset;
        let (cy, cm) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        self.clock.set_month(format!("{} {cy}", crate::time::MONTHS[cm as usize - 1]).into());
        let days: Vec<Day> = crate::time::month_grid(cy, cm).into_iter().map(|(day, this)| Day { day: day as i32, this_month: this, today: this && cy == y && cm == m && day == d }).collect();
        self.clock.set_days(ModelRc::new(VecModel::from(days)));
    }
}

fn menu_height(items: &[(String, Option<MenuAction>)]) -> i32 {
    items.iter().map(|(_, a)| if a.is_none() { 9 } else { 36 }).sum::<i32>() + 8
}

fn menu_model(items: &[(String, Option<MenuAction>)]) -> ModelRc<MenuEntry> {
    ModelRc::new(VecModel::from(items.iter().map(|(t, a)| MenuEntry { text: t.clone().into(), enabled: a.is_some(), separator: a.is_none() }).collect::<Vec<_>>()))
}

/// The user's full name from the account settings, if set.
fn full_name(user: &str) -> Option<String> {
    let text = std::fs::read_to_string(transom_config::accounts::ACCOUNTS).ok()?;
    let doc = transom_ini::Document::parse(&text, transom_config::accounts::ACCOUNTS).ok()?;
    let v = doc.value(&format!("accounts.{user}"), "full_name")?.trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// Windows+R: a folder or file opens; anything else runs as a command.
/// For a limited account (R13) only installed apps, by name: no commands.
fn run_command(c: &str) -> Result<(), String> {
    let drives = transom_config::drives::list();
    if let Some(crate::fsview::Loc::Real(p)) = crate::fsview::Loc::parse(c, &drives) {
        if p.exists() {
            return crate::open::open(&p);
        }
    }
    if crate::fsview::installed_only_me() {
        let want = c.trim().to_lowercase();
        if let Some(a) = apps::load().into_iter().find(|a| a.name.to_lowercase() == want || a.id.to_lowercase() == want || a.id.to_lowercase() == format!("transom-{want}")) {
            return apps::launch(&a, None).map_err(|e| e.to_string());
        }
        transom_config::accounts::note_refusal(&format!("the command '{}'", c.trim()));
        return Err("Your account opens installed apps, files and folders only: choose one from the start menu, or type its name.".into());
    }
    let argv = apps::command(c, None);
    let Some(prog) = argv.first() else { return Ok(()) };
    let found = prog.contains('/') && PathBuf::from(prog).exists() || std::env::var("PATH").unwrap_or_default().split(':').any(|d| PathBuf::from(d).join(prog).is_file());
    if !found {
        return Err(format!("Transom can't find '{prog}'. Make sure you typed the name correctly, and then try again."));
    }
    let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    transom_ui::spawn(prog, &args).map_err(|e| format!("'{prog}' didn't start: {}.", crate::fsview::plain_error(&e)))?;
    toplevels::launching();
    Ok(())
}

/// The main screen's name, from the layout the compositor publishes.
fn main_screen() -> Option<String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
    let doc = transom_ini::Document::load(&std::path::Path::new(&dir).join("transom-displays.ini")).ok()?;
    doc.sections().iter().find(|s| s.value("main") == Some("yes")).map(|s| s.name.clone())
}

/// Whether the computer has a touchpad (udev marks it), for its tiles in
/// quick settings.
fn has_touchpad() -> bool {
    let Ok(rd) = std::fs::read_dir("/run/udev/data") else { return false };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("c13:"))
        .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.lines().any(|l| l == "E:ID_INPUT_TOUCHPAD=1")))
}

/// Transom's drawn background (its shading and glow) in a colour scheme's
/// colours: the built-in pictures with Sienna's two colours swapped.
fn wallpaper_glow(dark: bool, glow1: slint::Color, glow2: slint::Color) -> Option<Image> {
    let svg = if dark { include_str!("../../ui/icons/glow-dark.svg") } else { include_str!("../../ui/icons/glow-light.svg") };
    let hex = |c: slint::Color| format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
    let svg = svg.replace("#ff6b1a", &hex(glow1)).replace("#ff8a3d", &hex(glow2));
    Image::load_from_svg_data(svg.as_bytes()).ok()
}

/// The PNG and JPEG pictures in a folder, in name order.
fn pictures_in(dir: &std::path::Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| ["png", "jpg", "jpeg"].iter().any(|x| e.eq_ignore_ascii_case(x))))
        .collect();
    v.sort();
    v
}

/// A wallpaper picture, turned by its orientation tag and no bigger than a
/// 4K screen needs.
fn wallpaper_pixels(path: &std::path::Path) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let mut reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).ok();
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    let (w, h) = (img.width(), img.height());
    // Covering a 3840x2160 screen either way round.
    let scale = (3840.0 / w.max(h) as f32).max(2160.0 / w.min(h) as f32);
    if scale < 1.0 {
        img = img.resize((w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    Some(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

/// What a sharing sign says: the app and what it sees.
fn sharing_text(app: &str, what: &str) -> String {
    match (app.trim(), what.trim()) {
        ("", w) => w.to_string(),
        (a, "") => a.to_string(),
        (a, w) => format!("{w}, with {a}"),
    }
}

#[cfg(test)]
mod sharing_tests {
    #[test]
    fn sharing_signs() {
        assert_eq!(super::sharing_text("Jalousie", "Screen 1"), "Screen 1, with Jalousie");
        assert_eq!(super::sharing_text("", "Notepad"), "Notepad");
    }
}

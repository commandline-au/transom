//! transom-portal: Transom's backend for xdg-desktop-portal (roadmap step
//! 10, docs/flatpak.md), the doors Flatpak apps open to the desktop. On the
//! session bus, started by D-Bus when first asked:
//!
//! - org.freedesktop.impl.portal.FileChooser: Transom's own Open and Save as
//!   dialog (transom-pick), for apps that ask the portal for a file;
//! - org.freedesktop.impl.portal.Settings: light or dark, and the accent
//!   colour (org.freedesktop.appearance), from the desktop's settings;
//! - com.feralinteractive.GameMode: the GameMode service games and their
//!   launchers ask (directly, with gamemoderun, or through the portal from
//!   a Flatpak app such as Steam), passed to Transom's Game Mode in
//!   transom-authd (docs/system-ini.md, [gamemode]);
//! - org.freedesktop.impl.portal.ScreenCast and .Screenshot: screen
//!   sharing and screenshots through the compositor's picker
//!   (screencast/, docs/screen-sharing.md);
//! - org.freedesktop.impl.portal.Access: the question xdg-desktop-portal
//!   asks for a sandboxed app (a Flatpak app wanting the camera), as a
//!   window (`transom-pick ask`). xdg-desktop-portal offers its Screenshot
//!   and Camera portals only when a backend has Access; Transom's
//!   Screenshot never needs it (the snip view is the question).

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use zbus::interface;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const PORTAL_NAME: &str = "org.freedesktop.impl.portal.desktop.transom";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const GAMEMODE_NAME: &str = "com.feralinteractive.GameMode";
const GAMEMODE_PATH: &str = "/com/feralinteractive/GameMode";

fn ov(v: Value<'_>) -> OwnedValue {
    v.try_to_owned().expect("plain values convert")
}

/// The portal's answers: 0 done, 1 cancelled, 2 failed.
type Answer = (u32, HashMap<String, OwnedValue>);

fn cancelled() -> Answer {
    (1, HashMap::new())
}

struct FileChooser;

impl FileChooser {
    fn pick(saving: bool, options: &HashMap<String, OwnedValue>) -> Answer {
        let get_bool = |k: &str| options.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
        // Transom's dialog chooses one file, or one folder when the app asks
        // for a directory (Steam's "choose another location" for a library:
        // refusing it left Steam with "not a valid Steam location").
        let mode = if get_bool("directory") {
            "folder"
        } else if saving {
            "save"
        } else {
            "open"
        };
        let mut args = vec![mode.to_string()];
        if let Some(name) = options.get("current_name").and_then(|v| String::try_from(v.clone()).ok()) {
            args.extend(["--name".into(), name]);
        }
        if let Some(folder) = options.get("current_folder").and_then(|v| Vec::<u8>::try_from(v.clone()).ok()) {
            let folder = String::from_utf8_lossy(&folder).trim_end_matches('\0').to_string();
            if std::path::Path::new(&folder).is_dir() {
                args.extend(["--start".into(), folder]);
            }
        }
        let mut cmd = std::process::Command::new("transom-pick");
        cmd.args(&args).stdin(std::process::Stdio::null());
        // Started by D-Bus, this program may lack the session's display.
        for (k, v) in transom_ui::session_env() {
            if std::env::var_os(&k).is_none() {
                cmd.env(k, v);
            }
        }
        let out = cmd.output();
        let chosen = out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|p| !p.is_empty());
        let Some(path) = chosen else { return cancelled() };
        let uri = format!("file://{}", path.split('/').map(percent).collect::<Vec<_>>().join("/"));
        let mut results = HashMap::new();
        results.insert("uris".to_string(), ov(Value::from(vec![uri])));
        (0, results)
    }
}

/// A path segment as a URI's: anything but letters, digits and `-._~` as
/// %XX.
pub fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl FileChooser {
    fn open_file(&self, _handle: OwnedObjectPath, _app_id: String, _parent_window: String, _title: String, options: HashMap<String, OwnedValue>) -> Answer {
        Self::pick(false, &options)
    }

    fn save_file(&self, _handle: OwnedObjectPath, _app_id: String, _parent_window: String, _title: String, options: HashMap<String, OwnedValue>) -> Answer {
        Self::pick(true, &options)
    }
}

struct Access;

#[interface(name = "org.freedesktop.impl.portal.Access")]
impl Access {
    /// Shows the question; 0 when granted, 1 when denied or closed. The
    /// choices (check boxes) some portals add aren't offered: none is
    /// chosen.
    /// (Waits on a thread, so other portal calls aren't held up while the
    /// question shows.)
    #[allow(clippy::too_many_arguments)]
    async fn access_dialog(&self, _handle: OwnedObjectPath, app_id: String, _parent_window: String, title: String, subtitle: String, body: String, options: HashMap<String, OwnedValue>) -> Answer {
        let label = |k: &str| options.get(k).and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
        // xdg-desktop-portal keeps the first answer for the app and says it
        // "can be changed at any time from the privacy settings", which
        // Transom hasn't: say how instead.
        let body = if body.to_lowercase().contains("privacy settings") {
            let who = if app_id.is_empty() { "--all".to_string() } else { app_id.clone() };
            format!("Your answer is kept for this app. To be asked again, run \"flatpak permission-reset {who}\" in Terminal.")
        } else {
            body
        };
        let mut cmd = std::process::Command::new("transom-pick");
        cmd.args(["ask", "--title", &title, "--subtitle", &subtitle, "--body", &body]);
        for (k, flag) in [("grant_label", "--grant"), ("deny_label", "--deny")] {
            let l = label(k);
            if !l.is_empty() {
                cmd.args([flag, &l]);
            }
        }
        cmd.stdin(std::process::Stdio::null());
        for (k, v) in transom_ui::session_env() {
            if std::env::var_os(&k).is_none() {
                cmd.env(k, v);
            }
        }
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(cmd.status().is_ok_and(|s| s.success()));
        });
        let granted = rx.recv().await.unwrap_or(false);
        eprintln!("transom-portal: access question for {}: {:?} {}", if app_id.is_empty() { "a program" } else { &app_id }, title, if granted { "granted" } else { "denied" });
        (if granted { 0 } else { 1 }, HashMap::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        1
    }
}

struct Settings;

impl Settings {
    fn appearance() -> HashMap<String, OwnedValue> {
        let d = transom_ui::read_desktop();
        let dark = matches!(d.theme, transom_ui::Theme::Dark);
        let a = d.accent;
        let mut m = HashMap::new();
        // 1: prefers dark, 2: prefers light.
        m.insert("color-scheme".to_string(), ov(Value::U32(if dark { 1 } else { 2 })));
        m.insert("accent-color".to_string(), ov(Value::from((a.red() as f64 / 255.0, a.green() as f64 / 255.0, a.blue() as f64 / 255.0))));
        m.insert("contrast".to_string(), ov(Value::U32(0)));
        m
    }
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedValue>> {
        let mut all = HashMap::new();
        let wanted = |ns: &str| namespaces.is_empty() || namespaces.iter().any(|n| n == ns || (n.ends_with('*') && ns.starts_with(n.trim_end_matches('*'))));
        if wanted("org.freedesktop.appearance") {
            all.insert("org.freedesktop.appearance".to_string(), Self::appearance());
        }
        all
    }

    fn read(&self, namespace: String, key: String) -> zbus::fdo::Result<OwnedValue> {
        if namespace == "org.freedesktop.appearance" {
            if let Some(v) = Self::appearance().remove(&key) {
                return Ok(v);
            }
        }
        Err(zbus::fdo::Error::UnknownProperty(format!("{namespace} {key}")))
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }
}

/// Games Game Mode is on for: the game's process, and the connection to
/// transom-authd that holds Game Mode while it stays open.
struct GameMode {
    games: Arc<Mutex<Vec<(i32, UnixStream)>>>,
}

impl GameMode {
    fn name_of(pid: i32) -> String {
        std::fs::read_to_string(format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_else(|_| format!("process {pid}"))
    }

    fn register(&self, game: i32) -> i32 {
        if game <= 0 || !std::path::Path::new(&format!("/proc/{game}")).exists() {
            return -1;
        }
        let mut games = self.games.lock().unwrap();
        if games.iter().any(|(p, _)| *p == game) {
            return 0;
        }
        let Some(conn) = hold(&Self::name_of(game), game) else { return -1 };
        games.push((game, conn));
        // A game that ends without unregistering lets go when it ends (its
        // pidfd becomes readable): no timer.
        let list = self.games.clone();
        std::thread::spawn(move || {
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, game, 0) } as i32;
            if fd >= 0 {
                let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                while unsafe { libc::poll(&mut p, 1, -1) } < 0 {}
                unsafe { libc::close(fd) };
            }
            list.lock().unwrap().retain(|(p, _)| *p != game);
        });
        0
    }

    fn unregister(&self, game: i32) -> i32 {
        let mut games = self.games.lock().unwrap();
        let before = games.len();
        games.retain(|(p, _)| *p != game);
        if games.len() < before { 0 } else { -1 }
    }

    fn status(&self, game: i32) -> i32 {
        let games = self.games.lock().unwrap();
        match (games.is_empty(), games.iter().any(|(p, _)| *p == game)) {
            (true, _) => 0,
            (false, false) => 1,
            (false, true) => 2,
        }
    }
}

fn pid_of_fd(fd: &zbus::zvariant::OwnedFd) -> i32 {
    use std::os::fd::AsRawFd;
    let text = std::fs::read_to_string(format!("/proc/self/fdinfo/{}", fd.as_raw_fd())).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Pid:")).and_then(|p| p.trim().parse().ok()).unwrap_or(-1)
}

#[interface(name = "com.feralinteractive.GameMode")]
impl GameMode {
    fn register_game(&self, pid: i32) -> i32 {
        self.register(pid)
    }
    fn unregister_game(&self, pid: i32) -> i32 {
        self.unregister(pid)
    }
    fn query_status(&self, pid: i32) -> i32 {
        self.status(pid)
    }
    #[zbus(name = "RegisterGameByPID")]
    fn register_game_by_pid(&self, _caller: i32, game: i32) -> i32 {
        self.register(game)
    }
    #[zbus(name = "UnregisterGameByPID")]
    fn unregister_game_by_pid(&self, _caller: i32, game: i32) -> i32 {
        self.unregister(game)
    }
    #[zbus(name = "QueryStatusByPID")]
    fn query_status_by_pid(&self, _caller: i32, game: i32) -> i32 {
        self.status(game)
    }
    #[zbus(name = "RegisterGameByPIDFd")]
    fn register_game_by_pidfd(&self, _caller: zbus::zvariant::OwnedFd, game: zbus::zvariant::OwnedFd) -> i32 {
        self.register(pid_of_fd(&game))
    }
    #[zbus(name = "UnregisterGameByPIDFd")]
    fn unregister_game_by_pidfd(&self, _caller: zbus::zvariant::OwnedFd, game: zbus::zvariant::OwnedFd) -> i32 {
        self.unregister(pid_of_fd(&game))
    }
    #[zbus(name = "QueryStatusByPIDFd")]
    fn query_status_by_pidfd(&self, _caller: zbus::zvariant::OwnedFd, game: zbus::zvariant::OwnedFd) -> i32 {
        self.status(pid_of_fd(&game))
    }
    #[zbus(property)]
    fn client_count(&self) -> i32 {
        self.games.lock().unwrap().len() as i32
    }
}

/// Asks transom-authd for Game Mode for a game; it lasts while the
/// returned connection stays open.
fn hold(name: &str, pid: i32) -> Option<UnixStream> {
    use transom_config::proto;
    let conn = UnixStream::connect(proto::SOCKET).ok()?;
    proto::send(&conn, &["gamemode", name, &pid.to_string()]).ok()?;
    let mut r = std::io::BufReader::new(conn.try_clone().ok()?);
    match proto::recv(&mut r).ok()?? {
        a if a.first().map(String::as_str) == Some("ok") => Some(conn),
        a => {
            eprintln!("transom-portal: no Game Mode for {name}: {}", a.get(1).cloned().unwrap_or_default());
            None
        }
    }
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let conn = zbus::blocking::connection::Builder::session()
        .map_err(|e| format!("no session bus: {e}"))?
        .serve_at(PORTAL_PATH, FileChooser)
        .and_then(|b| b.serve_at(PORTAL_PATH, Settings))
        .and_then(|b| b.serve_at(GAMEMODE_PATH, GameMode { games: Arc::new(Mutex::new(Vec::new())) }))
        .and_then(|b| b.serve_at(PORTAL_PATH, crate::screencast::ScreenCast))
        .and_then(|b| b.serve_at(PORTAL_PATH, crate::screencast::Screenshot))
        .and_then(|b| b.serve_at(PORTAL_PATH, Access))
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| format!("session bus: {e}"))?;
    crate::screencast::set_bus(&conn);
    conn.request_name(PORTAL_NAME).map_err(|e| format!("{PORTAL_NAME}: {e}"))?;
    if let Err(e) = conn.request_name(GAMEMODE_NAME) {
        eprintln!("transom-portal: {GAMEMODE_NAME} is taken ({e}): games ask another GameMode service");
    }
    loop {
        std::thread::park();
    }
}

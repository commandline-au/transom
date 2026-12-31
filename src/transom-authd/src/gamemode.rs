//! Game Mode (design 7): while a game runs, everything else steps aside.
//!
//! A game's launcher (transom-bottle, for a program whose app.ini says
//! `game = yes`; `transom game-mode` by hand) sends `gamemode <name>` and
//! keeps the connection open while the game runs; Game Mode ends when the
//! last such connection closes, so a game that crashes still ends it. Only
//! someone at the computer, in their desktop, can start it; it needs no
//! password, as switching off at the computer doesn't.
//!
//! While it is on (each action is in `[gamemode]`, docs/system-ini.md):
//! - the game's own cgroup (its bottle's or program's, in the person's
//!   session) gets the top CPU weight;
//! - the `system` and `servers` groups (background services, server roles)
//!   get low CPU weights: throttled, not stopped;
//! - on a computer with at least six cores, they are kept to the last
//!   `background_cores` of them, leaving the rest to the game and desktop;
//! - transom-powerd switches to its performance power mode.
//!
//! Messages (proto.rs):
//!   gamemode <name> [<pid>]  -> ok | error <why>, then the connection stays
//!                     open; <pid>: the game's process when the asker isn't
//!                     the game (transom-portal, for games asking the
//!                     GameMode service): its cgroup is the one boosted
//!   gamemode-status   -> ok <name>, <name> ... (empty when off)

use std::io::BufRead;
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use transom_config::{proto, CGROUP_ROOT};

struct Game {
    id: u64,
    name: String,
}

static GAMES: Mutex<Vec<Game>> = Mutex::new(Vec::new());
static NEXT: Mutex<u64> = Mutex::new(1);

/// What `[gamemode]` asks for.
struct Plan {
    game_weight: u64,
    system_weight: u64,
    servers_weight: u64,
    background_cores: usize,
    performance: bool,
}

/// The settings as they are now (the defaults with /config/system.ini).
fn settings_doc() -> Option<transom_config::transom_ini::Document> {
    transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).ok().map(|l| l.config.doc)
}

fn plan() -> Plan {
    let doc = settings_doc();
    let get = |k: &str| doc.as_ref().and_then(|d| d.value("gamemode", k)).map(|v| v.trim().to_string());
    let num = |k: &str, d: u64| get(k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(d);
    Plan {
        game_weight: num("game_weight", 10000).clamp(1, 10000),
        system_weight: num("system_weight", 25).clamp(1, 10000),
        servers_weight: num("servers_weight", 10).clamp(1, 10000),
        background_cores: num("background_cores", 2) as usize,
        performance: get("power_mode").is_none_or(|v| v.eq_ignore_ascii_case("performance")),
    }
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    std::fs::write(path, value).map_err(|e| format!("{}: {e}", path.display()))
}

/// The resource group's own CPU weight from the settings (100 by default).
fn group_weight(name: &str) -> u64 {
    settings_doc().and_then(|d| d.value(&format!("groups.{name}"), "cpu_weight").and_then(|v| v.trim().parse().ok())).unwrap_or(100)
}

fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// Turns the computer-wide part on (`on`) or back off; what was done.
fn system(on: bool) -> Vec<String> {
    let p = plan();
    let root = Path::new(CGROUP_ROOT);
    let mut done = Vec::new();
    for (group, weight) in [("system", p.system_weight), ("servers", p.servers_weight)] {
        let w = if on { weight } else { group_weight(group) };
        match write(&root.join(group).join("cpu.weight"), &w.to_string()) {
            Ok(()) => done.push(format!("{group} CPU weight {w}")),
            Err(e) => done.push(format!("{group}: {e}")),
        }
    }
    let n = cores();
    if p.background_cores > 0 && n >= 6 {
        let _ = write(&root.join("cgroup.subtree_control"), "+cpuset");
        let cpus = if on { format!("{}-{}", n - p.background_cores.min(n - 1), n - 1) } else { String::new() };
        for group in ["system", "servers"] {
            match write(&root.join(group).join("cpuset.cpus"), &cpus) {
                Ok(()) => done.push(format!("{group} on {}", if on { format!("cores {cpus}") } else { "every core".into() })),
                Err(e) => done.push(format!("{group}: {e}")),
            }
        }
    }
    if p.performance {
        match power(if on { "on" } else { "off" }) {
            Ok(()) => done.push(format!("power mode {}", if on { "performance" } else { "as before" })),
            Err(e) => done.push(format!("power mode: {e}")),
        }
    }
    done
}

/// Asks transom-powerd to hold its performance mode for a game, or let go.
fn power(state: &str) -> Result<(), String> {
    use std::io::Write;
    let mut s = UnixStream::connect("/run/transom/power.sock").map_err(|e| format!("transom-powerd isn't there ({e})"))?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    writeln!(s, "game {state}").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| e.to_string())?;
    if reply.starts_with("error") { Err(reply.trim().to_string()) } else { Ok(()) }
}

/// The caller's own cgroup, if it is a program's or bottle's in a session.
fn game_cgroup(pid: i32) -> Option<PathBuf> {
    let own = transom_config::session::cgroup_of(&pid.to_string())?;
    let session = transom_config::session::session_root(&own)?;
    let rest = own.strip_prefix(session)?.trim_start_matches('/');
    let first = rest.split('/').next()?;
    (first.starts_with("app-") || first.starts_with("bottle-")).then(|| PathBuf::from(format!("{CGROUP_ROOT}{session}/{first}")))
}

pub fn status(conn: &UnixStream) -> Result<(), String> {
    let names: Vec<String> = GAMES.lock().unwrap().iter().map(|g| g.name.clone()).collect();
    proto::send(conn, &["ok", &names.join(", ")]).map_err(|e| e.to_string())
}

/// The owner of a process (its real uid).
fn owner(pid: i32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

pub fn start(conn: &UnixStream, reader: &mut BufReader<UnixStream>, uid: u32, pid: i32, name: &str, game: Option<i32>) -> Result<(), String> {
    if crate::secure::for_caller(uid, pid).is_none() {
        crate::log(&format!("game mode for {name}: refused: uid {uid} isn't in a desktop at the computer"));
        return proto::send(conn, &["error", "Game Mode is for programs in the desktop of the person at the computer"]).map_err(|e| e.to_string());
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    // The game named by the asker must be the asker's own.
    let cgroup = match game {
        Some(g) if owner(g) == Some(uid) => game_cgroup(g),
        Some(g) => {
            crate::log(&format!("game mode for {name}: refused: process {g} isn't uid {uid}'s"));
            return proto::send(conn, &["error", "that process isn't yours"]).map_err(|e| e.to_string());
        }
        None => game_cgroup(pid),
    };
    let id = {
        let mut n = NEXT.lock().unwrap();
        *n += 1;
        *n
    };
    let first = {
        let mut games = GAMES.lock().unwrap();
        games.push(Game { id, name: name.clone() });
        games.len() == 1
    };
    let mut done = Vec::new();
    if let Some(c) = &cgroup {
        let w = plan().game_weight;
        match write(&c.join("cpu.weight"), &w.to_string()) {
            Ok(()) => done.push(format!("{} CPU weight {w}", c.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default())),
            Err(e) => done.push(e),
        }
    }
    if first {
        done.extend(system(true));
    }
    crate::log(&format!("game mode on for {name} (process {pid}): {}", if done.is_empty() { "already on".into() } else { done.join(", ") }));
    proto::send(conn, &["ok"]).map_err(|e| e.to_string())?;
    // Held until the launcher closes the connection (the game ended).
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
        line.clear();
    }
    let last = {
        let mut games = GAMES.lock().unwrap();
        games.retain(|g| g.id != id);
        games.is_empty()
    };
    if let Some(c) = &cgroup {
        // Back to the usual weight, if the cgroup is still there.
        let _ = write(&c.join("cpu.weight"), "100");
    }
    let undone = if last { system(false) } else { Vec::new() };
    crate::log(&format!("game mode off for {name}{}", if last { format!(": {}", undone.join(", ")) } else { " (another game still runs)".into() }));
    Ok(())
}

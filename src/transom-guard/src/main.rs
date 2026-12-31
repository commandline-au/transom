//! transom-guard (docs/security.md): the ransomware tripwire (a bottle
//! changing many of the person's existing files fast is frozen and the
//! person asked) and File history (hourly versioned copies of the people's
//! folders to a USB drive bottles never see). Root, as the drive service:
//! it watches every filesystem, freezes cgroups and mounts the backup drive.
//!
//! Its socket (`transom_config::guard::SOCKET`) takes one request per
//! connection: tab-separated words on a line; answers are lines ending in
//! a lone `.`. `watch` keeps the connection and sends the person's events.

mod backup;
mod tripwire;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use transom_config::guard;

/// A bottle the tripwire froze.
#[derive(Debug, Clone)]
pub struct Event {
    pub id: u32,
    pub time: u64,
    pub uid: u32,
    pub user: String,
    pub bottle: String,
    /// The program's name, for people.
    pub name: String,
    pub count: usize,
    /// A few of the files it changed.
    pub examples: Vec<String>,
    /// The bottle's cgroup folder.
    pub cgroup: String,
    /// frozen, stopped, continued, allowed, gone.
    pub state: String,
}

impl Event {
    pub fn line(&self) -> String {
        format!("event\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", self.id, self.time, self.user, self.bottle, self.name, self.count, self.state, self.examples.join("|"))
    }
}

#[derive(Default)]
pub struct Shared {
    pub events: Vec<Event>,
    pub next_id: u32,
    /// (user, bottle) the person always allows.
    pub allowed: Vec<(String, String)>,
    /// Connections watching for events, by uid.
    pub watchers: Vec<(u32, UnixStream)>,
    pub backup: backup::Status,
    /// Bottles the person let continue: their counts start again.
    pub reset: Vec<String>,
}

pub type State = Arc<Mutex<Shared>>;

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn log(msg: &str) {
    println!("{msg}");
}

/// Sends a line to every watcher of `uid` (and root's), dropping the dead.
pub fn tell(s: &mut Shared, uid: Option<u32>, line: &str) {
    s.watchers.retain_mut(|(w, conn)| {
        if uid.is_some_and(|u| u != *w) && *w != 0 {
            return true;
        }
        conn.write_all(format!("{line}\n").as_bytes()).is_ok()
    });
}

fn load_allowed() -> Vec<(String, String)> {
    let text = std::fs::read_to_string(guard::STATE).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('=')).filter(|(k, _)| k.trim().starts_with("allow")).filter_map(|(_, v)| v.split_once(':')).map(|(u, b)| (u.trim().to_string(), b.trim().to_string())).collect()
}

pub fn save_allowed(list: &[(String, String)]) {
    // INI keys can't repeat: one numbered key per program.
    let mut text = String::from("; transom-guard's state (docs/security.md): programs a person always allows\n; to change many files (the tripwire leaves them alone), as person:bottle.\n[tripwire]\n");
    for (n, (u, b)) in list.iter().enumerate() {
        text.push_str(&format!("allow{} = {u}:{b}\n", n + 1));
    }
    let _ = std::fs::create_dir_all("/config/security");
    let tmp = format!("{}.new", guard::STATE);
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, guard::STATE);
    }
}

fn peer(s: &UnixStream) -> Option<(u32, u32)> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, &mut cred as *mut _ as *mut libc::c_void, &mut len) };
    (r == 0).then_some((cred.uid, cred.pid as u32))
}

fn handle(state: &State, mut conn: UnixStream) {
    let Some((uid, _)) = peer(&conn) else { return };
    conn.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut line = String::new();
    if BufReader::new(&conn).take_line(&mut line).is_err() {
        return;
    }
    conn.set_read_timeout(None).ok();
    let words: Vec<&str> = line.trim_end_matches(['\n', '\r']).split('\t').collect();
    let user = transom_config::user_name(uid);
    let mut out: Vec<String> = Vec::new();
    match words.as_slice() {
        ["watch"] => {
            let mut s = state.lock().unwrap();
            for e in s.events.iter().filter(|e| e.state == "frozen" && (uid == 0 || e.uid == uid)) {
                let _ = conn.write_all(format!("{}\n", e.line()).as_bytes());
            }
            if let Some(n) = backup::overdue_line(&s.backup) {
                let _ = conn.write_all(format!("{n}\n").as_bytes());
            }
            // A watcher that doesn't read must never hold the tripwire up:
            // writes to it give up quickly, and it is dropped. At most 4
            // per account.
            if s.watchers.iter().filter(|(w, _)| *w == uid).count() >= 4 {
                return;
            }
            if let Ok(c) = conn.try_clone() {
                c.set_write_timeout(Some(Duration::from_millis(200))).ok();
                s.watchers.push((uid, c));
            }
            return;
        }
        ["status"] => {
            let s = state.lock().unwrap();
            let sec = transom_config::security();
            out.push(format!("tripwire\t{}\t{}\t{}", if sec.tripwire { "on" } else { "off" }, sec.tripwire_files, sec.tripwire_seconds.as_secs()));
            for e in s.events.iter().rev().take(20).filter(|e| uid == 0 || e.uid == uid) {
                out.push(e.line());
            }
            for (u, b) in s.allowed.iter().filter(|(u, _)| uid == 0 || *u == user) {
                out.push(format!("allowed\t{u}\t{b}"));
            }
            out.push(backup::status_line(&s.backup, &sec));
        }
        ["answer", id, what] => out.push(answer(state, uid, &user, id, what)),
        ["watch-again", bottle] => {
            let mut s = state.lock().unwrap();
            s.allowed.retain(|(u, b)| !(*u == user && b == bottle));
            save_allowed(&s.allowed);
            out.push(format!("ok The tripwire watches {bottle} again."));
        }
        ["backup-now"] => {
            backup::request(state);
            out.push("ok A backup starts now (if the backup drive is plugged in).".into());
        }
        ["versions", path] => out.extend(backup::versions(state, uid, path)),
        ["restore", stamp, path, dest] => out.push(backup::restore(state, uid, stamp, path, dest)),
        _ => out.push("error unknown request".into()),
    }
    out.push(".".into());
    let _ = conn.write_all((out.join("\n") + "\n").as_bytes());
}

/// The person's answer to a frozen bottle.
fn answer(state: &State, uid: u32, user: &str, id: &str, what: &str) -> String {
    let mut s = state.lock().unwrap();
    let Some(i) = s.events.iter().position(|e| e.id.to_string() == id && (uid == 0 || e.uid == uid)) else { return "error no such event (or not yours)".into() };
    if s.events[i].state != "frozen" {
        return format!("error it was already answered ({})", s.events[i].state);
    }
    let e = s.events[i].clone();
    let w = |f: &str, v: &str| std::fs::write(format!("{}/{f}", e.cgroup), v);
    let (state_word, msg) = match what {
        "stop" => {
            let _ = w("cgroup.kill", "1");
            let _ = w("cgroup.freeze", "0");
            ("stopped", format!("{} was stopped.", e.name))
        }
        "continue" => {
            let _ = w("cgroup.freeze", "0");
            s.reset.push(e.cgroup.clone());
            ("continued", format!("{} continues; the tripwire still watches it.", e.name))
        }
        "always" => {
            let _ = w("cgroup.freeze", "0");
            let key = (e.user.clone(), e.bottle.clone());
            if !s.allowed.contains(&key) {
                s.allowed.push(key);
            }
            save_allowed(&s.allowed);
            ("allowed", format!("{} continues, and the tripwire leaves it alone from now on.", e.name))
        }
        _ => return "error answer stop, continue or always".into(),
    };
    s.events[i].state = state_word.into();
    log(&format!("tripwire: {} answered {what} for {} ({}), event {}", user, e.bottle, e.name, e.id));
    let line = s.events[i].line();
    tell(&mut s, Some(e.uid), &line);
    format!("ok {msg}")
}

trait TakeLine {
    fn take_line(&mut self, s: &mut String) -> std::io::Result<usize>;
}

impl<R: BufRead> TakeLine for R {
    /// One line of at most 64 KB.
    fn take_line(&mut self, s: &mut String) -> std::io::Result<usize> {
        let n = std::io::Read::take(self, 65536).read_line(s)?;
        Ok(n)
    }
}

fn main() {
    let state: State = Arc::new(Mutex::new(Shared { allowed: load_allowed(), next_id: 1, ..Default::default() }));
    let _ = std::fs::create_dir_all("/run/transom");
    let _ = std::fs::remove_file(guard::SOCKET);
    let listener = match UnixListener::bind(guard::SOCKET) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("transom-guard: {}: {e}", guard::SOCKET);
            std::process::exit(1);
        }
    };
    let _ = std::fs::set_permissions(guard::SOCKET, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    {
        let st = state.clone();
        std::thread::spawn(move || tripwire::run(st));
    }
    {
        let st = state.clone();
        std::thread::spawn(move || backup::run(st));
    }
    log("transom-guard: watching (the tripwire) and ready (File history)");
    let open: Arc<Mutex<HashMap<u32, usize>>> = Arc::new(Mutex::new(HashMap::new()));
    for conn in listener.incoming().flatten() {
        // At most 16 connections at once per account (watchers aside).
        let uid = peer(&conn).map(|p| p.0).unwrap_or(u32::MAX);
        {
            let mut o = open.lock().unwrap();
            let n = o.entry(uid).or_insert(0);
            if *n >= 16 {
                continue;
            }
            *n += 1;
        }
        let (st, open) = (state.clone(), open.clone());
        std::thread::spawn(move || {
            handle(&st, conn);
            if let Some(n) = open.lock().unwrap().get_mut(&uid) {
                *n = n.saturating_sub(1);
            }
        });
    }
}

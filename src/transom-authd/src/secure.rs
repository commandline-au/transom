//! The secure prompt (design 3.3): for requests made from a desktop
//! session, the password is asked by the compositor itself, which dims the
//! screen, takes all input and lets nothing draw over its prompt. The
//! password goes from the compositor to authd; the program asking never
//! sees it.
//!
//! A desktop's compositor registers at start (`prompt-register`) and keeps
//! the connection open. authd only trusts it if it is the installed
//! compositor (/usr/bin/transom-compositor, from the verified system image).
//! Conversation (one line per message, as in proto.rs):
//!
//!   authd:      ask <n> <kind> <what> <user> <program> [<question>]
//!               (kind: live, self, admin; question: the prompt's heading,
//!               "Do you want to allow this change?" without one)
//!   compositor: answer <n> approve <name> <password>  |  answer <n> cancel
//!   authd:      refused <n> <why>   (the prompt stays up to try again)
//!               done <n>            (approved, or given up: the prompt closes)

use std::collections::HashMap;
use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use transom_config::proto;

const COMPOSITOR: &str = "/usr/bin/transom-compositor";

pub struct Compositor {
    uid: u32,
    /// Its process (the desktop's shell is its child).
    pid: i32,
    /// The desktop session's cgroup; requests from inside it are asked here.
    cgroup: String,
    writer: Mutex<UnixStream>,
    waiting: Mutex<HashMap<u64, Sender<Vec<String>>>>,
}

static ALL: Mutex<Vec<Arc<Compositor>>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn cgroup_of(pid: i32) -> String {
    let cg = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    cg.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("").trim().to_string()
}

/// A compositor registers; this thread then reads its answers until it goes.
pub fn register(conn: UnixStream, uid: u32, pid: i32) -> Result<(), String> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default();
    if exe != std::path::Path::new(COMPOSITOR) {
        crate::log(&format!("secure prompt: refused registration by {} (uid {uid}): not {COMPOSITOR}", exe.display()));
        return proto::send(&conn, &["error", "only the installed compositor may show the secure prompt"]).map_err(|e| e.to_string());
    }
    // And one started by the sign-in program (root) itself: its program
    // file alone could be started by any program of the account, under its
    // control (the maintainer's decision, 2026-11-24). Nothing in a session
    // adopts orphans, so only transom-login's own children have it as their
    // parent, and only a process's ancestors may trace it (Yama).
    if !started_by_login(pid) {
        crate::log(&format!("secure prompt: refused registration by process {pid} (uid {uid}): not started by transom-login"));
        return proto::send(&conn, &["error", "only the desktop started at sign-in may show the secure prompt"]).map_err(|e| e.to_string());
    }
    // The compositor sits in the session's cgroup (transom-login made it):
    // requests from anywhere in that session are asked here.
    let own = cgroup_of(pid);
    let cgroup = transom_config::session::session_root(&own).unwrap_or(&own).to_string();
    let c = Arc::new(Compositor { uid, pid, cgroup: cgroup.clone(), writer: Mutex::new(conn.try_clone().map_err(|e| e.to_string())?), waiting: Mutex::new(HashMap::new()) });
    ALL.lock().unwrap().push(c.clone());
    crate::log(&format!("secure prompt: the desktop of uid {uid} ({cgroup}) registered"));
    crate::keyring::desktop_started(uid);
    proto::send(&conn, &["ok"]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(conn);
    while let Ok(Some(msg)) = proto::recv(&mut r) {
        if msg.first().map(String::as_str) != Some("answer") || msg.len() < 3 {
            continue;
        }
        let Ok(n) = msg[1].parse::<u64>() else { continue };
        if let Some(tx) = c.waiting.lock().unwrap().get(&n) {
            let _ = tx.send(msg[2..].to_vec());
        }
    }
    ALL.lock().unwrap().retain(|x| !Arc::ptr_eq(x, &c));
    // Anyone still waiting gets a cancel.
    for (_, tx) in c.waiting.lock().unwrap().drain() {
        let _ = tx.send(vec!["cancel".into()]);
    }
    crate::log(&format!("secure prompt: the desktop of uid {uid} left"));
    crate::keyring::desktop_ended(uid);
    Ok(())
}

/// A process's parent and its user (/proc/PID/status).
pub fn parent_of(pid: i32) -> Option<(i32, u32)> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let ppid = s.lines().find_map(|l| l.strip_prefix("PPid:"))?.trim().parse().ok()?;
    let uid = s.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()?;
    Some((ppid, uid))
}

fn exe_of(pid: i32) -> std::path::PathBuf {
    std::fs::read_link(format!("/proc/{pid}/exe")).unwrap_or_default()
}

/// Whether a process is a child of root's transom-login.
fn started_by_login(pid: i32) -> bool {
    parent_of(pid).is_some_and(|(ppid, _)| parent_of(ppid).is_some_and(|(_, uid)| uid == 0) && exe_of(ppid) == std::path::Path::new("/usr/lib/transom/transom-login"))
}

/// Whether a process was started by the desktop's own shell (the start
/// menu, the taskbar, the desktop): its parent is transom-shell, a child
/// of a registered compositor of the same account. Such a process can't
/// have been started under another program's control.
pub fn started_by_desktop(uid: u32, pid: i32) -> bool {
    let Some((shell, _)) = parent_of(pid) else { return false };
    let comm = std::fs::read_to_string(format!("/proc/{shell}/comm")).unwrap_or_default();
    if comm.trim() != "transom-shell" || !exe_of(shell).starts_with("/usr/bin/") {
        return false;
    }
    let Some((comp, shell_uid)) = parent_of(shell) else { return false };
    shell_uid == uid && ALL.lock().unwrap().iter().any(|c| c.uid == uid && c.pid == comp)
}

/// The desktop a caller is part of, if any.
pub fn for_caller(uid: u32, pid: i32) -> Option<Arc<Compositor>> {
    let cg = cgroup_of(pid);
    ALL.lock().unwrap().iter().find(|c| c.uid == uid && !c.cgroup.is_empty() && (cg == c.cgroup || cg.starts_with(&format!("{}/", c.cgroup)))).cloned()
}

pub struct Ask {
    pub n: u64,
    pub answers: Receiver<Vec<String>>,
    comp: Arc<Compositor>,
}

impl Compositor {
    pub fn ask(self: &Arc<Self>, kind: &str, what: &str, user: &str, program: &str) -> Result<Ask, String> {
        self.ask_with(kind, what, user, program, None)
    }

    /// As `ask`, with the prompt's heading (`question`) given.
    pub fn ask_with(self: &Arc<Self>, kind: &str, what: &str, user: &str, program: &str, question: Option<&str>) -> Result<Ask, String> {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = channel();
        self.waiting.lock().unwrap().insert(n, tx);
        let n_text = n.to_string();
        let mut fields = vec!["ask", &n_text, kind, what, user, program];
        if let Some(q) = question {
            fields.push(q);
        }
        proto::send(&*self.writer.lock().unwrap(), &fields).map_err(|e| e.to_string())?;
        Ok(Ask { n, answers: rx, comp: self.clone() })
    }
}

impl Ask {
    pub fn refused(&self, why: &str) {
        let _ = proto::send(&*self.comp.writer.lock().unwrap(), &["refused", &self.n.to_string(), why]);
    }
}

impl Drop for Ask {
    fn drop(&mut self) {
        self.comp.waiting.lock().unwrap().remove(&self.n);
        let _ = proto::send(&*self.comp.writer.lock().unwrap(), &["done", &self.n.to_string()]);
    }
}

/// What a caller is, for the prompt: "transom (admin config set ...)".
pub fn program_of(pid: i32) -> String {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let name = exe.as_ref().and_then(|e| e.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("process {pid}"));
    let path = exe.map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    if path.is_empty() { name } else { format!("{name} ({path})") }
}

//! Processes and where they come from (design 1, rule 2: nothing hidden).
//! Shared by `transom ps` and Task Manager.

use crate::Config;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub kthread: bool,
    pub cgroup: String,
    /// The command line (or [name] for kernel threads).
    pub cmd: String,
    /// The program's short name.
    pub comm: String,
    /// User plus system processor time, in clock ticks.
    pub ticks: u64,
    /// Resident memory in bytes.
    pub rss: u64,
}

pub fn read(pid: i32) -> Option<Proc> {
    let dir = PathBuf::from(format!("/proc/{pid}"));
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    let close = stat.rfind(')')?;
    let comm = stat[stat.find('(')? + 1..close].to_string();
    let fields: Vec<&str> = stat[close + 2..].split(' ').collect();
    let flags: u64 = fields.get(6)?.parse().ok()?;
    let ppid: i32 = fields.get(1)?.parse().ok()?;
    let ticks = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
    let rss = fields.get(21)?.parse::<u64>().ok()? * page;
    let status = std::fs::read_to_string(dir.join("status")).ok()?;
    let uid = status.lines().find_map(|l| l.strip_prefix("Uid:")).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse().ok()).unwrap_or(0);
    let cgroup = std::fs::read_to_string(dir.join("cgroup")).ok()?.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("").to_string();
    let raw = std::fs::read(dir.join("cmdline")).unwrap_or_default();
    let cmd = if raw.is_empty() { format!("[{comm}]") } else { String::from_utf8_lossy(&raw).trim_end_matches('\0').replace('\0', " ") };
    Some(Proc { pid, ppid, uid, kthread: flags & 0x0020_0000 != 0, cgroup, cmd, comm, ticks, rss })
}

/// Every process now, by process ID.
pub fn all() -> Vec<Proc> {
    let mut pids: Vec<i32> = std::fs::read_dir("/proc").map(|rd| rd.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok()).collect()).unwrap_or_default();
    pids.sort();
    pids.into_iter().filter_map(read).collect()
}

/// What started a process, judged by its cgroup; false if it is unknown.
pub fn origin(p: &Proc, config: &Config) -> (String, bool) {
    if p.pid == 1 {
        return ("transom-init".into(), true);
    }
    if p.kthread {
        return ("kernel thread".into(), true);
    }
    // Programs the kernel itself starts (modprobe for a module it needs,
    // hotplug helpers): children of a kernel thread (a kworker, or
    // kthreadd), in the root cgroup.
    if matches!(p.cgroup.as_str(), "" | "/") && (p.ppid == 2 || read(p.ppid).is_some_and(|q| q.kthread)) {
        return ("kernel helper".into(), true);
    }
    let parts: Vec<&str> = p.cgroup.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        [g] if *g == crate::INIT_GROUP => ("transom-init helper".into(), true),
        [_, _, sub, b, ..] if sub.starts_with("session-") && b.starts_with("bottle-") => (format!("bottle {} of {}", &b[7..], &sub[8..]), true),
        [_, unit, sub, app, ..] if sub.starts_with("session-") && app.starts_with("app-") => {
            let tty = unit.split_once('@').map_or(*unit, |(_, t)| t);
            (format!("{} in the session of {} on {tty}", &app[4..], &sub[8..]), true)
        }
        [_, unit, sub, ..] if sub.starts_with("session-") => {
            let tty = unit.split_once('@').map_or(*unit, |(_, t)| t);
            (format!("session of {} on {tty}", &sub[8..]), true)
        }
        [_, "authd", sub, ..] if sub.starts_with("admin-shell-") => {
            let who = sub[12..].rsplit_once('-').map_or(&sub[12..], |(w, _)| w);
            (format!("administrator shell for {who}"), true)
        }
        [_, "sshd", ..] if p.uid != 0 => (format!("SSH session of {}", crate::user_name(p.uid)), true),
        [group, unit, ..] if crate::GROUPS.contains(group) => {
            let base = unit.split('@').next().unwrap_or(unit);
            match config.service(base) {
                Some(s) => (format!("service {unit} ({}:{})", s.file, s.line), true),
                None => (format!("unknown: {group} group, '{unit}' is not in the settings"), false),
            }
        }
        _ => (format!("unknown: not started by Transom (cgroup {})", if p.cgroup.is_empty() { "/" } else { &p.cgroup }), false),
    }
}

/// Asks transom-init's control socket; the data lines of its reply.
pub fn request(req: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let mut s = std::os::unix::net::UnixStream::connect(crate::CONTROL_SOCKET).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "this needs administrator rights".to_string(),
        _ => format!("cannot reach transom-init ({}): {e}", crate::CONTROL_SOCKET),
    })?;
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut reply = String::new();
    s.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    let (first, rest) = reply.split_once('\n').unwrap_or((&reply, ""));
    if let Some(m) = first.strip_prefix("error: ") {
        return Err(m.to_string());
    }
    if first != "ok" {
        return Err(format!("unexpected reply from transom-init: {first}"));
    }
    Ok(rest.to_string())
}

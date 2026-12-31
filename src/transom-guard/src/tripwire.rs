//! The ransomware tripwire (docs/security.md, 3): fanotify on the
//! filesystems of the people's folders and other drives; each change made
//! by a process in a bottle's cgroup is counted for that bottle, once per
//! file, if the file existed before (new files, files the bottle made in
//! the last minutes and the bottle's own folder don't count). A bottle
//! reaching `[security] tripwire_files` within `tripwire_seconds` is frozen
//! (cgroup.freeze) and the person asked.

use crate::{Event, State, log, now, tell};
use std::collections::HashMap;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MASK: u64 = libc::FAN_MODIFY | libc::FAN_DELETE | libc::FAN_MOVED_FROM | libc::FAN_MOVED_TO | libc::FAN_CREATE;
/// A file a bottle made counts as its own for this long.
const OWN_FOR: Duration = Duration::from_secs(600);

/// Where a process is: (person, bottle id, the bottle's cgroup folder).
pub fn bottle_of(pid: i32) -> Option<(String, String, String)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|l| l.strip_prefix("0::"))?;
    parse_cgroup(path)
}

pub fn parse_cgroup(path: &str) -> Option<(String, String, String)> {
    let mut user = None;
    let mut so_far = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        so_far.push('/');
        so_far.push_str(part);
        if let Some(u) = part.strip_prefix("session-") {
            user = Some(u.to_string());
        } else if let Some(b) = part.strip_prefix("bottle-") {
            return Some((user?, b.to_string(), format!("{}{so_far}", transom_config::CGROUP_ROOT)));
        }
    }
    None
}

/// The bottle's own folders, whose changes never count: its layers in
/// `AppData\Bottles`, and a portable program's own folder.
fn own_folders(user: &str, bottle: &str) -> Vec<PathBuf> {
    let home = Path::new("/users").join(user);
    let mut v = vec![home.join("AppData").join("Bottles")];
    let ini = transom_config::bottle::portable_dir(&home).join(bottle).join("portable.ini");
    if let Ok(t) = std::fs::read_to_string(ini) {
        if let Some(exe) = t.lines().find_map(|l| l.strip_prefix("exe")?.trim_start().strip_prefix('=')).map(|v| PathBuf::from(v.trim())) {
            if let Some(dir) = exe.parent() {
                v.push(dir.to_path_buf());
            }
        }
    }
    v
}

fn program_name(user: &str, bottle: &str) -> String {
    if let Ok(app) = transom_config::bottle::App::load(bottle) {
        return app.name;
    }
    let home = Path::new("/users").join(user);
    let ini = transom_config::bottle::portable_dir(&home).join(bottle).join("portable.ini");
    std::fs::read_to_string(ini)
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("exe")?.trim_start().strip_prefix('=')).map(|v| Path::new(v.trim()).file_name().unwrap_or_default().to_string_lossy().into_owned()))
        .unwrap_or_else(|| bottle.to_string())
}

/// Counting for one bottle.
#[derive(Default)]
pub struct Count {
    /// Existing files changed, and when (each once).
    pub changed: HashMap<String, Instant>,
    /// Files it made, and when.
    pub made: HashMap<String, Instant>,
    pub own: Vec<PathBuf>,
}

impl Count {
    /// Notes one event; returns how many existing files it has changed
    /// within `window`.
    pub fn note(&mut self, path: &str, created: bool, deleted: bool, at: Instant, window: Duration) -> usize {
        self.made.retain(|_, t| at.duration_since(*t) < OWN_FOR);
        self.changed.retain(|_, t| at.duration_since(*t) < window);
        if self.own.iter().any(|o| Path::new(path).starts_with(o)) {
            return self.changed.len();
        }
        if created {
            self.made.insert(path.to_string(), at);
        } else if self.made.contains_key(path) {
            if deleted {
                self.made.remove(path);
            }
        } else {
            self.changed.entry(path.to_string()).or_insert(at);
        }
        self.changed.len()
    }
}

/// A watched filesystem: where it is mounted. Opened only for a moment
/// when a folder's handle is looked up (a held folder would keep a USB
/// drive busy, so it couldn't be ejected).
struct Fs {
    path: String,
}

fn fsid_of(path: &str) -> Option<[i32; 2]> {
    let c = CString::new(path).ok()?;
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    // __fsid_t is two ints.
    let raw: [i32; 2] = unsafe { std::mem::transmute(st.f_fsid) };
    Some(raw)
}

/// The mounts to watch: the people's folders and every other drive.
fn targets() -> Vec<String> {
    let mut v = vec!["/users".to_string()];
    if let Ok(m) = std::fs::read_to_string("/proc/self/mountinfo") {
        for l in m.lines() {
            if let Some(p) = l.split(' ').nth(4) {
                if p.starts_with("/volumes/") && p.matches('/').count() == 2 {
                    v.push(p.to_string());
                }
            }
        }
    }
    v
}

pub fn run(state: State) {
    let fid = unsafe { libc::fanotify_init(libc::FAN_CLASS_NOTIF | libc::FAN_CLOEXEC | libc::FAN_NONBLOCK | libc::FAN_REPORT_DFID_NAME, (libc::O_RDONLY | libc::O_LARGEFILE) as u32) };
    let plain = unsafe { libc::fanotify_init(libc::FAN_CLASS_NOTIF | libc::FAN_CLOEXEC | libc::FAN_NONBLOCK, (libc::O_RDONLY | libc::O_LARGEFILE) as u32) };
    if fid < 0 && plain < 0 {
        log(&format!("tripwire: fanotify isn't available ({}); the tripwire is off", std::io::Error::last_os_error()));
        return;
    }
    let mut marked: HashMap<String, bool> = HashMap::new();
    let mut fss: HashMap<[i32; 2], Fs> = HashMap::new();
    let mut paths: HashMap<Vec<u8>, PathBuf> = HashMap::new();
    let mut counts: HashMap<String, Count> = HashMap::new();
    let mut last_scan = Instant::now() - Duration::from_secs(60);
    let mut sec = transom_config::security();
    let mut buf = vec![0u8; 64 * 1024];
    // Where each process is, for a moment: a busy program (a game's
    // download, File Explorer copying) sends many events, read once.
    let mut whose: HashMap<i32, (Instant, Option<(String, String, String)>)> = HashMap::new();
    loop {
        if last_scan.elapsed() > Duration::from_secs(5) {
            last_scan = Instant::now();
            sec = transom_config::security();
            let now_targets = targets();
            marked.retain(|p, _| now_targets.contains(p));
            for t in now_targets {
                if marked.contains_key(&t) {
                    continue;
                }
                let c = CString::new(t.clone()).unwrap();
                let ok_fid = fid >= 0 && unsafe { libc::fanotify_mark(fid, libc::FAN_MARK_ADD | libc::FAN_MARK_FILESYSTEM, MASK, libc::AT_FDCWD, c.as_ptr()) } == 0;
                if ok_fid {
                    if let Some(id) = fsid_of(&t) {
                        fss.insert(id, Fs { path: t.clone() });
                    }
                    log(&format!("tripwire: watching {t}"));
                } else if plain >= 0 && unsafe { libc::fanotify_mark(plain, libc::FAN_MARK_ADD | libc::FAN_MARK_MOUNT, libc::FAN_MODIFY, libc::AT_FDCWD, c.as_ptr()) } == 0 {
                    log(&format!("tripwire: watching {t} (changes only: its filesystem can't report names)"));
                } else {
                    log(&format!("tripwire: {t} can't be watched: {}", std::io::Error::last_os_error()));
                }
                marked.insert(t, ok_fid);
            }
        }
        // Bottles the person let continue start counting again.
        {
            let mut s = state.lock().unwrap();
            for cg in std::mem::take(&mut s.reset) {
                counts.retain(|k, _| k != &cg);
            }
        }
        let mut fds = vec![libc::pollfd { fd: fid, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: plain, events: libc::POLLIN, revents: 0 }];
        let r = unsafe { libc::poll(fds.as_mut_ptr(), 2, 1000) };
        if r <= 0 || !sec.tripwire {
            // Off: events are read and dropped.
            if r > 0 {
                for f in [fid, plain] {
                    while f >= 0 && unsafe { libc::read(f, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) } > 0 {}
                }
            }
            continue;
        }
        let window = sec.tripwire_seconds;
        for (fd, with_fid) in [(fid, true), (plain, false)] {
            if fd < 0 {
                continue;
            }
            loop {
                let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                if n <= 0 {
                    break;
                }
                let mut off = 0usize;
                while off + 24 <= n as usize {
                    let ev_len = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                    let meta_len = u16::from_ne_bytes(buf[off + 6..off + 8].try_into().unwrap()) as usize;
                    let mask = u64::from_ne_bytes(buf[off + 8..off + 16].try_into().unwrap());
                    let efd = i32::from_ne_bytes(buf[off + 16..off + 20].try_into().unwrap());
                    let pid = i32::from_ne_bytes(buf[off + 20..off + 24].try_into().unwrap());
                    if ev_len < 24 || off + ev_len > n as usize {
                        break;
                    }
                    let rec = &buf[off..off + ev_len];
                    off += ev_len;
                    let opened = (efd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(efd) });
                    if mask & libc::FAN_Q_OVERFLOW != 0 {
                        continue;
                    }
                    let now_i = Instant::now();
                    if whose.len() > 4096 {
                        whose.retain(|_, (t, _)| now_i.duration_since(*t) < Duration::from_secs(2));
                    }
                    let entry = whose.entry(pid).or_insert_with(|| (now_i, bottle_of(pid)));
                    if now_i.duration_since(entry.0) > Duration::from_secs(2) {
                        *entry = (now_i, bottle_of(pid));
                    }
                    let Some((user, bottle, cgroup)) = entry.1.clone() else { continue };
                    let path = if with_fid { fid_path(&rec[meta_len.min(rec.len())..], &fss, &mut paths) } else { opened.as_ref().and_then(|f| std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).ok()) };
                    let Some(path) = path else { continue };
                    let p = path.to_string_lossy().into_owned();
                    if !(p.starts_with("/users/") || p.starts_with("/volumes/")) {
                        continue;
                    }
                    let c = counts.entry(cgroup.clone()).or_insert_with(|| Count { own: own_folders(&user, &bottle), ..Default::default() });
                    let created = mask & (libc::FAN_CREATE | libc::FAN_MOVED_TO) != 0 || (!with_fid && born_lately(&path));
                    let deleted = mask & (libc::FAN_DELETE | libc::FAN_MOVED_FROM) != 0;
                    let count = c.note(&p, created, deleted, Instant::now(), window);
                    if count >= sec.tripwire_files as usize {
                        let examples: Vec<String> = c.changed.keys().take(3).cloned().collect();
                        counts.remove(&cgroup);
                        freeze(&state, &user, &bottle, &cgroup, count, examples, window);
                    }
                }
            }
        }
    }
}

/// A file made in the last minutes (for drives without names in events:
/// their changes alone can't tell a new file from an old one).
fn born_lately(p: &Path) -> bool {
    let c = match CString::new(p.as_os_str().as_encoded_bytes()) {
        Ok(c) => c,
        Err(_) => return false,
    };
    let mut st: libc::statx = unsafe { std::mem::zeroed() };
    if unsafe { libc::statx(libc::AT_FDCWD, c.as_ptr(), libc::AT_SYMLINK_NOFOLLOW, libc::STATX_BTIME, &mut st) } != 0 || st.stx_mask & libc::STATX_BTIME == 0 {
        return false;
    }
    (now() as i64) - st.stx_btime.tv_sec < OWN_FOR.as_secs() as i64
}

/// The path from a DFID_NAME record (fsid, the folder's handle, the name).
fn fid_path(info: &[u8], fss: &HashMap<[i32; 2], Fs>, cache: &mut HashMap<Vec<u8>, PathBuf>) -> Option<PathBuf> {
    // fanotify_event_info_header (4) + fsid (8) + file_handle (8 + bytes) + name
    if info.len() < 4 + 8 + 8 {
        return None;
    }
    let kind = info[0];
    if kind != libc::FAN_EVENT_INFO_TYPE_DFID_NAME && kind != libc::FAN_EVENT_INFO_TYPE_OLD_DFID_NAME && kind != libc::FAN_EVENT_INFO_TYPE_NEW_DFID_NAME {
        return None;
    }
    let len = u16::from_ne_bytes([info[2], info[3]]) as usize;
    let info = &info[..len.min(info.len())];
    let fsid = [i32::from_ne_bytes(info[4..8].try_into().ok()?), i32::from_ne_bytes(info[8..12].try_into().ok()?)];
    let hbytes = u32::from_ne_bytes(info[12..16].try_into().ok()?) as usize;
    let htype = i32::from_ne_bytes(info[16..20].try_into().ok()?);
    let handle = info.get(20..20 + hbytes)?;
    let name_raw = info.get(20 + hbytes..)?;
    let name = &name_raw[..name_raw.iter().position(|&b| b == 0).unwrap_or(name_raw.len())];
    let mut key = handle.to_vec();
    key.extend_from_slice(&htype.to_ne_bytes());
    key.extend_from_slice(&fsid[0].to_ne_bytes());
    let dir = match cache.get(&key) {
        Some(d) => d.clone(),
        None => {
            let fs = fss.get(&fsid)?;
            let mut fh = vec![0u8; 8 + hbytes];
            fh[0..4].copy_from_slice(&(hbytes as u32).to_ne_bytes());
            fh[4..8].copy_from_slice(&htype.to_ne_bytes());
            fh[8..].copy_from_slice(handle);
            let mount = std::fs::File::open(&fs.path).ok()?;
            let fd = unsafe { libc::open_by_handle_at(mount.as_raw_fd(), fh.as_mut_ptr() as *mut libc::file_handle, libc::O_PATH | libc::O_CLOEXEC) };
            drop(mount);
            if fd < 0 {
                return None;
            }
            let owned = unsafe { OwnedFd::from_raw_fd(fd) };
            let d = std::fs::read_link(format!("/proc/self/fd/{}", owned.as_raw_fd())).ok()?;
            if cache.len() > 8192 {
                cache.clear();
            }
            cache.insert(key, d.clone());
            d
        }
    };
    Some(if name.is_empty() || name == b"." { dir } else { dir.join(std::ffi::OsStr::from_encoded_bytes_unchecked_safe(name)) })
}

trait FromBytes {
    fn from_encoded_bytes_unchecked_safe(b: &[u8]) -> &std::ffi::OsStr;
}

impl FromBytes for std::ffi::OsStr {
    fn from_encoded_bytes_unchecked_safe(b: &[u8]) -> &std::ffi::OsStr {
        std::os::unix::ffi::OsStrExt::from_bytes(b)
    }
}

/// Freezes the bottle and asks its person.
fn freeze(state: &State, user: &str, bottle: &str, cgroup: &str, count: usize, examples: Vec<String>, window: Duration) {
    let mut s = state.lock().unwrap();
    if s.allowed.iter().any(|(u, b)| u == user && b == bottle) {
        return;
    }
    if s.events.iter().any(|e| e.cgroup == cgroup && e.state == "frozen") {
        return;
    }
    if let Err(e) = std::fs::write(format!("{cgroup}/cgroup.freeze"), "1") {
        log(&format!("tripwire: {bottle} of {user} changed {count} files, but couldn't be frozen: {e}"));
        return;
    }
    let uid = transom_config::lookup_user(user).map(|u| u.uid).unwrap_or(u32::MAX);
    let id = s.next_id;
    s.next_id += 1;
    let e = Event { id, time: now(), uid, user: user.to_string(), bottle: bottle.to_string(), name: program_name(user, bottle), count, examples, cgroup: cgroup.to_string(), state: "frozen".into() };
    log(&format!("tripwire: froze {} ({bottle}) of {user}: {count} existing files changed within {} s (event {id})", e.name, window.as_secs()));
    let line = e.line();
    s.events.push(e);
    if s.events.len() > 100 {
        s.events.remove(0);
    }
    tell(&mut s, Some(uid), &line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cgroups_name_bottles() {
        assert_eq!(parse_cgroup("/console@tty1/session-robin/bottle-Wintest"), Some(("robin".into(), "Wintest".into(), "/sys/fs/cgroup/console@tty1/session-robin/bottle-Wintest".into())));
        assert_eq!(parse_cgroup("/console@tty1/session-robin/app-transom-explorer"), None);
        assert_eq!(parse_cgroup("/servers/stephub"), None);
    }

    #[test]
    fn counting() {
        let w = Duration::from_secs(20);
        let t = Instant::now();
        let mut c = Count { own: vec![PathBuf::from("/users/r/AppData/Bottles")], ..Default::default() };
        // New files (unzipping) don't count, nor their changes or removal.
        for i in 0..100 {
            let p = format!("/users/r/Documents/new{i}");
            c.note(&p, true, false, t, w);
            c.note(&p, false, false, t, w);
        }
        assert_eq!(c.note("/users/r/Documents/new1", false, true, t, w), 0);
        // The bottle's own folder doesn't count.
        assert_eq!(c.note("/users/r/AppData/Bottles/x/upper/save.dat", false, false, t, w), 0);
        // Existing files count once each.
        for i in 0..10 {
            c.note(&format!("/users/r/Documents/old{i}"), false, false, t, w);
            c.note(&format!("/users/r/Documents/old{i}"), false, false, t, w);
        }
        assert_eq!(c.note("/users/r/Documents/old0", false, true, t, w), 10);
        // Outside the window they go.
        assert_eq!(c.note("/users/r/Documents/late", false, false, t + Duration::from_secs(30), w), 1);
    }
}

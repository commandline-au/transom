//! File history (docs/security.md, 4): while the backup drive (`[security]
//! backup_drive`, a filesystem or LUKS UUID) is plugged in, the people's
//! folders are copied to it every `backup_every`, each version a folder in
//! which unchanged files are hard links to the previous version's, thinned
//! to every version for a day, one a day for a month, one a week after.
//! The drive is mounted only while a backup or a restore runs, at a folder
//! only root can enter; transom-volumes gives it no letter.

use crate::{State, log, now, tell};
use std::ffi::CString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use transom_config::guard;

const MAPPER: &str = "transom-backup";
/// One use of the drive at a time (a backup, a list of versions, a restore):
/// each mounts it and unmounts it after.
static DRIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Where File history's state is kept between starts.
const STATE: &str = "/config/security/backup.ini";

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub last: u64,
    pub last_bytes: u64,
    pub last_files: u64,
    pub error: String,
    pub running: bool,
    pub requested: bool,
    pub present: bool,
    pub encrypted: bool,
    pub versions: usize,
    /// When the overdue notice was last given.
    pub told_overdue: u64,
    /// Since when this backup drive has been chosen (as far as the guard
    /// has seen it): a drive just chosen hasn't missed any backup yet.
    pub chosen_since: u64,
}

pub fn status_line(s: &Status, sec: &transom_config::Security) -> String {
    format!(
        "backup\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        sec.backup_drive.as_deref().unwrap_or(""),
        if s.present { "present" } else { "absent" },
        s.last,
        s.last_bytes,
        s.versions,
        if s.running { "running" } else { "idle" },
        if s.encrypted { "encrypted" } else { "plain" },
        sec.backup_every.as_secs(),
        s.error.replace(['\t', '\n'], " ")
    )
}

/// A notice when no backup has been made for too long.
pub fn overdue_line(s: &Status) -> Option<String> {
    let sec = transom_config::security();
    sec.backup_drive.as_ref()?;
    let warn = sec.backup_warn_after.as_secs();
    if s.last == 0 {
        return (s.chosen_since > 0 && now().saturating_sub(s.chosen_since) > warn).then(|| "notice\tbackup-never\t0".into());
    }
    let since = now().saturating_sub(s.last);
    (since > warn).then(|| format!("notice\tbackup-overdue\t{}", since / 86400))
}

pub fn request(state: &State) {
    state.lock().unwrap().backup.requested = true;
}

fn load_status() -> Status {
    let t = fs::read_to_string(STATE).unwrap_or_default();
    let g = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default();
    Status { last: g("last").parse().unwrap_or(0), last_bytes: g("bytes").parse().unwrap_or(0), last_files: g("files").parse().unwrap_or(0), error: g("error"), ..Default::default() }
}

fn save_status(s: &Status) {
    let text = format!("; File history's last backup (docs/security.md).\n[backup]\nlast = {}\nbytes = {}\nfiles = {}\nerror = {}\n", s.last, s.last_bytes, s.last_files, s.error.replace('\n', " "));
    let _ = fs::create_dir_all("/config/security");
    let _ = fs::write(STATE, text);
}

/// The backup drive's device, if it is plugged in: (device, encrypted).
fn device(uuid: &str) -> Option<(String, bool)> {
    // udev's link (no program run every few seconds); blkid without udev.
    let by_uuid = Path::new("/dev/disk/by-uuid");
    let dev = if by_uuid.is_dir() {
        fs::canonicalize(by_uuid.join(uuid)).ok()?.to_string_lossy().into_owned()
    } else {
        let out = std::process::Command::new("blkid").args(["-U", uuid]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    if dev.is_empty() {
        return None;
    }
    // LUKS2's header starts with "LUKS\xba\xbe".
    let mut head = [0u8; 6];
    let luks = fs::File::open(&dev).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok() && &head == b"LUKS\xba\xbe";
    Some((dev, luks))
}

/// The mounted drive; unmounted (and closed) when dropped.
struct Mounted {
    luks: bool,
}

impl Mounted {
    fn open(uuid: &str) -> Result<(Mounted, bool), String> {
        let (dev, luks) = device(uuid).ok_or("the backup drive isn't plugged in")?;
        let _ = fs::create_dir_all(guard::MOUNT);
        let _ = fs::set_permissions(Path::new(guard::MOUNT).parent().unwrap(), fs::Permissions::from_mode(0o700));
        let fsdev = if luks {
            if !Path::new(&format!("/dev/mapper/{MAPPER}")).exists() {
                let st = std::process::Command::new("/usr/bin/cryptsetup").args(["open", "--key-file", guard::BACKUP_KEY, &dev, MAPPER]).stderr(std::process::Stdio::null()).status().map_err(|e| e.to_string())?;
                if !st.success() {
                    return Err("the backup drive can't be opened with this computer's key".into());
                }
            }
            format!("/dev/mapper/{MAPPER}")
        } else {
            dev
        };
        let src = CString::new(fsdev).unwrap();
        let dst = CString::new(guard::MOUNT).unwrap();
        let r = unsafe { libc::mount(src.as_ptr(), dst.as_ptr(), c"ext4".as_ptr(), libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, std::ptr::null()) };
        if r != 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EBUSY) {
                if luks {
                    close_luks();
                }
                return Err(format!("the backup drive can't be mounted: {e}"));
            }
        }
        Ok((Mounted { luks }, luks))
    }
}

fn close_luks() {
    let _ = std::process::Command::new("/usr/bin/cryptsetup").args(["close", MAPPER]).stderr(std::process::Stdio::null()).status();
}

impl Drop for Mounted {
    fn drop(&mut self) {
        let dst = CString::new(guard::MOUNT).unwrap();
        unsafe { libc::sync() };
        if unsafe { libc::umount2(dst.as_ptr(), 0) } != 0 {
            // Pulled out: let go of it all the same.
            unsafe { libc::umount2(dst.as_ptr(), libc::MNT_DETACH) };
        }
        if self.luks {
            close_luks();
        }
    }
}

fn host_dir() -> PathBuf {
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_else(|_| "transom".into()).trim().to_string();
    Path::new(guard::MOUNT).join(guard::HISTORY).join(host)
}

/// The finished versions, oldest first: (stamp, folder).
fn list_versions(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir).map(|rd| rd.flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        is_stamp(&n).then(|| (n, e.path()))
    }).collect()).unwrap_or_default();
    v.sort();
    v
}

/// A finished version's name: `20261205-140300`.
fn is_stamp(n: &str) -> bool {
    n.len() == 15 && n.as_bytes()[8] == b'-' && n.bytes().filter(u8::is_ascii_digit).count() == 14
}

/// `20261205-140300` (UTC) and back.
fn stamp(t: u64) -> String {
    let days = (t / 86400) as i64;
    let (y, m, d) = civil(days);
    let s = t % 86400;
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn unstamp(s: &str) -> u64 {
    let n = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let days = days_from_civil(n(0, 4), n(4, 6), n(6, 8));
    (days * 86400 + n(9, 11) * 3600 + n(11, 13) * 60 + n(13, 15)).max(0) as u64
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Which versions thinning keeps (by their times, oldest first): all in
/// the last `hourly`, the newest of each day for `daily` more, the newest
/// of each week after; the newest always.
pub fn keep(times: &[u64], at: u64, hourly: u64, daily: u64) -> Vec<bool> {
    let mut keep = vec![false; times.len()];
    let mut seen_day = std::collections::HashSet::new();
    let mut seen_week = std::collections::HashSet::new();
    for i in (0..times.len()).rev() {
        let age = at.saturating_sub(times[i]);
        keep[i] = if i == times.len() - 1 || age < hourly {
            true
        } else if age < hourly + daily {
            seen_day.insert(times[i] / 86400)
        } else {
            // Weeks from the epoch (Thursday-based, which is fine for thinning).
            seen_week.insert(times[i] / (7 * 86400))
        };
    }
    keep
}

/// Skipped in every home folder: caches, the trash, and the Windows
/// folders in bottles' layers (rebuilt from the system).
pub fn skipped(rel: &Path) -> bool {
    let s = rel.to_string_lossy();
    let parts: Vec<&str> = s.split('/').collect();
    // rel is PERSON/...
    let home_rel = parts.get(1..).unwrap_or(&[]);
    matches!(home_rel, [".cache", ..] | [".local", "share", "Trash", ..] | ["AppData", "Bottles", "Portable", ".base", ..] | [".var", "app", _, "cache", ..])
        || (home_rel.starts_with(&["AppData", "Bottles"]) && s.contains("/drive_c/windows"))
}

struct Run {
    files: u64,
    bytes: u64,
    oldest_first: Vec<PathBuf>,
}

#[derive(Debug)]
enum Stop {
    /// The drive went away or failed.
    Gone(String),
    Full,
}

fn is_gone(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EIO) | Some(libc::ENODEV) | Some(libc::ENXIO) | Some(libc::EROFS)) || e.kind() == ErrorKind::NotConnected
}

fn set_meta(p: &Path, m: &fs::Metadata) {
    let c = CString::new(p.as_os_str().as_encoded_bytes()).unwrap();
    unsafe {
        libc::lchown(c.as_ptr(), m.uid(), m.gid());
        if !m.file_type().is_symlink() {
            libc::chmod(c.as_ptr(), m.mode() & 0o7777 & !0o6000);
        }
        let times = [libc::timespec { tv_sec: m.atime(), tv_nsec: m.atime_nsec() }, libc::timespec { tv_sec: m.mtime(), tv_nsec: m.mtime_nsec() }];
        libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW);
    }
}

/// Copies `src` (in the people's folders) to `dst`, a hard link to `prev`
/// when that is the same file as last time.
fn copy_tree(src: &Path, dst: &Path, prev: Option<&Path>, rel: &Path, run: &mut Run) -> Result<(), Stop> {
    let m = match fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(_) => return Ok(()),
    };
    if skipped(rel) {
        return Ok(());
    }
    let ft = m.file_type();
    if ft.is_dir() {
        if let Err(e) = fs::create_dir(dst) {
            if is_gone(&e) {
                return Err(Stop::Gone(e.to_string()));
            }
            if e.raw_os_error() == Some(libc::ENOSPC) {
                return Err(Stop::Full);
            }
        }
        let mut entries: Vec<_> = fs::read_dir(src).map(|rd| rd.flatten().collect()).unwrap_or_default();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let n = e.file_name();
            copy_tree(&e.path(), &dst.join(&n), prev.map(|p| p.join(&n)).as_deref(), &rel.join(&n), run)?;
        }
        set_meta(dst, &m);
        return Ok(());
    }
    if ft.is_symlink() {
        if let Ok(t) = fs::read_link(src) {
            let _ = std::os::unix::fs::symlink(t, dst);
            set_meta(dst, &m);
        }
        return Ok(());
    }
    if !ft.is_file() {
        return Ok(());
    }
    run.files += 1;
    if let Some(p) = prev {
        if let Ok(pm) = fs::symlink_metadata(p) {
            if pm.is_file() && pm.len() == m.len() && pm.mtime() == m.mtime() && pm.mtime_nsec() == m.mtime_nsec() && pm.uid() == m.uid() && pm.gid() == m.gid() && pm.mode() & 0o777 == m.mode() & 0o777 {
                match fs::hard_link(p, dst) {
                    Ok(()) => return Ok(()),
                    Err(e) if is_gone(&e) => return Err(Stop::Gone(e.to_string())),
                    // Too many links to one file (ext4's 65000): copied instead.
                    Err(_) => {}
                }
            }
        }
    }
    loop {
        match copy_file(src, dst) {
            Ok(n) => {
                run.bytes += n;
                set_meta(dst, &m);
                return Ok(());
            }
            Err(e) if e.raw_os_error() == Some(libc::ENOSPC) => {
                let _ = fs::remove_file(dst);
                // Room made by thinning: the oldest version goes.
                if run.oldest_first.is_empty() {
                    return Err(Stop::Full);
                }
                let old = run.oldest_first.remove(0);
                log(&format!("backup: the drive is full; removing the oldest version {}", old.display()));
                let _ = fs::remove_dir_all(&old);
            }
            Err(e) if is_gone(&e) => return Err(Stop::Gone(e.to_string())),
            // A file that vanished or can't be read: skipped.
            Err(_) => return Ok(()),
        }
    }
}

fn copy_file(src: &Path, dst: &Path) -> std::io::Result<u64> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut s = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NOATIME).open(src).or_else(|_| fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(src))?;
    let mut d = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(dst)?;
    let n = std::io::copy(&mut s, &mut d)?;
    d.sync_data()?;
    Ok(n)
}

/// One backup, the drive mounted. Returns (files, bytes, versions kept).
fn back_up(sec: &transom_config::Security) -> Result<(u64, u64, usize), String> {
    let dir = host_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = fs::set_permissions(Path::new(guard::MOUNT).join(guard::HISTORY), fs::Permissions::from_mode(0o755));
    // An unfinished version from a backup that was cut short goes first.
    for e in fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        if e.file_name().to_string_lossy().ends_with(".partial") {
            let _ = fs::remove_dir_all(e.path());
        }
    }
    let versions = list_versions(&dir);
    let prev = versions.last().map(|v| v.1.clone());
    let name = stamp(now());
    let partial = dir.join(format!("{name}.partial"));
    fs::create_dir(&partial).map_err(|e| e.to_string())?;
    let mut run = Run { files: 0, bytes: 0, oldest_first: versions.iter().take(versions.len().saturating_sub(1)).map(|v| v.1.clone()).collect() };
    let mut people: Vec<_> = fs::read_dir("/users").map(|rd| rd.flatten().collect()).unwrap_or_default();
    people.sort_by_key(|e| e.file_name());
    for p in people {
        let n = p.file_name();
        if let Err(stop) = copy_tree(&p.path(), &partial.join(&n), prev.as_ref().map(|v| v.join(&n)).as_deref(), Path::new(&n), &mut run) {
            return Err(match stop {
                Stop::Gone(e) => format!("the backup drive went away during the copy ({e}); the next backup starts again"),
                Stop::Full => {
                    let _ = fs::remove_dir_all(&partial);
                    "the backup drive is full, even with older versions removed".into()
                }
            });
        }
    }
    let fin = dir.join(&name);
    fs::rename(&partial, &fin).map_err(|e| e.to_string())?;
    // Thinning.
    let versions = list_versions(&dir);
    let times: Vec<u64> = versions.iter().map(|v| unstamp(&v.0)).collect();
    let k = keep(&times, now(), sec.backup_hourly_for.as_secs(), sec.backup_daily_for.as_secs());
    let mut kept = 0;
    for (v, keep) in versions.iter().zip(k) {
        if keep {
            kept += 1;
        } else {
            let _ = fs::remove_dir_all(&v.1);
        }
    }
    Ok((run.files, run.bytes, kept))
}

pub fn run(state: State) {
    {
        let mut s = state.lock().unwrap();
        let st = load_status();
        s.backup = Status { last: st.last, last_bytes: st.last_bytes, last_files: st.last_files, error: st.error, ..Default::default() };
    }
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let sec = transom_config::security();
        let Some(uuid) = sec.backup_drive.clone() else {
            let mut st = state.lock().unwrap();
            st.backup.present = false;
            st.backup.chosen_since = 0;
            continue;
        };
        {
            let mut st = state.lock().unwrap();
            if st.backup.chosen_since == 0 {
                st.backup.chosen_since = now();
            }
        }
        let dev = device(&uuid);
        let (due, last) = {
            let mut s = state.lock().unwrap();
            s.backup.present = dev.is_some();
            s.backup.encrypted = dev.as_ref().is_some_and(|d| d.1);
            // The overdue notice, once a day.
            if now().saturating_sub(s.backup.told_overdue) > 86400 {
                if let Some(line) = overdue_line(&s.backup) {
                    s.backup.told_overdue = now();
                    tell(&mut s, None, &line);
                }
            }
            (s.backup.requested || now().saturating_sub(s.backup.last) >= sec.backup_every.as_secs(), s.backup.last)
        };
        if dev.is_none() || !due {
            continue;
        }
        let _ = last;
        state.lock().unwrap().backup.running = true;
        log("backup: starting");
        let drive = DRIVE.lock().unwrap_or_else(|e| e.into_inner());
        let result = Mounted::open(&uuid).and_then(|(m, _)| {
            let r = back_up(&sec);
            drop(m);
            r
        });
        drop(drive);
        let mut s = state.lock().unwrap();
        s.backup.running = false;
        s.backup.requested = false;
        match result {
            Ok((files, bytes, versions)) => {
                s.backup.last = now();
                s.backup.last_files = files;
                s.backup.last_bytes = bytes;
                s.backup.versions = versions;
                s.backup.error.clear();
                log(&format!("backup: done: {files} files, {bytes} bytes copied (the rest linked), {versions} versions kept"));
                tell(&mut s, None, &format!("notice\tbackup-done\t{files}"));
            }
            Err(e) => {
                log(&format!("backup: {e}"));
                if e.contains("full") {
                    tell(&mut s, None, "notice\tbackup-full\t0");
                }
                s.backup.error = e;
                // Not again at once: after a minute.
                s.backup.last = s.backup.last.max(now().saturating_sub(sec.backup_every.as_secs()).saturating_add(60));
            }
        }
        let st = s.backup.clone();
        drop(s);
        save_status(&st);
    }
}

/// The asking person's own path, as stored on the drive: PERSON/rest.
fn own_rel(uid: u32, path: &str) -> Result<PathBuf, String> {
    let p = Path::new(path);
    let rest = p.strip_prefix("/users").map_err(|_| "File history has only the people's folders (in C:\\Users)".to_string())?;
    let person = rest.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).ok_or("no person's folder")?;
    if rest.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("not a plain path".into());
    }
    if uid != 0 && transom_config::lookup_user(&person).map(|u| u.uid) != Some(uid) {
        return Err("only your own files can be restored".into());
    }
    Ok(rest.to_path_buf())
}

/// `versions PATH`: `version STAMP TIME SIZE MTIME KIND` lines, newest first.
pub fn versions(state: &State, uid: u32, path: &str) -> Vec<String> {
    let rel = match own_rel(uid, path) {
        Ok(r) => r,
        Err(e) => return vec![format!("error {e}")],
    };
    let Some(uuid) = transom_config::security().backup_drive else { return vec!["error no backup drive is chosen".into()] };
    if state.lock().unwrap().backup.running {
        return vec!["error a backup is running: try again in a moment".into()];
    }
    let _drive = DRIVE.lock().unwrap_or_else(|e| e.into_inner());
    let m = match Mounted::open(&uuid) {
        Ok((m, _)) => m,
        Err(e) => return vec![format!("error {e}")],
    };
    let mut out = Vec::new();
    let mut last_id = None;
    for (s, dir) in list_versions(&host_dir()).into_iter().rev() {
        let Ok(md) = fs::symlink_metadata(dir.join(&rel)) else { continue };
        if uid != 0 && md.uid() != uid {
            continue;
        }
        // The same file in several versions (linked) is listed once.
        let id = (md.ino(), md.is_dir());
        if !md.is_dir() && last_id == Some(id) {
            continue;
        }
        last_id = Some(id);
        out.push(format!("version\t{s}\t{}\t{}\t{}\t{}", unstamp(&s), md.len(), md.mtime(), if md.is_dir() { "folder" } else { "file" }));
    }
    drop(m);
    if out.is_empty() {
        out.push("error there is no copy of it in File history".into());
    }
    out
}

/// `restore STAMP PATH DEST`: copies a version back (to DEST: the same
/// path, overwriting, or a new name), owned as it was.
pub fn restore(state: &State, uid: u32, stamp_s: &str, path: &str, dest: &str) -> String {
    let (rel, drel) = match (own_rel(uid, path), own_rel(uid, dest)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return format!("error {e}"),
    };
    if !stamp_s.chars().all(|c| c.is_ascii_digit() || c == '-') {
        return "error not a version".into();
    }
    let Some(uuid) = transom_config::security().backup_drive else { return "error no backup drive is chosen".into() };
    if state.lock().unwrap().backup.running {
        return "error a backup is running: try again in a moment".into();
    }
    let _drive = DRIVE.lock().unwrap_or_else(|e| e.into_inner());
    let m = match Mounted::open(&uuid) {
        Ok((m, _)) => m,
        Err(e) => return format!("error {e}"),
    };
    let src = host_dir().join(stamp_s).join(&rel);
    let dst = Path::new("/users").join(&drel);
    let r = restore_tree(&src, &dst, uid);
    drop(m);
    match r {
        Ok(n) => {
            log(&format!("backup: restored {} from {stamp_s} to {} ({n} files) for uid {uid}", rel.display(), dst.display()));
            format!("ok Restored {n} file(s) from {stamp_s}.")
        }
        Err(e) => format!("error {e}"),
    }
}

/// Acts as `uid` for file access (this thread only) while `f` runs: what
/// is restored is written with the person's own rights, so a link they
/// put in the way can't make root write elsewhere.
fn as_person<T>(uid: u32, f: impl FnOnce() -> T) -> T {
    if uid == 0 {
        return f();
    }
    let gid = transom_config::user_name(uid);
    let gid = transom_config::lookup_user(&gid).map(|u| u.gid).unwrap_or(uid);
    unsafe {
        libc::syscall(libc::SYS_setfsgid, gid);
        libc::syscall(libc::SYS_setfsuid, uid);
    }
    let r = f();
    unsafe {
        libc::syscall(libc::SYS_setfsuid, 0);
        libc::syscall(libc::SYS_setfsgid, 0);
    }
    r
}

fn restore_tree(src: &Path, dst: &Path, uid: u32) -> Result<u64, String> {
    let m = fs::symlink_metadata(src).map_err(|e| format!("not in that version: {e}"))?;
    if uid != 0 && m.uid() != uid {
        return Ok(0);
    }
    if m.is_dir() {
        as_person(uid, || {
            // Never through a link the person may have put in the way.
            if fs::symlink_metadata(dst).is_ok_and(|d| d.file_type().is_symlink()) {
                let _ = fs::remove_file(dst);
            }
            let _ = fs::create_dir_all(dst);
        });
        let mut n = 0;
        for e in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            n += restore_tree(&e.path(), &dst.join(e.file_name()), uid)?;
        }
        as_person(uid, || set_meta(dst, &m));
        return Ok(n);
    }
    if m.file_type().is_symlink() {
        return Ok(0);
    }
    // Read as root (the backup is root's), written as the person.
    use std::os::unix::fs::OpenOptionsExt;
    let mut from = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let tmp = dst.with_file_name(format!(".{}.restoring", dst.file_name().unwrap_or_default().to_string_lossy()));
    as_person(uid, || -> Result<u64, String> {
        let _ = fs::remove_file(&tmp);
        let mut to = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(&tmp).map_err(|e| format!("{}: {e}", dst.display()))?;
        std::io::copy(&mut from, &mut to).map_err(|e| format!("{}: {e}", dst.display()))?;
        to.sync_data().map_err(|e| e.to_string())?;
        drop(to);
        set_meta(&tmp, &m);
        if fs::symlink_metadata(dst).is_ok_and(|d| d.file_type().is_symlink()) {
            let _ = fs::remove_file(dst);
        }
        fs::rename(&tmp, dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        Ok(1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps() {
        assert_eq!(stamp(1_796_478_180), "20261205-134300");
        assert_eq!(unstamp("20261205-134300"), 1_796_478_180);
        assert!(is_stamp(&stamp(1_796_478_180)));
        assert!(!is_stamp("20261205-134300.partial"));
    }

    #[test]
    fn thinning() {
        let now = 100 * 86400;
        // Every hour for 40 days.
        let times: Vec<u64> = (0..40 * 24).map(|h| now - (40 * 24 - h) * 3600).collect();
        let k = keep(&times, now, 86400, 30 * 86400);
        let kept: Vec<u64> = times.iter().zip(&k).filter(|(_, k)| **k).map(|(t, _)| *t).collect();
        // The last day: all 24; 30 days of one each; then weekly.
        let last_day = kept.iter().filter(|t| now - **t < 86400).count();
        assert_eq!(last_day, times.iter().filter(|t| now - **t < 86400).count());
        assert!(kept.len() < 24 + 31 + 3 && kept.len() > 24 + 28, "{}", kept.len());
        assert!(*k.last().unwrap());
    }

    #[test]
    fn skips() {
        assert!(skipped(Path::new("robin/.cache/x")));
        assert!(skipped(Path::new("robin/AppData/Bottles/Game/upper/.wine/drive_c/windows/system32/x.dll")));
        assert!(!skipped(Path::new("robin/AppData/Bottles/Game/upper/saves/1.sav")));
        assert!(!skipped(Path::new("robin/Documents/a.txt")));
    }

    #[test]
    fn copies_link_unchanged_files() {
        let base = std::env::temp_dir().join(format!("transom-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("users/robin");
        fs::create_dir_all(src.join("Documents")).unwrap();
        fs::write(src.join("Documents/a.txt"), "one").unwrap();
        fs::write(src.join("Documents/b.txt"), "two").unwrap();
        fs::create_dir_all(base.join("v1")).unwrap();
        fs::create_dir_all(base.join("v2")).unwrap();
        let mut run = Run { files: 0, bytes: 0, oldest_first: Vec::new() };
        copy_tree(&src, &base.join("v1/robin"), None, Path::new("robin"), &mut run).unwrap();
        assert_eq!((run.files, run.bytes), (2, 6));
        std::thread::sleep(Duration::from_millis(20));
        fs::write(src.join("Documents/b.txt"), "changed").unwrap();
        let mut run = Run { files: 0, bytes: 0, oldest_first: Vec::new() };
        copy_tree(&src, &base.join("v2/robin"), Some(&base.join("v1/robin")), Path::new("robin"), &mut run).unwrap();
        assert_eq!(run.bytes, 7, "only the changed file copied");
        let ino = |p: &str| fs::metadata(base.join(p)).unwrap().ino();
        assert_eq!(ino("v1/robin/Documents/a.txt"), ino("v2/robin/Documents/a.txt"));
        assert_ne!(ino("v1/robin/Documents/b.txt"), ino("v2/robin/Documents/b.txt"));
        assert_eq!(fs::read_to_string(base.join("v1/robin/Documents/b.txt")).unwrap(), "two");
        restore_tree(&base.join("v1/robin/Documents/b.txt"), &src.join("Documents/b.txt"), 0).unwrap();
        assert_eq!(fs::read_to_string(src.join("Documents/b.txt")).unwrap(), "two");
        fs::remove_dir_all(&base).unwrap();
    }
}

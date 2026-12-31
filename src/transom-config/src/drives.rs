//! Drive letters (design 2.4).
//!
//! `C:` is Transom itself, a short view of the real tree:
//!
//! | Windows path      | Real path          |
//! |-------------------|--------------------|
//! | `C:\Users\<name>` | `/users/<name>`    |
//! | `C:\Programs`     | `/apps`            |
//! | `C:\Config`       | `/config` (read-only) |
//!
//! Other volumes (USB sticks, other partitions, discs) get `D:`, `E:` and so
//! on, chosen by transom-volumes and kept by UUID in `/config/drives.ini`, so
//! a stick gets the same letter each time. transom-volumes mounts each one
//! at `/volumes/<letter>` and lists what is mounted in `/run/transom/drives.ini`.

use std::path::{Path, PathBuf};

/// Mounted volumes, written by transom-volumes.
pub const MOUNTED: &str = "/run/transom/drives.ini";
/// Letters kept for each volume, by UUID.
pub const LETTERS: &str = "/config/drives.ini";
/// Where volumes are mounted: `/volumes/D` and so on.
pub const VOLUMES: &str = "/volumes";
/// Limited sessions (R13), each registered by its process's number by
/// transom-login once it is in its own mount namespace; transom-volumes
/// keeps their view of /volumes to the drives limited accounts may use.
pub const LIMITED_SESSIONS: &str = "/run/transom/limited";

/// The folders `C:\` shows, with their real paths.
pub const C_FOLDERS: &[(&str, &str)] = &[("Users", "/users"), ("Programs", "/apps"), ("Config", "/config")];

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub letter: char,
    /// The volume's own name, or a description ("Transom" for C:).
    pub label: String,
    /// Where its files are; None for C:, which is a view of several folders.
    pub path: Option<PathBuf>,
    pub fs: String,
    pub removable: bool,
    /// Mounted read-only (a disc; the PC's own disk under the live disc).
    pub readonly: bool,
    /// Read-only because the volume wasn't closed properly (NTFS marked
    /// dirty): Windows' chkdsk makes it writable again.
    pub needs_check: bool,
    pub uuid: String,
    /// Bytes in total and free, when known.
    pub size: u64,
    pub free: u64,
    /// Not opened yet: a removable drive with a Linux file system (ext4,
    /// btrfs, xfs) waits until someone opens it (the maintainer, 2026-11-24: a
    /// crafted one is a known way to attack the kernel). Never in `list`.
    pub waiting: bool,
    /// Encrypted with BitLocker and not unlocked: listed (with `waiting`)
    /// so it isn't missing without a word, not mounted.
    pub locked: bool,
    /// A BitLocker volume unlocked with its password or recovery key
    /// (R12), mounted read-only.
    pub unlocked: bool,
    /// On an internal disk no administrator has approved (R13): listed
    /// (with `waiting`) by its letter only, never mounted until approved.
    pub approval: bool,
    /// For a drive waiting for approval, the disk's model and size.
    pub disk: String,
    /// A removable drive limited accounts may not use (R13: the USB block,
    /// not on the allow-list nor allowed until unplugged).
    pub blocked: bool,
    /// A removable drive's identity for the allow-list (`usb_id`).
    pub drive_id: String,
    /// A network share (R13), mounted for one person: theirs alone.
    pub network: Option<NetShare>,
}

/// A network drive: the share (`\\server\share`) and the person it is
/// mounted for.
#[derive(Debug, Clone, PartialEq)]
pub struct NetShare {
    pub unc: String,
    pub owner: u32,
}

/// C: and every mounted volume, in letter order; network drives only the
/// person's own.
pub fn list() -> Vec<Drive> {
    let me = unsafe { libc::getuid() };
    let mut v = vec![system_drive()];
    v.extend(read_mounted().into_iter().filter(|d| !d.waiting).filter(|d| d.network.as_ref().is_none_or(|n| n.owner == me)));
    v.sort_by_key(|d| d.letter);
    v
}

/// The internal disks an administrator approved (R13; [approved] in
/// /config/drives.ini): (identity, model and size).
pub fn approved() -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(LETTERS) else { return Vec::new() };
    let Ok(doc) = transom_ini::Document::parse(&text, LETTERS) else { return Vec::new() };
    doc.section("approved").map(|s| s.entries().iter().map(|e| (e.key.clone(), e.value.trim().to_string())).collect()).unwrap_or_default()
}

/// The letters of the removable drives limited accounts may not use now.
pub fn blocked() -> Vec<char> {
    read_mounted().into_iter().filter(|d| d.blocked).map(|d| d.letter).collect()
}

/// The letters of network drives mounted for someone other than `uid`.
pub fn others_network(uid: u32) -> Vec<char> {
    read_mounted().into_iter().filter(|d| d.network.as_ref().is_some_and(|n| n.owner != uid)).map(|d| d.letter).collect()
}

/// A Windows share path (`\\server\share\folder`, or with forward
/// slashes): (server, share, the rest).
pub fn parse_unc(s: &str) -> Option<(String, String, String)> {
    let t = s.trim().replace('/', "\\");
    let rest = t.strip_prefix("\\\\")?;
    let mut parts = rest.splitn(3, '\\');
    let server = parts.next().filter(|x| !x.is_empty())?.to_string();
    let share = parts.next().filter(|x| !x.is_empty())?.to_string();
    let ok = |x: &str| x.chars().all(|c| !c.is_control() && !matches!(c, ',' | '\n' | '"' | '*' | '?' | '<' | '>' | '|' | ':'));
    if !ok(&server) || !ok(&share) || server.contains(' ') {
        return None;
    }
    Some((server, share, parts.next().unwrap_or("").trim_end_matches('\\').to_string()))
}

/// A USB drive's identity for the allow-list: maker, model and serial
/// number, `vvvv:pppp:serial` in lower case (the serial left out when it
/// has none).
pub fn usb_id(vendor: &str, model: &str, serial: &str) -> String {
    let clean = |s: &str| s.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect::<String>().to_ascii_lowercase();
    if clean(serial).is_empty() { format!("{}:{}", clean(vendor), clean(model)) } else { format!("{}:{}:{}", clean(vendor), clean(model), clean(serial)) }
}

/// Drives waiting to be opened (`Drive::waiting`), in letter order.
pub fn waiting() -> Vec<Drive> {
    read_mounted().into_iter().filter(|d| d.waiting).collect()
}

fn read_mounted() -> Vec<Drive> {
    let mut v = Vec::new();
    if let Ok(text) = std::fs::read_to_string(MOUNTED) {
        if let Ok(doc) = transom_ini::Document::parse(&text, MOUNTED) {
            for s in doc.sections() {
                let Some(letter) = single_letter(&s.name) else { continue };
                let path = s.value("path").map(PathBuf::from).unwrap_or_else(|| Path::new(VOLUMES).join(letter.to_string()));
                let waiting = s.get("waiting").and_then(|e| e.as_bool().ok()).unwrap_or(false);
                let locked = s.get("locked").and_then(|e| e.as_bool().ok()).unwrap_or(false);
                let (size, free) = if waiting { (0, 0) } else { space(&path) };
                v.push(Drive {
                    letter,
                    label: s.value("label").unwrap_or("").to_string(),
                    path: Some(path),
                    fs: s.value("fs").unwrap_or("").to_string(),
                    removable: s.get("removable").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    readonly: s.get("readonly").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    needs_check: s.get("needs_check").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    uuid: s.value("uuid").unwrap_or("").to_string(),
                    size,
                    free,
                    waiting,
                    locked,
                    unlocked: s.get("unlocked").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    approval: s.get("approval").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    disk: s.value("disk").unwrap_or("").trim().to_string(),
                    blocked: s.get("blocked").and_then(|e| e.as_bool().ok()).unwrap_or(false),
                    drive_id: s.value("drive_id").unwrap_or("").trim().to_string(),
                    network: s.value("unc").map(|u| NetShare { unc: u.trim().to_string(), owner: s.value("owner").and_then(|o| o.trim().parse().ok()).unwrap_or(0) }),
                });
            }
        }
    }
    v.sort_by_key(|d| d.letter);
    v
}

fn system_drive() -> Drive {
    // C:'s space is the data disk's, where users' files and programs live.
    let (size, free) = space(Path::new("/users"));
    Drive { letter: 'C', label: "Transom".into(), path: None, fs: String::new(), removable: false, readonly: false, needs_check: false, uuid: String::new(), size, free, waiting: false, locked: false, unlocked: false, approval: false, disk: String::new(), blocked: false, drive_id: String::new(), network: None }
}

fn single_letter(s: &str) -> Option<char> {
    let mut c = s.chars();
    let l = c.next()?.to_ascii_uppercase();
    (c.next().is_none() && l.is_ascii_uppercase()).then_some(l)
}

fn space(p: &Path) -> (u64, u64) {
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()) else { return (0, 0) };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return (0, 0);
    }
    (st.f_blocks as u64 * st.f_frsize as u64, st.f_bavail as u64 * st.f_frsize as u64)
}

/// A real path as the user sees it: `/users/robin/Documents` is
/// `C:\Users\robin\Documents`. Paths outside the drives are shown as they are.
pub fn to_windows(path: &Path, drives: &[Drive]) -> String {
    let p = path.to_string_lossy();
    for (name, real) in C_FOLDERS {
        if let Some(rest) = strip(&p, real) {
            return format!("C:\\{name}{}", rest.replace('/', "\\"));
        }
    }
    for d in drives {
        if let Some(real) = &d.path {
            if let Some(rest) = strip(&p, &real.to_string_lossy()) {
                let rest = rest.replace('/', "\\");
                return if rest.is_empty() { format!("{}:\\", d.letter) } else { format!("{}:{rest}", d.letter) };
            }
        }
    }
    p.into_owned()
}

/// `real` itself or a path inside it: the rest, starting with '/', or "".
fn strip<'a>(p: &'a str, real: &str) -> Option<&'a str> {
    let rest = p.strip_prefix(real.trim_end_matches('/'))?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest.trim_end_matches('/'))
}

/// Where a Windows-style path really is. `C:\` alone has no real folder
/// (it is a view), so it gives None, as does an unknown drive. Forward
/// slashes and real paths (starting with '/') are accepted too. Folder names
/// match without regard to case, as on Windows, when the folder exists.
pub fn from_windows(input: &str, drives: &[Drive]) -> Option<PathBuf> {
    let s = input.trim();
    if s.starts_with('/') {
        return Some(PathBuf::from(s));
    }
    let b = s.as_bytes();
    if b.len() < 2 || b[1] != b':' {
        return None;
    }
    let letter = (b[0] as char).to_ascii_uppercase();
    let rest: Vec<&str> = s[2..].split(['\\', '/']).filter(|c| !c.is_empty()).collect();
    let (mut path, parts) = if letter == 'C' {
        let first = rest.first()?;
        let (_, real) = C_FOLDERS.iter().find(|(n, _)| n.eq_ignore_ascii_case(first))?;
        (PathBuf::from(real), &rest[1..])
    } else {
        let d = drives.iter().find(|d| d.letter == letter)?;
        (d.path.clone()?, &rest[..])
    };
    for part in parts {
        match *part {
            "." => {}
            ".." => {
                path.pop();
            }
            name => path.push(match_case(&path, name)),
        }
    }
    Some(path)
}

/// The folder entry that matches `name` ignoring case, if exactly one does;
/// otherwise `name` itself.
fn match_case(dir: &Path, name: &str) -> String {
    if dir.join(name).exists() {
        return name.to_string();
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return name.to_string() };
    let found: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.eq_ignore_ascii_case(name)).collect();
    if found.len() == 1 { found[0].clone() } else { name.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drives() -> Vec<Drive> {
        vec![
            system_drive(),
            Drive { letter: 'D', label: "STICK".into(), path: Some(PathBuf::from("/volumes/D")), fs: "vfat".into(), removable: true, readonly: false, needs_check: false, uuid: "1234-ABCD".into(), size: 0, free: 0, waiting: false, locked: false, unlocked: false, approval: false, disk: String::new(), blocked: false, drive_id: String::new(), network: None },
        ]
    }

    #[test]
    fn real_to_windows() {
        let d = drives();
        assert_eq!(to_windows(Path::new("/users/robin/Documents"), &d), r"C:\Users\robin\Documents");
        assert_eq!(to_windows(Path::new("/users"), &d), r"C:\Users");
        assert_eq!(to_windows(Path::new("/apps/game"), &d), r"C:\Programs\game");
        assert_eq!(to_windows(Path::new("/volumes/D"), &d), r"D:\");
        assert_eq!(to_windows(Path::new("/volumes/D/a/b.txt"), &d), r"D:\a\b.txt");
        assert_eq!(to_windows(Path::new("/usersx"), &d), "/usersx");
        assert_eq!(to_windows(Path::new("/tmp/x"), &d), "/tmp/x");
    }

    #[test]
    fn windows_to_real() {
        let d = drives();
        assert_eq!(from_windows(r"C:\Users\robin", &d), Some(PathBuf::from("/users/robin")));
        assert_eq!(from_windows(r"c:/programs/x", &d), Some(PathBuf::from("/apps/x")));
        assert_eq!(from_windows(r"D:\", &d), Some(PathBuf::from("/volumes/D")));
        assert_eq!(from_windows(r"d:\a\..\b", &d), Some(PathBuf::from("/volumes/D/b")));
        assert_eq!(from_windows(r"C:\", &d), None);
        assert_eq!(from_windows(r"Z:\", &d), None);
        assert_eq!(from_windows("/tmp", &d), Some(PathBuf::from("/tmp")));
    }
}

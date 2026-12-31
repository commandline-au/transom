//! FUSE mounts for a person's own programs, as fusermount3 makes them on
//! other systems (a setuid program, which Transom doesn't have): the
//! desktop portal's document store (`/run/user/UID/doc`), through which a
//! Flatpak app gets the files chosen in a file picker, needs one. Without
//! it a sandboxed app couldn't open or save anything outside its own
//! folders through Transom's file picker (Steam's library on D:, the
//! maintainer, 2026-11-24).
//!
//! The rules are fusermount3's, made stricter: the mount point must be a
//! real folder (no links anywhere in its path) owned by the person, in
//! their runtime folder or home; the mount is nosuid and nodev, theirs
//! (user_id/group_id), never shared with other accounts (no allow_other).
//! No password is asked: it changes nothing but the person's own folder,
//! as fusermount3 needs none. Unmounting is allowed only for FUSE mounts
//! that are the person's.

use std::ffi::CString;
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use transom_config::proto;

fn reply(conn: &UnixStream, fields: &[&str]) -> Result<(), String> {
    proto::send(conn, fields).map_err(|e| e.to_string())
}

/// Where a person may mount: their runtime folder and their home.
fn allowed_place(uid: u32, path: &Path) -> bool {
    if path.starts_with(format!("/run/user/{uid}/")) {
        return true;
    }
    let home = crate::load_accounts().ok().and_then(|a| a.by_uid(uid).map(|u| u.home.clone()));
    home.is_some_and(|h| path.starts_with(format!("{h}/")))
}

/// The mount point, checked: absolute, without links, a folder of the
/// person's in an allowed place. Opened, so it is mounted exactly there.
fn mount_point(uid: u32, path: &str) -> Result<OwnedFd, String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return Err("the mount point must be a full path".into());
    }
    let real = fs::canonicalize(p).map_err(|e| format!("{path}: {e}"))?;
    if real != p {
        return Err(format!("{path} has a link in it"));
    }
    if !allowed_place(uid, p) {
        return Err(format!("{path} isn't in your runtime folder or home"));
    }
    let c = CString::new(path).map_err(|e| e.to_string())?;
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(format!("{path}: {}", std::io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let m = fs::metadata(format!("/proc/self/fd/{}", fd.as_raw_fd())).map_err(|e| e.to_string())?;
    if m.uid() != uid {
        return Err(format!("{path} isn't your folder"));
    }
    Ok(fd)
}

/// A name for the mount (fsname, subtype): letters, digits, - _ . only.
fn safe_name(s: &str) -> Option<&str> {
    (!s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))).then_some(s)
}

/// `fuse-mount PATH OPTIONS`: answers `ok` with the /dev/fuse descriptor.
pub fn mount(conn: &UnixStream, uid: u32, path: &str, opts: &str) -> Result<(), String> {
    let gid = crate::load_accounts().ok().and_then(|a| a.by_uid(uid).map(|u| u.gid)).or_else(|| transom_config::accounts::domain_user(uid).map(|d| d.gid)).unwrap_or(uid);
    let target = match mount_point(uid, path) {
        Ok(fd) => fd,
        Err(e) => {
            crate::log(&format!("fuse mount for uid {uid} at {path}: refused: {e}"));
            return reply(conn, &["error", &e]);
        }
    };
    let (mut fsname, mut subtype, mut ro) = ("fuse".to_string(), None, false);
    let mut extra = String::new();
    for o in opts.split(',').map(str::trim).filter(|o| !o.is_empty()) {
        match o.split_once('=') {
            Some(("fsname", v)) => fsname = safe_name(v).unwrap_or("fuse").to_string(),
            Some(("subtype", v)) => subtype = safe_name(v).map(str::to_string),
            Some(("max_read", v)) if v.parse::<u32>().is_ok() => extra.push_str(&format!(",max_read={v}")),
            None if o == "ro" => ro = true,
            None if o == "default_permissions" => extra.push_str(",default_permissions"),
            // rw, nosuid, nodev, auto_unmount ... are the defaults or the
            // caller's business; allow_other and the like aren't given.
            _ => {}
        }
    }
    let dev = unsafe { libc::open(c"/dev/fuse".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if dev < 0 {
        return reply(conn, &["error", &format!("/dev/fuse: {}", std::io::Error::last_os_error())]);
    }
    let dev = unsafe { OwnedFd::from_raw_fd(dev) };
    let data = format!("fd={},rootmode=40000,user_id={uid},group_id={gid}{extra}", dev.as_raw_fd());
    let fstype = match &subtype {
        Some(s) => format!("fuse.{s}"),
        None => "fuse".to_string(),
    };
    let mut flags = libc::MS_NOSUID | libc::MS_NODEV;
    // A limited account's (R13): nothing runs from it, as from its folders.
    if transom_config::accounts::installed_only(uid) {
        flags |= libc::MS_NOEXEC;
    }
    if ro {
        flags |= libc::MS_RDONLY;
    }
    let (src, tgt, ty, d) = (
        CString::new(fsname).map_err(|e| e.to_string())?,
        CString::new(format!("/proc/self/fd/{}", target.as_raw_fd())).map_err(|e| e.to_string())?,
        CString::new(fstype).map_err(|e| e.to_string())?,
        CString::new(data).map_err(|e| e.to_string())?,
    );
    if unsafe { libc::mount(src.as_ptr(), tgt.as_ptr(), ty.as_ptr(), flags, d.as_ptr().cast()) } < 0 {
        let e = std::io::Error::last_os_error();
        crate::log(&format!("fuse mount for uid {uid} at {path}: failed: {e}"));
        return reply(conn, &["error", &format!("mounting {path}: {e}")]);
    }
    crate::log(&format!("fuse mount for uid {uid} at {path}"));
    proto::send_with_fd(conn, &["ok"], dev.as_raw_fd()).map_err(|e| e.to_string())
}

/// `fuse-unmount PATH`: only a FUSE mount of the caller's.
pub fn unmount(conn: &UnixStream, uid: u32, path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.is_absolute() || !allowed_place(uid, p) {
        return reply(conn, &["error", &format!("{path} isn't in your runtime folder or home")]);
    }
    let info = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let theirs = info.lines().any(|l| {
        let f: Vec<&str> = l.split(' ').collect();
        let Some(dash) = f.iter().position(|x| *x == "-") else { return false };
        let point = f.get(4).map(|s| s.replace("\\040", " ")).unwrap_or_default();
        let fstype = f.get(dash + 1).copied().unwrap_or("");
        let sopts = f.get(dash + 3).copied().unwrap_or("");
        point == path && (fstype == "fuse" || fstype.starts_with("fuse.")) && sopts.split(',').any(|o| o == format!("user_id={uid}"))
    });
    if !theirs {
        return reply(conn, &["error", &format!("{path} isn't a FUSE mount of yours")]);
    }
    let c = CString::new(path).map_err(|e| e.to_string())?;
    if unsafe { libc::umount2(c.as_ptr(), libc::MNT_DETACH | libc::UMOUNT_NOFOLLOW) } < 0 {
        return reply(conn, &["error", &format!("unmounting {path}: {}", std::io::Error::last_os_error())]);
    }
    crate::log(&format!("fuse unmount for uid {uid} at {path}"));
    reply(conn, &["ok"])
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        assert_eq!(super::safe_name("portal"), Some("portal"));
        assert_eq!(super::safe_name("a,b"), None);
        assert_eq!(super::safe_name(""), None);
    }
}

//! Devices for the person at the computer: while a desktop session runs on
//! the console, its user may open the devices udev tagged `uaccess` (sound,
//! webcams, game controllers, the radio switches, optical drives). This is
//! what logind's uaccess does elsewhere, done with plain POSIX ACLs.
//!
//! transom-login writes the session's user to [`SEAT`] and grants access to
//! every tagged device; udev runs `transom-uaccess` for each device added
//! later; at sign-out the access is taken back and the file removed.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// The user id of the desktop session on the console, if there is one.
pub const SEAT: &str = "/run/transom/seat";
const TAGGED: &str = "/run/udev/tags/uaccess";
const XATTR: &str = "system.posix_acl_access";

const USER_OBJ: u16 = 0x01;
const USER: u16 = 0x02;
const GROUP_OBJ: u16 = 0x04;
const GROUP: u16 = 0x08;
const MASK: u16 = 0x10;
const OTHER: u16 = 0x20;
const NO_ID: u32 = u32::MAX;

/// One ACL entry: tag, permission bits (rwx = 4|2|1) and user or group id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tag: u16,
    pub perm: u16,
    pub id: u32,
}

/// The user of the console's desktop session, from [`SEAT`].
pub fn seat_user() -> Option<u32> {
    fs::read_to_string(SEAT).ok()?.trim().parse().ok()
}

/// Every device node udev has tagged `uaccess`.
pub fn tagged_devices() -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(TAGGED) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        // "c116:3" (character device) or "b11:0" (block); others have no node.
        let kind = match name.chars().next() {
            Some('c') => "char",
            Some('b') => "block",
            _ => continue,
        };
        if let Ok(node) = fs::canonicalize(format!("/dev/{kind}/{}", &name[1..])) {
            out.push(node);
        }
    }
    out.sort();
    out
}

/// Lets `uid` read and write `node` (or takes that away, with `allow` false).
/// A limited account (R13) gets no block devices (the optical drives):
/// it uses discs only as drives an administrator allowed.
pub fn set_access(node: &Path, uid: u32, allow: bool) -> io::Result<()> {
    use std::os::unix::fs::FileTypeExt;
    let meta = fs::metadata(node)?;
    if allow && meta.file_type().is_block_device() && crate::accounts::is_limited(uid) {
        return Ok(());
    }
    let mut acl = read_acl(node)?.unwrap_or_else(|| from_mode(meta.mode()));
    acl.retain(|e| !(e.tag == USER && e.id == uid));
    if allow {
        acl.push(Entry { tag: USER, perm: 6, id: uid });
    }
    write_acl(node, &normalise(acl))
}

/// Grants (or revokes) access to every tagged device; failures are skipped,
/// as devices can disappear at any moment.
pub fn set_all(uid: u32, allow: bool) {
    for node in tagged_devices() {
        let _ = set_access(&node, uid, allow);
    }
}

/// The three entries equivalent to a file's mode bits.
fn from_mode(mode: u32) -> Vec<Entry> {
    let p = |shift: u32| ((mode >> shift) & 7) as u16;
    vec![
        Entry { tag: USER_OBJ, perm: p(6), id: NO_ID },
        Entry { tag: GROUP_OBJ, perm: p(3), id: NO_ID },
        Entry { tag: OTHER, perm: p(0), id: NO_ID },
    ]
}

/// Sorts entries in the order the kernel requires and sets the mask to cover
/// the named entries; drops the mask when there are none (a minimal ACL,
/// which the kernel turns back into plain mode bits).
pub fn normalise(mut acl: Vec<Entry>) -> Vec<Entry> {
    acl.retain(|e| e.tag != MASK);
    let named = acl.iter().any(|e| e.tag == USER || e.tag == GROUP);
    if named {
        let mask = acl.iter().filter(|e| matches!(e.tag, USER | GROUP | GROUP_OBJ)).fold(0, |m, e| m | e.perm);
        acl.push(Entry { tag: MASK, perm: mask, id: NO_ID });
    }
    acl.sort_by_key(|e| (e.tag, if e.id == NO_ID { 0 } else { e.id }));
    acl
}

/// The xattr form: version 2, then (tag u16, perm u16, id u32) per entry.
pub fn encode(acl: &[Entry]) -> Vec<u8> {
    let mut b = 2u32.to_le_bytes().to_vec();
    for e in acl {
        b.extend_from_slice(&e.tag.to_le_bytes());
        b.extend_from_slice(&e.perm.to_le_bytes());
        b.extend_from_slice(&e.id.to_le_bytes());
    }
    b
}

pub fn decode(b: &[u8]) -> Option<Vec<Entry>> {
    if b.len() < 4 || u32::from_le_bytes(b[0..4].try_into().ok()?) != 2 || (b.len() - 4) % 8 != 0 {
        return None;
    }
    Some(
        b[4..]
            .chunks(8)
            .map(|c| Entry {
                tag: u16::from_le_bytes([c[0], c[1]]),
                perm: u16::from_le_bytes([c[2], c[3]]),
                id: u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            })
            .collect(),
    )
}

fn read_acl(node: &Path) -> io::Result<Option<Vec<Entry>>> {
    let path = CString::new(node.as_os_str().as_bytes())?;
    let name = CString::new(XATTR).unwrap();
    let mut buf = vec![0u8; 1024];
    let n = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    if n < 0 {
        let e = io::Error::last_os_error();
        return if e.raw_os_error() == Some(libc::ENODATA) { Ok(None) } else { Err(e) };
    }
    Ok(decode(&buf[..n as usize]))
}

fn write_acl(node: &Path, acl: &[Entry]) -> io::Result<()> {
    let path = CString::new(node.as_os_str().as_bytes())?;
    let name = CString::new(XATTR).unwrap();
    let b = encode(acl);
    if unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), b.as_ptr().cast(), b.len(), 0) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_and_revoke() {
        // /dev/hidraw0, 0600 root:root: the user gets rw, the mask covers it,
        // and the group keeps nothing.
        let mut acl = from_mode(0o600);
        acl.push(Entry { tag: USER, perm: 6, id: 1000 });
        let acl = normalise(acl);
        let tags: Vec<(u16, u16)> = acl.iter().map(|e| (e.tag, e.perm)).collect();
        assert_eq!(tags, vec![(USER_OBJ, 6), (USER, 6), (GROUP_OBJ, 0), (MASK, 6), (OTHER, 0)]);
        assert_eq!(decode(&encode(&acl)).unwrap(), acl);
        // Taking it away leaves the three base entries, with no mask.
        let mut back = acl.clone();
        back.retain(|e| !(e.tag == USER && e.id == 1000));
        let back = normalise(back);
        assert_eq!(back, from_mode(0o600));
    }

    #[test]
    fn users_in_order() {
        let acl = normalise(vec![
            Entry { tag: OTHER, perm: 0, id: NO_ID },
            Entry { tag: USER, perm: 6, id: 1001 },
            Entry { tag: GROUP_OBJ, perm: 6, id: NO_ID },
            Entry { tag: USER, perm: 4, id: 1000 },
            Entry { tag: USER_OBJ, perm: 6, id: NO_ID },
        ]);
        let ids: Vec<u32> = acl.iter().filter(|e| e.tag == USER).map(|e| e.id).collect();
        assert_eq!(ids, vec![1000, 1001]);
        assert_eq!(acl.iter().find(|e| e.tag == MASK).unwrap().perm, 6);
        assert!(decode(&[1, 0, 0, 0]).is_none());
    }
}

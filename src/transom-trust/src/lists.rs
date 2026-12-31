//! The known-bad list: SHA-256 hashes of harmful Windows programs, kept on
//! this computer (docs/security.md, "Lists"). The list service downloads
//! the sources and writes them here as one sorted file of 32-byte hashes,
//! looked up by halving (a million hashes: 20 reads), with a note of where
//! they came from and when.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Where the lists are kept (readable by everyone; changed only by the
/// list service).
pub const DIR: &str = "/config/security/lists";
/// The known-bad hashes, sorted.
pub const HASHES: &str = "known-bad.sha256";
/// Where each list came from and when (an INI file).
pub const INFO: &str = "lists.ini";
/// Hashes an administrator allowed although they are listed.
pub const ALLOWED: &str = "/config/security/allowed.ini";

pub fn hashes_path(dir: &Path) -> PathBuf {
    dir.join(HASHES)
}

/// Whether `hash` is in the sorted hash file at `path` (false if there is
/// no list).
pub fn listed(path: &Path, hash: &[u8; 32]) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let n = f.metadata().map(|m| m.len() / 32).unwrap_or(0);
    let (mut lo, mut hi) = (0u64, n);
    let mut rec = [0u8; 32];
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if f.seek(SeekFrom::Start(mid * 32)).and_then(|_| f.read_exact(&mut rec)).is_err() {
            return false;
        }
        match rec.cmp(hash) {
            std::cmp::Ordering::Equal => return true,
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    false
}

/// Hashes from a text list: each line's first 64 hex digits (comments
/// with `#` and other lines skipped), as MalwareBazaar's exports and most
/// hash lists write them.
pub fn parse_text(text: &str, out: &mut Vec<[u8; 32]>) {
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('#') || l.is_empty() {
            continue;
        }
        // CSV exports quote fields: the first field that is a hash.
        for field in l.split([',', ';', ' ', '\t']) {
            let f = field.trim().trim_matches('"');
            if f.len() == 64 {
                if let Some(b) = crate::x509::unhex(f) {
                    let mut h = [0u8; 32];
                    h.copy_from_slice(&b);
                    out.push(h);
                    break;
                }
            }
        }
    }
}

/// Sorts and writes hashes (without repeats) as the list file.
pub fn write(path: &Path, mut hashes: Vec<[u8; 32]>) -> std::io::Result<usize> {
    hashes.sort_unstable();
    hashes.dedup();
    let tmp = path.with_extension("new");
    let mut data = Vec::with_capacity(hashes.len() * 32);
    for h in &hashes {
        data.extend_from_slice(h);
    }
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(hashes.len())
}

/// Whether an administrator allowed this hash (`[allowed]` hash = name).
pub fn allowed(path: &Path, hash: &[u8; 32]) -> bool {
    let want = crate::x509::hex(hash);
    std::fs::read_to_string(path).is_ok_and(|t| t.lines().any(|l| l.split('=').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(&want))))
}

/// A web address's host, lower case, without `www.` and a port.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = if host.starts_with('[') { host } else { host.split(':').next()? };
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    (!h.is_empty()).then_some(h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup() {
        let dir = std::env::temp_dir().join(format!("transom-lists-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut v = Vec::new();
        parse_text("# a comment\n\"2026-12-05\",\"aa00000000000000000000000000000000000000000000000000000000000001\"\n0f00000000000000000000000000000000000000000000000000000000000002\nnot a hash\n", &mut v);
        assert_eq!(v.len(), 2);
        for i in 0..1000u32 {
            let mut h = [0x55u8; 32];
            h[..4].copy_from_slice(&i.to_be_bytes());
            v.push(h);
        }
        let p = hashes_path(&dir);
        assert_eq!(write(&p, v.clone()).unwrap(), 1002);
        for h in &v {
            assert!(listed(&p, h));
        }
        assert!(!listed(&p, &[0x56; 32]));
        assert!(!listed(&dir.join("none"), &[0; 32]));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(host_of("https://user@WWW.Example.com:8443/x?y").as_deref(), Some("www.example.com"));
    }
}

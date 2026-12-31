//! The Recycle Bin: the freedesktop trash (`~/.local/share/Trash`), which
//! Linux programs share, so a file deleted from any of them can come back.
//!
//! Only files on the same drive as the user's folder can go there (a move,
//! not a copy); files on other drives are deleted outright after asking,
//! as Windows does for drives without a Recycle Bin.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct Entry {
    /// The name inside the bin (files/<id>, info/<id>.trashinfo).
    pub id: String,
    pub original: PathBuf,
    pub deleted: String,
    pub folder: bool,
    pub size: u64,
}

pub fn dir() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| crate::fsview::home().join(".local/share"));
    data.join("Trash")
}

fn same_drive(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev(),
        _ => false,
    }
}

/// Whether a path can go to the Recycle Bin.
pub fn can_take(path: &Path) -> bool {
    let d = dir();
    let _ = std::fs::create_dir_all(d.join("files"));
    same_drive(path, &d)
}

fn encode(p: &Path) -> String {
    let mut s = String::new();
    for b in p.as_os_str().as_encoded_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => s.push(*b as char),
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

fn decode(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

/// Moves a file or folder into the Recycle Bin.
pub fn put(path: &Path) -> std::io::Result<()> {
    let d = dir();
    std::fs::create_dir_all(d.join("files"))?;
    std::fs::create_dir_all(d.join("info"))?;
    let base = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "item".into());
    let mut id = base.clone();
    let mut n = 1;
    // The info file is made first and exclusively, which reserves the name.
    let info = loop {
        let info = d.join("info").join(format!("{id}.trashinfo"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(_) => break info,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                n += 1;
                id = format!("{base}.{n}");
            }
            Err(e) => return Err(e),
        }
    };
    let (y, mo, da, h, mi, s, _) = crate::time::local(SystemTime::now());
    let abs = std::fs::canonicalize(path.parent().unwrap_or(Path::new("/"))).unwrap_or_default().join(path.file_name().unwrap_or_default());
    std::fs::write(&info, format!("[Trash Info]\nPath={}\nDeletionDate={y:04}-{mo:02}-{da:02}T{h:02}:{mi:02}:{s:02}\n", encode(&abs)))?;
    if let Err(e) = std::fs::rename(path, d.join("files").join(&id)) {
        let _ = std::fs::remove_file(&info);
        return Err(e);
    }
    Ok(())
}

pub fn list() -> Vec<Entry> {
    let d = dir();
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(d.join("info")) else { return v };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".trashinfo") else { continue };
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let original = text.lines().find_map(|l| l.strip_prefix("Path=")).map(decode).unwrap_or_default();
        let deleted = text.lines().find_map(|l| l.strip_prefix("DeletionDate=")).unwrap_or("").replace('T', " ");
        let f = d.join("files").join(id);
        let Ok(meta) = std::fs::symlink_metadata(&f) else { continue };
        v.push(Entry { id: id.to_string(), original, deleted, folder: meta.is_dir(), size: meta.len() });
    }
    v.sort_by(|a, b| b.deleted.cmp(&a.deleted));
    v
}

/// Puts an item back where it came from (with a new name if that is taken).
pub fn restore(e: &Entry) -> std::io::Result<()> {
    let d = dir();
    let mut target = e.original.clone();
    if let Some(p) = target.parent() {
        std::fs::create_dir_all(p)?;
    }
    if target.exists() {
        target = crate::explorer::ops::free_name(&target);
    }
    std::fs::rename(d.join("files").join(&e.id), &target)?;
    let _ = std::fs::remove_file(d.join("info").join(format!("{}.trashinfo", e.id)));
    Ok(())
}

pub fn remove(e: &Entry) -> std::io::Result<()> {
    let d = dir();
    let f = d.join("files").join(&e.id);
    if e.folder { std::fs::remove_dir_all(&f)? } else { std::fs::remove_file(&f)? }
    let _ = std::fs::remove_file(d.join("info").join(format!("{}.trashinfo", e.id)));
    Ok(())
}

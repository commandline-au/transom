//! Folders as the user sees them: drive letters, "This PC" and the C:\
//! view (design 2.4), shared by File Explorer and the file dialogs.

use std::path::{Path, PathBuf};
use std::time::SystemTime;
use transom_config::drives::{self, Drive};

#[derive(Debug, Clone, PartialEq)]
pub enum Loc {
    /// The drives.
    ThisPc,
    /// C:\ itself: Users, Programs and Config.
    CRoot,
    Real(PathBuf),
    /// Inside an archive (R14): the archive file and a '/'-separated path in
    /// it ("" for its top). Read-only; `path()` is None.
    Archive(PathBuf, String),
}

#[derive(Debug, Clone)]
pub struct Item {
    pub name: String,
    pub loc: Loc,
    pub folder: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// For drives in This PC.
    pub drive: Option<Drive>,
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// The user folders shown in the navigation pane, with their icon names.
pub fn user_folders() -> Vec<(&'static str, PathBuf, &'static str)> {
    let h = home();
    [("Desktop", "desktop"), ("Documents", "documents"), ("Downloads", "downloads"), ("Pictures", "pictures"), ("Music", "music"), ("Videos", "videos")]
        .into_iter()
        .map(|(n, i)| (n, h.join(n), i))
        .collect()
}

impl Loc {
    /// How the location is written in the address bar.
    pub fn display(&self, drives: &[Drive]) -> String {
        match self {
            Loc::ThisPc => "This PC".into(),
            Loc::CRoot => "C:\\".into(),
            Loc::Real(p) => drives::to_windows(p, drives),
            Loc::Archive(f, inner) if inner.is_empty() => drives::to_windows(f, drives),
            Loc::Archive(f, inner) => format!("{}\\{}", drives::to_windows(f, drives), inner.replace('/', "\\")),
        }
    }

    /// What the user typed into the address bar.
    pub fn parse(input: &str, drives: &[Drive]) -> Option<Loc> {
        let s = input.trim();
        if s.eq_ignore_ascii_case("this pc") {
            return Some(Loc::ThisPc);
        }
        if s.eq_ignore_ascii_case("c:") || s.eq_ignore_ascii_case("c:\\") || s.eq_ignore_ascii_case("c:/") {
            return Some(Loc::CRoot);
        }
        if s == "~" {
            return Some(Loc::Real(home()));
        }
        let p = drives::from_windows(s, drives)?;
        // A path through an archive (R14): "...\\Photos.zip\\2024".
        if !p.exists() {
            for anc in p.ancestors().skip(1) {
                if anc.is_file() && crate::archive::is_archive(anc) {
                    let rest: Vec<String> = p.strip_prefix(anc).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                    return Some(Loc::Archive(anc.to_path_buf(), rest.join("/")));
                }
            }
        }
        Some(Loc::Real(p))
    }

    pub fn parent(&self, drives: &[Drive]) -> Option<Loc> {
        match self {
            Loc::ThisPc => None,
            Loc::CRoot => Some(Loc::ThisPc),
            Loc::Real(p) => {
                // The top of a drive goes back to This PC; C:'s folders to C:\.
                if drives::C_FOLDERS.iter().any(|(_, r)| Path::new(r) == p) {
                    return Some(Loc::CRoot);
                }
                if drives.iter().any(|d| d.path.as_deref() == Some(p.as_path())) {
                    return Some(Loc::ThisPc);
                }
                p.parent().map(|q| Loc::Real(q.to_path_buf()))
            }
            Loc::Archive(f, inner) if inner.is_empty() => f.parent().map(|q| Loc::Real(q.to_path_buf())),
            Loc::Archive(f, inner) => Some(Loc::Archive(f.clone(), inner.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default())),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Loc::Real(p) => Some(p),
            _ => None,
        }
    }
}

/// What a location holds: folders first, then files, each by name.
/// Hidden unless "Hidden items" is on: dot names, as on Linux, and an ext4
/// drive's lost+found (the disk check's folder for pieces of files it
/// recovers; only the system can open it), as Windows hides System Volume
/// Information.
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || name == "lost+found"
}

pub fn list(loc: &Loc, drives: &[Drive], show_hidden: bool) -> Result<Vec<Item>, String> {
    let mut v = match loc {
        Loc::ThisPc => {
            // With the drives that wait to be opened (a USB drive with a Linux
            // file system): opened when double-clicked.
            let waiting = drives::waiting();
            return Ok(drives
                .iter()
                .chain(waiting.iter())
                .map(|d| Item {
                    name: drive_name(d),
                    loc: d.path.clone().map_or(Loc::CRoot, Loc::Real),
                    folder: true,
                    size: d.size,
                    modified: None,
                    drive: Some(d.clone()),
                })
                .collect())
        }
        Loc::CRoot => drives::C_FOLDERS
            .iter()
            .map(|(n, r)| Item { name: n.to_string(), loc: Loc::Real(PathBuf::from(r)), folder: true, size: 0, modified: std::fs::metadata(r).and_then(|m| m.modified()).ok(), drive: None })
            .collect(),
        Loc::Archive(f, inner) => {
            let all = crate::archive::entries(f).map_err(|e| format!("{} can't be opened: {e}", drives::to_windows(f, drives)))?;
            crate::archive::children(&all, inner)
                .into_iter()
                .map(|e| Item { name: e.path.rsplit('/').next().unwrap_or(&e.path).to_string(), loc: Loc::Archive(f.clone(), e.path.clone()), folder: e.folder, size: e.size, modified: e.modified, drive: None })
                .collect()
        }
        Loc::Real(p) => {
            let rd = std::fs::read_dir(p).map_err(|e| format!("{}: {}", loc.display(drives), plain_error(&e)))?;
            let mut v = Vec::new();
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let hidden = is_hidden(&name);
                if hidden && !show_hidden {
                    continue;
                }
                let path = e.path();
                // Links are followed, so a link to a folder opens like one.
                let meta = std::fs::metadata(&path).or_else(|_| e.metadata());
                let (folder, size, modified) = match &meta {
                    Ok(m) => (m.is_dir(), m.len(), m.modified().ok()),
                    Err(_) => (false, 0, None),
                };
                v.push(Item { name, loc: Loc::Real(path), folder, size, modified, drive: None });
            }
            v
        }
    };
    v.sort_by(|a, b| b.folder.cmp(&a.folder).then_with(|| natural_cmp(&a.name, &b.name)));
    Ok(v)
}

/// One message to authd that needs no prompt (a person's own network
/// drive, R13): its answer's text, or the error.
pub fn authd_ask(fields: &[&str]) -> Result<String, String> {
    use std::io::BufReader;
    let conn = std::os::unix::net::UnixStream::connect(transom_config::proto::SOCKET).map_err(|e| format!("the authorisation service: {e}"))?;
    transom_config::proto::send(&conn, fields).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = transom_config::proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("the authorisation service closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") => Ok(reply.get(1).cloned().unwrap_or_default()),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "refused".into())),
    }
}

/// Whether the person using the desktop has a limited account (R13): in
/// the group `limited`.
pub fn limited_me() -> bool {
    static LIMITED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LIMITED.get_or_init(|| {
        let n = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
        let mut g = vec![0 as libc::gid_t; n.max(0) as usize];
        let n = unsafe { libc::getgroups(g.len() as i32, g.as_mut_ptr()) };
        let limited = std::fs::read_to_string("/etc/group").ok().and_then(|t| t.lines().find_map(|l| l.strip_prefix("limited:x:").and_then(|r| r.split(':').next()).and_then(|n| n.parse::<u32>().ok())));
        limited.is_some_and(|gid| g.iter().take(n.max(0) as usize).any(|x| *x == gid))
    })
}

/// Whether "installed programs only" applies to the person using the
/// desktop (R13: a limited account, with the setting on).
pub fn installed_only_me() -> bool {
    static ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONLY.get_or_init(|| limited_me() && transom_config::limited().installed_only)
}

pub fn drive_name(d: &Drive) -> String {
    if d.blocked && limited_me() {
        // Nothing of what is on it until an administrator allows it.
        return format!("USB drive ({}:), needs an administrator", d.letter);
    }
    let label = if d.label.is_empty() { if d.removable { "USB drive" } else { "Local disk" } } else { &d.label };
    if d.approval {
        // Nothing of what is on it (not even its name) until approved.
        return format!("Local disk ({}:), needs an administrator", d.letter);
    }
    if d.locked {
        return format!("{label} ({}:), locked by BitLocker", d.letter);
    }
    if d.waiting {
        return format!("{label} ({}:), not opened", d.letter);
    }
    format!("{label} ({}:)", d.letter)
}

/// Names compared as Windows Explorer does: ignoring case, with numbers in
/// order (file2 before file10).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let n: String = std::iter::from_fn(|| x.next_if(|c| c.is_ascii_digit())).collect();
                let m: String = std::iter::from_fn(|| y.next_if(|c| c.is_ascii_digit())).collect();
                let (n, m) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(c), Some(d)) => {
                let o = c.to_lowercase().cmp(d.to_lowercase());
                if o.is_ne() {
                    return o;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// "12.3 KB", as Explorer shows sizes (1 KB = 1024 bytes).
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 { format!("{v:.1} {}", UNITS[u]) } else { format!("{:.0} {}", v, UNITS[u]) }
}

/// An error as a sentence, without Rust's "(os error 13)".
pub fn plain_error(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "access is denied".into(),
        std::io::ErrorKind::NotFound => "it doesn't exist".into(),
        std::io::ErrorKind::AlreadyExists => "it already exists".into(),
        _ => {
            let s = e.to_string();
            s.split(" (os error").next().unwrap_or(&s).to_lowercase()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "File2", "file1", "a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "file1", "File2", "file10"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(size_text(500), "500 bytes");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(20 * 1024 * 1024), "20 MB");
    }
}

//! Archives (R14; docs/desktop.md, "Zip files and other archives"): File
//! Explorer opens a zip (and 7z, RAR, tar, ISO: whatever libarchive reads,
//! as Windows 11 does) as a folder, read-only; Extract all; Compress to ZIP
//! file. Through libarchive, loaded when first needed (it is on the image
//! for Flatpak), as authd loads libwbclient.
//!
//! An archive's entries are read once per open (archives are read from the
//! start; a 7z or RAR can't be listed without reading it through), and kept
//! for the window by the file's size and date, so browsing its folders
//! doesn't read it again.

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

const OK: c_int = 0;
const EOF: c_int = 1;
const WARN: c_int = -20;
const AE_IFREG: u32 = 0o100000;
const AE_IFDIR: u32 = 0o040000;

#[allow(non_camel_case_types)]
type archive = c_void;
#[allow(non_camel_case_types)]
type entry = c_void;

/// libarchive's functions used here.
struct Lib {
    read_new: unsafe extern "C" fn() -> *mut archive,
    support_filter_all: unsafe extern "C" fn(*mut archive) -> c_int,
    support_format_all: unsafe extern "C" fn(*mut archive) -> c_int,
    add_passphrase: unsafe extern "C" fn(*mut archive, *const c_char) -> c_int,
    open_filename: unsafe extern "C" fn(*mut archive, *const c_char, usize) -> c_int,
    next_header: unsafe extern "C" fn(*mut archive, *mut *mut entry) -> c_int,
    read_data: unsafe extern "C" fn(*mut archive, *mut c_void, usize) -> isize,
    read_free: unsafe extern "C" fn(*mut archive) -> c_int,
    error_string: unsafe extern "C" fn(*mut archive) -> *const c_char,
    entry_pathname_utf8: unsafe extern "C" fn(*mut entry) -> *const c_char,
    entry_pathname: unsafe extern "C" fn(*mut entry) -> *const c_char,
    entry_size: unsafe extern "C" fn(*mut entry) -> i64,
    entry_size_is_set: unsafe extern "C" fn(*mut entry) -> c_int,
    entry_mtime: unsafe extern "C" fn(*mut entry) -> i64,
    entry_filetype: unsafe extern "C" fn(*mut entry) -> u32,
    entry_is_encrypted: unsafe extern "C" fn(*mut entry) -> c_int,
    write_new: unsafe extern "C" fn() -> *mut archive,
    write_set_format_zip: unsafe extern "C" fn(*mut archive) -> c_int,
    write_open_filename: unsafe extern "C" fn(*mut archive, *const c_char) -> c_int,
    write_header: unsafe extern "C" fn(*mut archive, *mut entry) -> c_int,
    write_data: unsafe extern "C" fn(*mut archive, *const c_void, usize) -> isize,
    write_close: unsafe extern "C" fn(*mut archive) -> c_int,
    write_free: unsafe extern "C" fn(*mut archive) -> c_int,
    entry_new: unsafe extern "C" fn() -> *mut entry,
    entry_free: unsafe extern "C" fn(*mut entry),
    entry_set_pathname_utf8: unsafe extern "C" fn(*mut entry, *const c_char),
    entry_set_size: unsafe extern "C" fn(*mut entry, i64),
    entry_set_filetype: unsafe extern "C" fn(*mut entry, u32),
    entry_set_perm: unsafe extern "C" fn(*mut entry, u32),
    entry_set_mtime: unsafe extern "C" fn(*mut entry, i64, std::ffi::c_long),
}

fn lib() -> Result<&'static Lib, String> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let h = libc::dlopen(c"libarchive.so.13".as_ptr(), libc::RTLD_NOW);
        if h.is_null() {
            return None;
        }
        macro_rules! f {
            ($name:literal) => {{
                let p = libc::dlsym(h, concat!($name, "\0").as_ptr().cast());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, _>(p)
            }};
        }
        Some(Lib {
            read_new: f!("archive_read_new"),
            support_filter_all: f!("archive_read_support_filter_all"),
            support_format_all: f!("archive_read_support_format_all"),
            add_passphrase: f!("archive_read_add_passphrase"),
            open_filename: f!("archive_read_open_filename"),
            next_header: f!("archive_read_next_header"),
            read_data: f!("archive_read_data"),
            read_free: f!("archive_read_free"),
            error_string: f!("archive_error_string"),
            entry_pathname_utf8: f!("archive_entry_pathname_utf8"),
            entry_pathname: f!("archive_entry_pathname"),
            entry_size: f!("archive_entry_size"),
            entry_size_is_set: f!("archive_entry_size_is_set"),
            entry_mtime: f!("archive_entry_mtime"),
            entry_filetype: f!("archive_entry_filetype"),
            entry_is_encrypted: f!("archive_entry_is_encrypted"),
            write_new: f!("archive_write_new"),
            write_set_format_zip: f!("archive_write_set_format_zip"),
            write_open_filename: f!("archive_write_open_filename"),
            write_header: f!("archive_write_header"),
            write_data: f!("archive_write_data"),
            write_close: f!("archive_write_close"),
            write_free: f!("archive_write_free"),
            entry_new: f!("archive_entry_new"),
            entry_free: f!("archive_entry_free"),
            entry_set_pathname_utf8: f!("archive_entry_set_pathname_utf8"),
            entry_set_size: f!("archive_entry_set_size"),
            entry_set_filetype: f!("archive_entry_set_filetype"),
            entry_set_perm: f!("archive_entry_set_perm"),
            entry_set_mtime: f!("archive_entry_set_mtime"),
        })
    })
    .as_ref()
    .ok_or_else(|| "the archive library (libarchive) isn't available".to_string())
}

/// The file extensions opened as archives (as Windows 11 opens them).
const EXTENSIONS: &[&str] = &["zip", "7z", "rar", "tar", "tgz", "tar.gz", "txz", "tar.xz", "tzst", "tar.zst", "cab"];

/// Whether File Explorer opens this file as a folder (by its name; an
/// archive that turns out not to be one says so when opened).
pub fn is_archive(p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    EXTENSIONS.iter().any(|e| name.ends_with(&format!(".{e}")))
}

/// One file or folder in an archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Its path inside, '/'-separated, without a leading or trailing '/'.
    pub path: String,
    pub folder: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub encrypted: bool,
}

/// An open read of an archive (freed when dropped).
struct Reader {
    lib: &'static Lib,
    a: *mut archive,
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { (self.lib.read_free)(self.a) };
    }
}

impl Reader {
    fn open(file: &Path, password: Option<&str>) -> Result<Reader, String> {
        let lib = lib()?;
        let c = CString::new(file.as_os_str().as_encoded_bytes()).map_err(|_| "a file name with a NUL".to_string())?;
        unsafe {
            let a = (lib.read_new)();
            if a.is_null() {
                return Err("out of memory".into());
            }
            let r = Reader { lib, a };
            (lib.support_filter_all)(a);
            (lib.support_format_all)(a);
            if let Some(pw) = password {
                let pw = CString::new(pw).map_err(|_| "a password with a NUL".to_string())?;
                (lib.add_passphrase)(a, pw.as_ptr());
            }
            if (lib.open_filename)(a, c.as_ptr(), 64 * 1024) != OK {
                return Err(r.error());
            }
            Ok(r)
        }
    }

    fn error(&self) -> String {
        let s = unsafe { (self.lib.error_string)(self.a) };
        let s = if s.is_null() { "unreadable".to_string() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() };
        plain(&s)
    }

    /// The next entry's header: None at the end.
    fn next(&mut self) -> Result<Option<(Entry, *mut entry)>, String> {
        let mut e: *mut entry = std::ptr::null_mut();
        let r = unsafe { (self.lib.next_header)(self.a, &mut e) };
        if r == EOF {
            return Ok(None);
        }
        if r != OK && r != WARN {
            return Err(self.error());
        }
        let l = self.lib;
        let raw = unsafe {
            let p = (l.entry_pathname_utf8)(e);
            let p = if p.is_null() { (l.entry_pathname)(e) } else { p };
            if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() }
        };
        let kind = unsafe { (l.entry_filetype)(e) };
        let folder = kind == AE_IFDIR || raw.ends_with('/');
        let size = if unsafe { (l.entry_size_is_set)(e) } != 0 { unsafe { (l.entry_size)(e) }.max(0) as u64 } else { 0 };
        let mtime = unsafe { (l.entry_mtime)(e) };
        let modified = (mtime > 0).then(|| SystemTime::UNIX_EPOCH + Duration::from_secs(mtime as u64));
        let encrypted = unsafe { (l.entry_is_encrypted)(e) } > 0;
        // Only files and folders: a link (it could point anywhere, outside
        // the folder extracted to) or a device is left out, with an empty
        // path, which every caller skips.
        let regular = kind == AE_IFREG || (kind == 0 && !folder);
        let path = if regular || folder { clean(&raw).unwrap_or_default() } else { String::new() };
        Ok(Some((Entry { path, folder, size, modified, encrypted }, e)))
    }

    /// The current entry's data, to `out`; the bytes written.
    fn copy_to(&mut self, out: &mut impl std::io::Write, stop: &dyn Fn() -> bool) -> Result<u64, String> {
        let mut buf = vec![0u8; 256 * 1024];
        let mut total = 0u64;
        loop {
            if stop() {
                return Err("cancelled".into());
            }
            let n = unsafe { (self.lib.read_data)(self.a, buf.as_mut_ptr().cast(), buf.len()) };
            if n == 0 {
                return Ok(total);
            }
            if n < 0 {
                return Err(self.error());
            }
            out.write_all(&buf[..n as usize]).map_err(|e| e.to_string())?;
            total += n as u64;
        }
    }
}

/// An entry's path made safe: '/'-separated, no leading '/', no "." or
/// ".." (an archive can't put a file outside the folder it is extracted
/// to: "zip slip"), no empty parts. None for an entry with nothing left.
pub fn clean(raw: &str) -> Option<String> {
    let raw = raw.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for p in raw.split('/') {
        match p {
            "" | "." => {}
            ".." => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// What a libarchive message means, in Transom's words.
fn plain(s: &str) -> String {
    let l = s.to_lowercase();
    if l.contains("passphrase") || l.contains("password") || l.contains("encrypt") {
        return "it is protected by a password".into();
    }
    if l.contains("unrecognized archive format") {
        return "it isn't an archive Transom can open, or it is damaged".into();
    }
    if l.contains("truncated") || l.contains("damaged") || l.contains("crc") {
        return "it is damaged or incomplete (a download that didn't finish?)".into();
    }
    s.trim_end_matches('.').to_string()
}

/// The entries of an archive, with every folder (some archives list only
/// files): read once and kept while the file stays the same.
pub fn entries(file: &Path) -> Result<Vec<Entry>, String> {
    static CACHE: OnceLock<Mutex<BTreeMap<PathBuf, (u64, Option<SystemTime>, Vec<Entry>)>>> = OnceLock::new();
    let meta = std::fs::metadata(file).map_err(|e| e.to_string())?;
    let stamp = (meta.len(), meta.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Some((len, m, v)) = cache.lock().unwrap().get(file) {
        if (*len, *m) == stamp {
            return Ok(v.clone());
        }
    }
    let mut r = Reader::open(file, None)?;
    let mut by_path: BTreeMap<String, Entry> = BTreeMap::new();
    while let Some((e, _)) = r.next()? {
        if e.path.is_empty() {
            continue;
        }
        // Its folders, for archives that list only files.
        let mut up = e.path.as_str();
        while let Some((parent, _)) = up.rsplit_once('/') {
            by_path.entry(parent.to_string()).or_insert_with(|| Entry { path: parent.to_string(), folder: true, size: 0, modified: None, encrypted: false });
            up = parent;
        }
        by_path.insert(e.path.clone(), e);
    }
    let v: Vec<Entry> = by_path.into_values().collect();
    let mut c = cache.lock().unwrap();
    if c.len() > 16 {
        c.clear();
    }
    c.insert(file.to_path_buf(), (stamp.0, stamp.1, v.clone()));
    Ok(v)
}

/// The entries directly in `inner` ("" for the top).
pub fn children(all: &[Entry], inner: &str) -> Vec<Entry> {
    all.iter()
        .filter(|e| match e.path.rsplit_once('/') {
            Some((parent, _)) => parent == inner,
            None => inner.is_empty(),
        })
        .cloned()
        .collect()
}

/// Whether any entry needs a password.
pub fn encrypted(file: &Path) -> bool {
    entries(file).is_ok_and(|v| v.iter().any(|e| e.encrypted))
}

/// Progress of an extraction or compression.
#[derive(Debug, Default, Clone)]
pub struct Progress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current: String,
}

/// Extracts the entries under `prefixes` (paths inside; empty = all) into
/// `dest`, each with its path below the prefix's parent (so a folder
/// chosen keeps its name). Existing files are replaced only if `replace`;
/// otherwise a name gets " (2)", as copies do.
pub fn extract(file: &Path, prefixes: &[String], dest: &Path, password: Option<&str>, replace: bool, progress: &dyn Fn(&Progress), stop: &dyn Fn() -> bool) -> Result<Vec<PathBuf>, String> {
    let all = entries(file)?;
    let wanted = |p: &str| prefixes.is_empty() || prefixes.iter().any(|w| p == w || p.starts_with(&format!("{w}/")));
    let base_of = |p: &str| -> String {
        // The part of an entry's path below its chosen prefix's parent.
        match prefixes.iter().find(|w| p == w.as_str() || p.starts_with(&format!("{w}/"))) {
            Some(w) => match w.rsplit_once('/') {
                Some((parent, _)) => p[parent.len() + 1..].to_string(),
                None => p.to_string(),
            },
            None => p.to_string(),
        }
    };
    let total: u64 = all.iter().filter(|e| !e.folder && wanted(&e.path)).map(|e| e.size).sum();
    let mut prog = Progress { done_bytes: 0, total_bytes: total, current: String::new() };
    std::fs::create_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut made: Vec<PathBuf> = Vec::new();
    let mut r = Reader::open(file, password)?;
    while let Some((e, _)) = r.next()? {
        if e.path.is_empty() || !wanted(&e.path) {
            continue;
        }
        let rel = base_of(&e.path);
        let target = safe_join(dest, &rel).ok_or_else(|| format!("'{}' would land outside the folder", e.path))?;
        if e.folder {
            std::fs::create_dir_all(&target).map_err(|err| format!("{}: {err}", target.display()))?;
            if !rel.contains('/') {
                made.push(target);
            }
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let target = if !replace && target.exists() { free_name(&target) } else { target };
        prog.current = rel.clone();
        progress(&prog);
        let tmp = target.with_file_name(format!(".{}.part", target.file_name().unwrap_or_default().to_string_lossy()));
        let mut out = std::fs::File::create(&tmp).map_err(|err| format!("{}: {err}", target.display()))?;
        let res = r.copy_to(&mut out, stop);
        drop(out);
        match res {
            Ok(n) => {
                std::fs::rename(&tmp, &target).map_err(|err| format!("{}: {err}", target.display()))?;
                if let Some(m) = e.modified {
                    if let Ok(f) = std::fs::File::options().write(true).open(&target) {
                        let _ = f.set_modified(m);
                    }
                }
                prog.done_bytes += n;
                progress(&prog);
                if !rel.contains('/') {
                    made.push(target);
                }
            }
            Err(err) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(err);
            }
        }
    }
    // Folders made only as parents of files (archives listing files only).
    for p in prefixes {
        let rel = base_of(p);
        if let Some(t) = safe_join(dest, &rel) {
            if t.is_dir() && !made.contains(&t) && !rel.contains('/') {
                made.push(t);
            }
        }
    }
    if prefixes.is_empty() {
        made.clear();
        if let Ok(rd) = std::fs::read_dir(dest) {
            made.extend(rd.flatten().map(|e| e.path()));
        }
    }
    Ok(made)
}

/// `dest`/`rel` for a cleaned relative path (None if it would leave `dest`).
fn safe_join(dest: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(dest.join(rel))
}

/// "name (2).ext", "name (3).ext"... the first that doesn't exist.
pub fn free_name(p: &Path) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..).map(|n| p.with_file_name(format!("{stem} ({n}){ext}"))).find(|q| !q.exists()).unwrap()
}

/// Where Extract all puts an archive by default: a folder of its name
/// beside it ("Photos.zip" -> "Photos"), as Windows does.
pub fn default_folder(file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_lowercase();
    let stem = EXTENSIONS
        .iter()
        .filter(|e| lower.ends_with(&format!(".{e}")))
        .max_by_key(|e| e.len())
        .map(|e| name[..name.len() - e.len() - 1].to_string())
        .unwrap_or(name);
    file.with_file_name(stem)
}

/// A temporary copy of entries, for opening one, copying or dragging out
/// (the archive itself is never changed): in the person's cache, emptied at
/// the next start of File Explorer.
pub fn temp_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| crate::fsview::home().join(".cache"));
    base.join("transom").join("archives").join(std::process::id().to_string())
}

/// Clears copies left by earlier File Explorer windows that have closed.
pub fn clear_old_temp() {
    let Some(root) = temp_dir().parent().map(Path::to_path_buf) else { return };
    let Ok(rd) = std::fs::read_dir(&root) else { return };
    for e in rd.flatten() {
        let alive = e.file_name().to_str().and_then(|s| s.parse::<i32>().ok()).is_some_and(|pid| Path::new(&format!("/proc/{pid}")).exists());
        if !alive {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Makes a zip of `items` (files and folders, each kept under its name) at
/// `zip`, as Windows' Compress to ZIP file; written beside first and moved
/// into place when complete.
pub fn compress(items: &[PathBuf], zip: &Path, progress: &dyn Fn(&Progress), stop: &dyn Fn() -> bool) -> Result<(), String> {
    let lib = lib()?;
    // Everything to write: (path inside, file on disc, folder).
    let mut list: Vec<(String, PathBuf, bool)> = Vec::new();
    for it in items {
        let name = it.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        walk(it, &name, &mut list);
    }
    let total: u64 = list.iter().filter(|e| !e.2).map(|e| std::fs::metadata(&e.1).map(|m| m.len()).unwrap_or(0)).sum();
    let mut prog = Progress { done_bytes: 0, total_bytes: total, current: String::new() };
    let tmp = zip.with_file_name(format!(".{}.part", zip.file_name().unwrap_or_default().to_string_lossy()));
    let ctmp = CString::new(tmp.as_os_str().as_encoded_bytes()).map_err(|_| "a file name with a NUL".to_string())?;
    let result = unsafe {
        let a = (lib.write_new)();
        if a.is_null() {
            return Err("out of memory".into());
        }
        let r = (|| -> Result<(), String> {
            let err = || {
                let s = (lib.error_string)(a);
                if s.is_null() { "can't write the zip".to_string() } else { CStr::from_ptr(s).to_string_lossy().into_owned() }
            };
            if (lib.write_set_format_zip)(a) != OK || (lib.write_open_filename)(a, ctmp.as_ptr()) != OK {
                return Err(err());
            }
            let mut buf = vec![0u8; 256 * 1024];
            for (inner, disk, folder) in &list {
                if stop() {
                    return Err("cancelled".into());
                }
                let meta = std::fs::metadata(disk).map_err(|e| format!("{}: {e}", disk.display()))?;
                let e = (lib.entry_new)();
                let name = CString::new(if *folder { format!("{inner}/") } else { inner.clone() }).map_err(|_| "a file name with a NUL".to_string())?;
                (lib.entry_set_pathname_utf8)(e, name.as_ptr());
                (lib.entry_set_filetype)(e, if *folder { AE_IFDIR } else { AE_IFREG });
                (lib.entry_set_perm)(e, if *folder { 0o755 } else { 0o644 });
                (lib.entry_set_size)(e, if *folder { 0 } else { meta.len() as i64 });
                let secs = meta.modified().ok().and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
                (lib.entry_set_mtime)(e, secs, 0);
                let h = (lib.write_header)(a, e);
                (lib.entry_free)(e);
                if h != OK && h != WARN {
                    return Err(err());
                }
                if *folder {
                    continue;
                }
                prog.current = inner.clone();
                progress(&prog);
                let mut f = std::fs::File::open(disk).map_err(|e| format!("{}: {e}", disk.display()))?;
                loop {
                    let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| format!("{}: {e}", disk.display()))?;
                    if n == 0 {
                        break;
                    }
                    if (lib.write_data)(a, buf.as_ptr().cast(), n) < 0 {
                        return Err(err());
                    }
                    prog.done_bytes += n as u64;
                }
                progress(&prog);
            }
            if (lib.write_close)(a) != OK {
                return Err(err());
            }
            Ok(())
        })();
        (lib.write_free)(a);
        r
    };
    match result {
        Ok(()) => std::fs::rename(&tmp, zip).map_err(|e| format!("{}: {e}", zip.display())),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn walk(p: &Path, inner: &str, out: &mut Vec<(String, PathBuf, bool)>) {
    let Ok(m) = std::fs::symlink_metadata(p) else { return };
    // Links aren't followed (a link to a big folder elsewhere would be
    // packed in): left out, as Windows' zip leaves out what it can't read.
    if m.file_type().is_symlink() {
        return;
    }
    if m.is_dir() {
        out.push((inner.to_string(), p.to_path_buf(), true));
        let mut kids: Vec<_> = std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        kids.sort();
        for k in kids {
            let name = k.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            walk(&k, &format!("{inner}/{name}"), out);
        }
    } else if m.is_file() {
        out.push((inner.to_string(), p.to_path_buf(), false));
    }
}

/// The zip's name for Compress to ZIP file: the item's name (one item, as
/// "Report.docx" -> "Report.zip", a folder "Photos" -> "Photos.zip"), or
/// the folder's own name for several, made free in `dir`.
pub fn zip_name(items: &[PathBuf], dir: &Path) -> PathBuf {
    let base = match items {
        [one] => one.file_stem().or_else(|| one.file_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archive".into()),
        _ => dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archive".into()),
    };
    let p = dir.join(format!("{base}.zip"));
    if p.exists() { free_name(&p) } else { p }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_paths_cant_leave_the_folder() {
        assert_eq!(clean("a/b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(clean("/a//./b/").as_deref(), Some("a/b"));
        assert_eq!(clean("a\\b.txt").as_deref(), Some("a/b.txt"));
        assert_eq!(clean("../evil"), None);
        assert_eq!(clean("a/../../evil"), None);
        assert_eq!(clean("./"), None);
        assert!(safe_join(Path::new("/d"), "a/b").is_some());
        assert!(safe_join(Path::new("/d"), "/etc/passwd").is_none());
    }

    #[test]
    fn compresses_lists_and_extracts() {
        if lib().is_err() {
            return; // no libarchive where the tests run
        }
        let d = std::env::temp_dir().join(format!("transom-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Photos/2024")).unwrap();
        std::fs::write(d.join("Photos/a.txt"), b"hello").unwrap();
        std::fs::write(d.join("Photos/2024/b.bin"), vec![7u8; 300_000]).unwrap();
        std::fs::write(d.join("note.txt"), b"note").unwrap();
        let zip = zip_name(&[d.join("Photos"), d.join("note.txt")], &d);
        assert_eq!(zip.file_name().unwrap(), &*format!("{}.zip", d.file_name().unwrap().to_string_lossy()));
        compress(&[d.join("Photos"), d.join("note.txt")], &zip, &|_| {}, &|| false).unwrap();
        let all = entries(&zip).unwrap();
        let names: Vec<String> = children(&all, "").into_iter().map(|e| e.path).collect();
        assert_eq!(names, vec!["Photos", "note.txt"]);
        assert_eq!(children(&all, "Photos/2024")[0].size, 300_000);
        // Extract all, then one folder chosen inside (it keeps its name).
        let out = d.join("out");
        extract(&zip, &[], &out, None, false, &|_| {}, &|| false).unwrap();
        assert_eq!(std::fs::read(out.join("Photos/a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(out.join("Photos/2024/b.bin")).unwrap().len(), 300_000);
        let one = d.join("one");
        let made = extract(&zip, &["Photos/2024".to_string()], &one, None, true, &|_| {}, &|| false).unwrap();
        assert_eq!(made, vec![one.join("2024")]);
        assert!(one.join("2024/b.bin").is_file());
        // Extracted again beside the first: kept, the new one named (2).
        extract(&zip, &["note.txt".to_string()], &out, None, false, &|_| {}, &|| false).unwrap();
        assert!(out.join("note (2).txt").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn names_as_windows_gives_them() {
        assert_eq!(default_folder(Path::new("/x/Photos.zip")), PathBuf::from("/x/Photos"));
        assert_eq!(default_folder(Path::new("/x/src.tar.gz")), PathBuf::from("/x/src"));
        assert!(is_archive(Path::new("a.ZIP")) && is_archive(Path::new("b.tar.xz")) && !is_archive(Path::new("c.txt")));
        let all = vec![
            Entry { path: "a".into(), folder: true, size: 0, modified: None, encrypted: false },
            Entry { path: "a/b.txt".into(), folder: false, size: 1, modified: None, encrypted: false },
            Entry { path: "c.txt".into(), folder: false, size: 1, modified: None, encrypted: false },
        ];
        assert_eq!(children(&all, "").len(), 2);
        assert_eq!(children(&all, "a").len(), 1);
    }
}

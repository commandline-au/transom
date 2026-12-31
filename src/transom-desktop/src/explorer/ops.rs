//! Copying, moving and deleting, in the background with progress.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// What happens when the destination already has an item of the same name.
/// Replace and Skip merge folders into the ones already there, as Windows
/// does; they differ only for files.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Conflict {
    /// Files already there are replaced.
    Replace,
    /// Files already there with the same size and date are left alone;
    /// others are replaced. A copy stopped part-way (a crash, a drive
    /// pulled out) can be finished this way: the half-copied file has the
    /// wrong size and a new date, so it is copied again.
    Skip,
    /// The item goes in beside, under a new name ("name - Copy").
    KeepBoth,
}

/// The same file, as far as a copy can tell: same size, and the same date
/// within 2 seconds (FAT keeps dates to 2 seconds).
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    if a.len() != b.len() {
        return false;
    }
    match (a.modified(), b.modified()) {
        (Ok(x), Ok(y)) => x.duration_since(y).or_else(|_| y.duration_since(x)).is_ok_and(|d| d.as_secs() < 2),
        _ => false,
    }
}

/// "report - Copy.txt", "report - Copy (2).txt" ...: a name not yet taken.
pub fn free_name(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new("/"));
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let dir_like = path.is_dir();
    let (stem, ext) = if dir_like { (path.file_name().unwrap_or_default().to_string_lossy().into_owned(), String::new()) } else { (stem, ext) };
    for n in 1.. {
        let name = if n == 1 { format!("{stem} - Copy{ext}") } else { format!("{stem} - Copy ({n}){ext}") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
    }
    unreachable!()
}

/// Files, folders and bytes found so far.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Count {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
}

/// Counts the files, folders (below the ones given) and bytes in `paths`,
/// telling `report` as it goes; stops early when `cancel` is set.
pub fn count(paths: &[PathBuf], cancel: &AtomicBool, report: &dyn Fn(Count)) -> Count {
    let mut c = Count::default();
    let mut stack: Vec<PathBuf> = paths.to_vec();
    while let Some(p) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if m.is_dir() {
            if !paths.contains(&p) {
                c.folders += 1;
            }
            if let Ok(rd) = std::fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|e| e.path()));
            }
        } else {
            c.files += 1;
            c.bytes += m.len();
        }
        report(c);
    }
    c
}

/// Total bytes in files and folders.
pub fn size_of(paths: &[PathBuf]) -> u64 {
    count(paths, &AtomicBool::new(false), &|_| {}).bytes
}

/// Where a copy or move has got to.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// Still counting what there is to copy.
    pub counting: bool,
    pub done: u64,
    pub total: u64,
    pub files_done: u64,
    pub files: u64,
    /// The file being copied now.
    pub current: String,
}

/// Copies (or moves) `items` into `dest`. `report` gets the progress now
/// and then; the result lists what went wrong, if anything. One file that
/// can't be copied (a name the drive won't take, a read error) doesn't stop
/// the rest. A cancelled copy leaves what was copied, but no half file.
pub fn transfer(items: &[PathBuf], dest: &Path, moving: bool, conflict: Conflict, cancel: &AtomicBool, report: &dyn Fn(&Progress)) -> Vec<String> {
    let mut errors = Vec::new();
    // Where each item goes; a move within one drive is just a rename.
    let mut todo: Vec<(PathBuf, PathBuf)> = Vec::new();
    for src in items {
        let Some(name) = src.file_name() else { continue };
        let mut target = dest.join(name);
        if target == *src {
            // Pasting into the same folder makes a copy beside it.
            if moving {
                continue;
            }
            target = free_name(&target);
        } else if target.exists() && conflict == Conflict::KeepBoth {
            target = free_name(&target);
        }
        if target.starts_with(src) {
            errors.push(format!("{} can't go inside itself.", name.to_string_lossy()));
            continue;
        }
        if moving && std::fs::rename(src, &target).is_ok() {
            continue;
        }
        todo.push((src.clone(), target));
    }
    if todo.is_empty() {
        return errors;
    }
    let mut p = Progress { counting: true, ..Default::default() };
    report(&p);
    let sources: Vec<PathBuf> = todo.iter().map(|(s, _)| s.clone()).collect();
    let c = count(&sources, cancel, &|c| {
        report(&Progress { counting: true, total: c.bytes, files: c.files, ..Default::default() });
    });
    p.counting = false;
    p.total = c.bytes;
    p.files = c.files;
    report(&p);
    // A copy (also a move between drives, which then deletes the original).
    for (src, target) in todo {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let before = errors.len();
        copy_tree(&src, &target, conflict, &mut p, cancel, report, &mut errors);
        if moving && errors.len() == before && !cancel.load(Ordering::Relaxed) {
            let r = if src.is_dir() { std::fs::remove_dir_all(&src) } else { std::fs::remove_file(&src) };
            if let Err(e) = r {
                errors.push(format!("{} was copied but not removed: {}.", src.file_name().unwrap_or_default().to_string_lossy(), crate::fsview::plain_error(&e)));
            }
        }
    }
    errors
}

fn copy_tree(src: &Path, dst: &Path, conflict: Conflict, p: &mut Progress, cancel: &AtomicBool, report: &dyn Fn(&Progress), errors: &mut Vec<String>) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let name = || src.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let fail = |errors: &mut Vec<String>, e: std::io::Error| errors.push(format!("{}: {}.", name(), crate::fsview::plain_error(&e)));
    let meta = match std::fs::symlink_metadata(src) {
        Ok(m) => m,
        Err(e) => return fail(errors, e),
    };
    let there = std::fs::symlink_metadata(dst).ok();
    if meta.file_type().is_symlink() {
        if there.as_ref().is_some_and(|t| !t.is_dir()) {
            let _ = std::fs::remove_file(dst);
        }
        if let Err(e) = std::fs::read_link(src).and_then(|link| std::os::unix::fs::symlink(link, dst)) {
            fail(errors, e);
        }
        return;
    }
    if meta.is_dir() {
        // A file where the folder goes is replaced by it.
        if there.as_ref().is_some_and(|t| !t.is_dir()) {
            if let Err(e) = std::fs::remove_file(dst) {
                return fail(errors, e);
            }
        }
        if let Err(e) = std::fs::create_dir_all(dst) {
            return fail(errors, e);
        }
        let entries = match std::fs::read_dir(src) {
            Ok(rd) => rd,
            Err(e) => return fail(errors, e),
        };
        for e in entries {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            match e {
                Ok(e) => copy_tree(&e.path(), &dst.join(e.file_name()), conflict, p, cancel, report, errors),
                Err(e) => fail(errors, e),
            }
        }
        if let Ok(t) = meta.modified() {
            let _ = std::fs::File::open(dst).and_then(|f| f.set_modified(t));
        }
        return;
    }
    if conflict == Conflict::Skip && there.as_ref().is_some_and(|t| t.is_file() && same_file(&meta, t)) {
        p.done += meta.len();
        p.files_done += 1;
        report(p);
        return;
    }
    p.current = name();
    report(p);
    let start = p.done;
    match copy_file(src, dst, &meta, p, cancel, report) {
        Ok(()) => {
            p.files_done += 1;
            report(p);
        }
        Err(e) => {
            // No half file left behind; its bytes count as dealt with, so
            // the bar still reaches the end.
            let _ = std::fs::remove_file(dst);
            p.done = start + meta.len();
            if e.kind() != std::io::ErrorKind::Interrupted {
                fail(errors, e);
            }
        }
    }
}

fn copy_file(src: &Path, dst: &Path, meta: &std::fs::Metadata, p: &mut Progress, cancel: &AtomicBool, report: &dyn Fn(&Progress)) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let mut from = std::fs::File::open(src)?;
    let mut to = std::fs::File::create(dst)?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        to.write_all(&buf[..n])?;
        p.done += n as u64;
        report(p);
    }
    let _ = to.set_permissions(meta.permissions());
    // Its date stays the original's, as Windows keeps it.
    if let Ok(t) = meta.modified() {
        let _ = to.set_modified(t);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("transom-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn copies_a_tree_keeping_dates_and_counts() {
        let d = tmp("tree");
        let src = d.join("music");
        std::fs::create_dir_all(src.join("a/b")).unwrap();
        std::fs::write(src.join("a/one.mp3"), vec![1u8; 3000]).unwrap();
        std::fs::write(src.join("a/b/two.mp3"), vec![2u8; 5000]).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        std::fs::File::options().write(true).open(src.join("a/one.mp3")).unwrap().set_modified(old).unwrap();
        let c = count(&[src.clone()], &AtomicBool::new(false), &|_| {});
        assert_eq!(c, Count { files: 2, folders: 2, bytes: 8000 });
        let dest = d.join("usb");
        std::fs::create_dir_all(&dest).unwrap();
        let last = std::cell::RefCell::new(Progress::default());
        let errors = transfer(&[src.clone()], &dest, false, Conflict::KeepBoth, &AtomicBool::new(false), &|p| *last.borrow_mut() = p.clone());
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::read(dest.join("music/a/b/two.mp3")).unwrap(), vec![2u8; 5000]);
        assert_eq!(std::fs::metadata(dest.join("music/a/one.mp3")).unwrap().modified().unwrap(), old);
        let p = last.borrow();
        assert_eq!((p.done, p.total, p.files_done, p.files, p.counting), (8000, 8000, 2, 2, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn one_bad_file_doesnt_stop_the_rest() {
        let d = tmp("bad");
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        std::fs::write(src.join("b.txt"), "b").unwrap();
        std::fs::write(src.join("c.txt"), "c").unwrap();
        // The destination already has a folder where b.txt would go.
        let dest = d.join("dest");
        std::fs::create_dir_all(dest.join("src/b.txt")).unwrap();
        let errors = transfer(&[src.clone()], &dest, false, Conflict::Replace, &AtomicBool::new(false), &|_| {});
        // Replace merges into dest/src: the folder in b.txt's way stays (a
        // folder isn't replaced by a file), the other two copy.
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(dest.join("src/a.txt").is_file() && dest.join("src/c.txt").is_file() && dest.join("src/b.txt").is_dir());
        std::fs::create_dir_all(dest.join("x/b.txt")).unwrap();
        // Skip: a folder where b.txt goes isn't the same file, and can't be
        // replaced by one: said, and the rest copy.
        let errors = transfer(&[src.join("a.txt"), src.join("b.txt"), src.join("c.txt")], &dest.join("x"), false, Conflict::Skip, &AtomicBool::new(false), &|_| {});
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(dest.join("x/a.txt").is_file() && dest.join("x/c.txt").is_file());
        // A folder in the way of one file of a tree: that file fails, the rest copy.
        let t = d.join("t");
        std::fs::create_dir_all(t.join("src/b.txt")).unwrap();
        let mut errors = Vec::new();
        let mut p = Progress::default();
        copy_tree(&src, &t.join("src"), Conflict::Replace, &mut p, &AtomicBool::new(false), &|_| {}, &mut errors);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("b.txt: "));
        assert!(t.join("src/a.txt").is_file() && t.join("src/c.txt").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn skip_finishes_a_copy_stopped_part_way() {
        let d = tmp("resume");
        let src = d.join("photos");
        std::fs::create_dir_all(src.join("2019")).unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
        for (name, n) in [("2019/a.jpg", 4000), ("2019/b.jpg", 6000), ("c.jpg", 2000)] {
            std::fs::write(src.join(name), vec![7u8; n]).unwrap();
            std::fs::File::options().write(true).open(src.join(name)).unwrap().set_modified(old).unwrap();
        }
        // The earlier copy: a.jpg finished, b.jpg half done (new date), c.jpg
        // never reached; and a file of the user's own already in the folder.
        let dest = d.join("usb");
        std::fs::create_dir_all(dest.join("photos/2019")).unwrap();
        std::fs::copy(src.join("2019/a.jpg"), dest.join("photos/2019/a.jpg")).unwrap();
        std::fs::File::options().write(true).open(dest.join("photos/2019/a.jpg")).unwrap().set_modified(old).unwrap();
        std::fs::write(dest.join("photos/2019/b.jpg"), vec![7u8; 1000]).unwrap();
        std::fs::write(dest.join("photos/notes.txt"), "mine").unwrap();
        let last = std::cell::RefCell::new(Progress::default());
        let errors = transfer(&[src.clone()], &dest, false, Conflict::Skip, &AtomicBool::new(false), &|p| *last.borrow_mut() = p.clone());
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(std::fs::metadata(dest.join("photos/2019/b.jpg")).unwrap().len(), 6000);
        assert_eq!(std::fs::metadata(dest.join("photos/2019/b.jpg")).unwrap().modified().unwrap(), old);
        assert!(dest.join("photos/c.jpg").is_file());
        assert_eq!(std::fs::read_to_string(dest.join("photos/notes.txt")).unwrap(), "mine");
        let p = last.borrow();
        assert_eq!((p.done, p.total, p.files_done, p.files), (12000, 12000, 3, 3));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cancelled_copy_leaves_no_half_file() {
        let d = tmp("cancel");
        std::fs::write(d.join("big"), vec![0u8; 3 << 20]).unwrap();
        std::fs::create_dir_all(d.join("dest")).unwrap();
        let cancel = AtomicBool::new(false);
        let errors = transfer(&[d.join("big")], &d.join("dest"), false, Conflict::KeepBoth, &cancel, &|p| {
            if p.done > 0 {
                cancel.store(true, Ordering::Relaxed);
            }
        });
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!d.join("dest/big").exists());
        let _ = std::fs::remove_dir_all(&d);
    }
}

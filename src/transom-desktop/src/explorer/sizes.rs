//! Show folder sizes (docs/desktop.md, File Explorer): what takes the room
//! on a drive or in a folder. A scan runs in the background and fills in a
//! tree of folders and files as it goes; the window (sizes_window.rs) shows
//! it as a tree, biggest first, or as a map of rectangles sized by share.
//!
//! Counted as Windows' own tools count, where Linux differs:
//! - a file with several names (hard links) counts once, at the first name
//!   found;
//! - links (symlinks, Transom's shortcuts) aren't followed and count as
//!   nothing, so a link back up the tree can't loop;
//! - the scan stays on the drive it started on: a drive mounted inside it
//!   is listed, marked, and not counted;
//! - *size* is the files' lengths; *size on disk* the blocks they hold, so
//!   a sparse file (a virtual disk, a download in progress) shows what it
//!   really takes;
//! - a folder the account may not read is marked, never left out silently.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub folder: bool,
    /// Bytes in the files' lengths, and in the blocks they hold.
    pub size: u64,
    pub on_disk: u64,
    /// Files and folders inside (all levels); a file counts itself.
    pub files: u64,
    pub folders: u64,
    /// The latest change to it or anything inside.
    pub modified: Option<SystemTime>,
    pub children: Vec<usize>,
    /// Its own path, for a starting folder (the others are found from their parent's).
    pub abs: Option<PathBuf>,
    /// Why it wasn't counted (fully): "can't be read", "another drive".
    pub problem: Option<&'static str>,
    /// Read and counted (folders: their own entries; files at once).
    pub done: bool,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub nodes: Vec<Node>,
    pub done: bool,
    /// Folders that couldn't be read.
    pub unreadable: u64,
    /// Bumped at every change, so the window redraws only when needed.
    pub version: u64,
}

pub const CANT_READ: &str = "can't be read";
pub const OTHER_DRIVE: &str = "another drive, not counted";

impl Scan {
    /// A scan of `roots` (one folder, or several under a made-up top named
    /// `title`, as C: is Users, Programs and Config).
    pub fn new(title: &str, roots: &[PathBuf]) -> Scan {
        let mut s = Scan::default();
        if let [r] = roots {
            s.nodes.push(Node { name: title.into(), folder: true, abs: Some(r.clone()), ..Default::default() });
        } else {
            s.nodes.push(Node { name: title.into(), folder: true, done: true, ..Default::default() });
            for r in roots {
                let name = r.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| r.to_string_lossy().into_owned());
                s.nodes.push(Node { name, parent: Some(0), folder: true, abs: Some(r.clone()), ..Default::default() });
                let i = s.nodes.len() - 1;
                s.nodes[0].children.push(i);
                s.nodes[0].folders += 1;
            }
        }
        s
    }

    pub fn path(&self, mut i: usize) -> Option<PathBuf> {
        let mut names = Vec::new();
        loop {
            let n = self.nodes.get(i)?;
            if let Some(a) = &n.abs {
                let mut p = a.clone();
                p.extend(names.iter().rev());
                return Some(p);
            }
            names.push(n.name.clone());
            i = n.parent?;
        }
    }

    /// The folders to read: starting folders not read yet.
    fn starts(&self) -> Vec<usize> {
        (0..self.nodes.len()).filter(|i| self.nodes[*i].abs.is_some()).collect()
    }

    /// Adds sizes and counts to a node and everything above it.
    fn add_up(&mut self, from: usize, size: u64, on_disk: u64, files: u64, folders: u64, modified: Option<SystemTime>) {
        let mut at = Some(from);
        while let Some(i) = at {
            let n = &mut self.nodes[i];
            n.size += size;
            n.on_disk += on_disk;
            n.files += files;
            n.folders += folders;
            if modified > n.modified {
                n.modified = modified;
            }
            at = n.parent;
        }
    }

    /// Takes a node (and all inside it) out, as after sending it to the
    /// Recycle Bin: its sizes come off everything above it.
    pub fn remove(&mut self, i: usize) {
        let Some(n) = self.nodes.get(i).cloned() else { return };
        let Some(p) = n.parent else { return };
        let folders = n.folders + u64::from(n.folder);
        let mut at = Some(p);
        while let Some(j) = at {
            let m = &mut self.nodes[j];
            m.size = m.size.saturating_sub(n.size);
            m.on_disk = m.on_disk.saturating_sub(n.on_disk);
            m.files = m.files.saturating_sub(n.files);
            m.folders = m.folders.saturating_sub(folders);
            at = m.parent;
        }
        self.nodes[p].children.retain(|c| *c != i);
        self.version += 1;
    }

    /// Children of `i`, biggest first (by size on disk or size).
    pub fn sorted_children(&self, i: usize, on_disk: bool) -> Vec<usize> {
        let mut v = self.nodes[i].children.clone();
        let key = |c: &usize| if on_disk { self.nodes[*c].on_disk } else { self.nodes[*c].size };
        v.sort_by(|a, b| key(b).cmp(&key(a)).then_with(|| self.nodes[*a].name.to_lowercase().cmp(&self.nodes[*b].name.to_lowercase())));
        v
    }
}

/// Reads one folder, outside the lock: its entries' names, kinds and sizes.
struct Entry {
    name: String,
    folder: bool,
    size: u64,
    on_disk: u64,
    modified: Option<SystemTime>,
    other_drive: bool,
}

fn read_folder(path: &Path, dev: u64, seen: &mut HashSet<(u64, u64)>) -> Result<Vec<Entry>, std::io::Error> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(path)?.flatten() {
        // Not followed: a link counts as nothing (and can't loop).
        let Ok(m) = e.metadata() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        let ft = m.file_type();
        if ft.is_symlink() {
            continue;
        }
        let modified = m.modified().ok();
        if ft.is_dir() {
            v.push(Entry { name, folder: true, size: 0, on_disk: 0, modified, other_drive: m.dev() != dev });
            continue;
        }
        // A file with several names counts once.
        if m.nlink() > 1 && !seen.insert((m.dev(), m.ino())) {
            continue;
        }
        v.push(Entry { name, folder: false, size: m.len(), on_disk: m.blocks() * 512, modified, other_drive: false });
    }
    Ok(v)
}

/// Scans everything `scan` starts with, filling it in as it goes (each
/// folder under the lock only while its entries are added). Stops when
/// `cancel` is set.
pub fn run(scan: &Mutex<Scan>, cancel: &AtomicBool) {
    let starts = scan.lock().unwrap().starts();
    let mut seen = HashSet::new();
    for s in starts {
        let Some(root) = scan.lock().unwrap().path(s) else { continue };
        let dev = match std::fs::metadata(&root) {
            Ok(m) => m.dev(),
            Err(_) => {
                let mut g = scan.lock().unwrap();
                g.nodes[s].problem = Some(CANT_READ);
                g.nodes[s].done = true;
                g.unreadable += 1;
                continue;
            }
        };
        let mut stack = vec![(s, root)];
        while let Some((i, path)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let entries = read_folder(&path, dev, &mut seen);
            let mut g = scan.lock().unwrap();
            let entries = match entries {
                Ok(e) => e,
                Err(_) => {
                    g.nodes[i].problem = Some(CANT_READ);
                    g.nodes[i].done = true;
                    g.unreadable += 1;
                    g.version += 1;
                    continue;
                }
            };
            let (mut size, mut on_disk, mut files, mut folders, mut latest) = (0, 0, 0, 0, None);
            for e in entries {
                let idx = g.nodes.len();
                let mut n = Node { name: e.name, parent: Some(i), folder: e.folder, modified: e.modified, ..Default::default() };
                if e.folder {
                    folders += 1;
                    if e.other_drive {
                        n.problem = Some(OTHER_DRIVE);
                        n.done = true;
                    } else {
                        stack.push((idx, path.join(&n.name)));
                    }
                } else {
                    n.size = e.size;
                    n.on_disk = e.on_disk;
                    n.files = 1;
                    n.done = true;
                    size += e.size;
                    on_disk += e.on_disk;
                    files += 1;
                }
                if e.modified > latest {
                    latest = e.modified;
                }
                g.nodes.push(n);
                g.nodes[i].children.push(idx);
            }
            g.add_up(i, size, on_disk, files, folders, latest);
            g.nodes[i].done = true;
            g.version += 1;
        }
    }
    let mut g = scan.lock().unwrap();
    g.done = true;
    g.version += 1;
}

/// A rectangle of the map, in the map's own units.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub node: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 0 for the folder shown's own items, 1 for what is inside those.
    pub depth: i32,
    /// Its top-level item's position (for the colour).
    pub group: usize,
}

/// Squarified treemap (Bruls, Huizing and van Wijk): `sizes` (biggest
/// first, none zero) laid out in the rectangle, rows along its shorter side,
/// each row as close to squares as it can be. Answers one rectangle per size.
pub fn squarify(sizes: &[f64], x: f32, y: f32, w: f32, h: f32) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::with_capacity(sizes.len());
    let total: f64 = sizes.iter().sum();
    if total <= 0.0 || w <= 0.0 || h <= 0.0 {
        return sizes.iter().map(|_| (x, y, 0.0, 0.0)).collect();
    }
    let scale = (w as f64 * h as f64) / total;
    let areas: Vec<f64> = sizes.iter().map(|s| s * scale).collect();
    let (mut x, mut y, mut w, mut h) = (x as f64, y as f64, w as f64, h as f64);
    let worst = |row: &[f64], side: f64| {
        let s: f64 = row.iter().sum();
        let (mx, mn) = row.iter().fold((0.0f64, f64::MAX), |(a, b), r| (a.max(*r), b.min(*r)));
        ((side * side * mx) / (s * s)).max((s * s) / (side * side * mn))
    };
    let mut i = 0;
    while i < areas.len() {
        let side = w.min(h);
        let mut j = i + 1;
        while j < areas.len() && worst(&areas[i..=j], side) <= worst(&areas[i..j], side) {
            j += 1;
        }
        let row = &areas[i..j];
        let s: f64 = row.iter().sum();
        if w >= h {
            // A column at the left, as wide as the row needs.
            let cw = if h > 0.0 { s / h } else { 0.0 };
            let mut yy = y;
            for a in row {
                let rh = if cw > 0.0 { a / cw } else { 0.0 };
                out.push((x as f32, yy as f32, cw as f32, rh as f32));
                yy += rh;
            }
            x += cw;
            w -= cw;
        } else {
            let rh = if w > 0.0 { s / w } else { 0.0 };
            let mut xx = x;
            for a in row {
                let cw = if rh > 0.0 { a / rh } else { 0.0 };
                out.push((xx as f32, y as f32, cw as f32, rh as f32));
                xx += cw;
            }
            y += rh;
            h -= rh;
        }
        i = j;
    }
    out
}

/// The map of folder `top`: its items, and inside each folder big enough
/// (wider than `min_w`, taller than `min_h` plus a strip of `header` for
/// its name) its own items. At most `limit` tiles; the smallest go.
pub fn map(scan: &Scan, top: usize, on_disk: bool, w: f32, h: f32, header: f32, limit: usize) -> Vec<Tile> {
    let size = |i: usize| if on_disk { scan.nodes[i].on_disk } else { scan.nodes[i].size } as f64;
    let mut tiles = Vec::new();
    let kids: Vec<usize> = scan.sorted_children(top, on_disk).into_iter().filter(|c| size(*c) > 0.0).collect();
    let kids: Vec<usize> = kids.into_iter().take(limit).collect();
    let rects = squarify(&kids.iter().map(|c| size(*c)).collect::<Vec<_>>(), 0.0, 0.0, w, h);
    for (g, (c, r)) in kids.iter().zip(rects).enumerate() {
        tiles.push(Tile { node: *c, x: r.0, y: r.1, w: r.2, h: r.3, depth: 0, group: g });
    }
    let (min_w, min_h) = (48.0, header + 24.0);
    let firsts: Vec<Tile> = tiles.clone();
    for t in firsts {
        if !scan.nodes[t.node].folder || t.w < min_w || t.h < min_h || tiles.len() >= limit {
            continue;
        }
        let inner: Vec<usize> = scan.sorted_children(t.node, on_disk).into_iter().filter(|c| size(*c) > 0.0).take(limit - tiles.len()).collect();
        let pad = 3.0;
        let rects = squarify(&inner.iter().map(|c| size(*c)).collect::<Vec<_>>(), t.x + pad, t.y + header, t.w - 2.0 * pad, t.h - header - pad);
        for (c, r) in inner.iter().zip(rects) {
            if r.2 >= 2.0 && r.3 >= 2.0 {
                tiles.push(Tile { node: *c, x: r.0, y: r.1, w: r.2, h: r.3, depth: 1, group: t.group });
            }
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("transom-sizes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn scanned(d: &Path) -> Scan {
        let s = Mutex::new(Scan::new("t", &[d.to_path_buf()]));
        run(&s, &AtomicBool::new(false));
        s.into_inner().unwrap()
    }

    fn child(s: &Scan, i: usize, name: &str) -> usize {
        *s.nodes[i].children.iter().find(|c| s.nodes[**c].name == name).unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn counts_folders_and_files_up_the_tree() {
        let d = tmp("tree");
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/x"), vec![0u8; 1000]).unwrap();
        std::fs::write(d.join("a/y"), vec![0u8; 500]).unwrap();
        std::fs::write(d.join("z"), vec![0u8; 20]).unwrap();
        let s = scanned(&d);
        assert!(s.done);
        assert_eq!((s.nodes[0].size, s.nodes[0].files, s.nodes[0].folders), (1520, 3, 2));
        let a = child(&s, 0, "a");
        assert_eq!((s.nodes[a].size, s.nodes[a].files, s.nodes[a].folders), (1500, 2, 1));
        assert_eq!(s.sorted_children(0, false).first(), Some(&a));
        assert_eq!(s.path(child(&s, a, "b")), Some(d.join("a/b")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn hard_links_count_once() {
        let d = tmp("hard");
        std::fs::write(d.join("one"), vec![1u8; 4096]).unwrap();
        std::fs::hard_link(d.join("one"), d.join("two")).unwrap();
        let s = scanned(&d);
        assert_eq!((s.nodes[0].size, s.nodes[0].files), (4096, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn links_are_not_followed_even_in_a_loop() {
        let d = tmp("loop");
        std::fs::create_dir(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/f"), vec![0u8; 100]).unwrap();
        symlink(&d, d.join("sub/up")).unwrap();
        symlink(d.join("sub/f"), d.join("f-link")).unwrap();
        let s = scanned(&d);
        assert_eq!((s.nodes[0].size, s.nodes[0].files, s.nodes[0].folders), (100, 1, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sparse_files_show_what_they_take() {
        let d = tmp("sparse");
        let f = std::fs::File::create(d.join("disk.img")).unwrap();
        f.set_len(64 * 1024 * 1024).unwrap();
        let s = scanned(&d);
        assert_eq!(s.nodes[0].size, 64 * 1024 * 1024);
        assert!(s.nodes[0].on_disk < 1024 * 1024, "on disk {}", s.nodes[0].on_disk);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unreadable_folders_are_marked() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("locked");
        std::fs::create_dir(d.join("closed")).unwrap();
        std::fs::write(d.join("closed/f"), b"x").unwrap();
        std::fs::set_permissions(d.join("closed"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let s = scanned(&d);
        let c = child(&s, 0, "closed");
        // root reads everything (the tests may run as root in the build container).
        if std::fs::read_dir(d.join("closed")).is_err() {
            assert_eq!(s.nodes[c].problem, Some(CANT_READ));
            assert_eq!(s.unreadable, 1);
        }
        std::fs::set_permissions(d.join("closed"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn several_starting_folders_under_one_top() {
        let (a, b) = (tmp("rootA"), tmp("rootB"));
        std::fs::write(a.join("f"), vec![0u8; 10]).unwrap();
        std::fs::write(b.join("g"), vec![0u8; 30]).unwrap();
        let s = Mutex::new(Scan::new("C:", &[a.clone(), b.clone()]));
        run(&s, &AtomicBool::new(false));
        let s = s.into_inner().unwrap();
        assert_eq!((s.nodes[0].size, s.nodes[0].files, s.nodes[0].folders), (40, 2, 2));
        assert_eq!(s.path(s.sorted_children(0, false)[0]), Some(b.clone()));
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    #[test]
    fn removing_takes_the_sizes_off_above() {
        let d = tmp("remove");
        std::fs::create_dir(d.join("a")).unwrap();
        std::fs::write(d.join("a/x"), vec![0u8; 300]).unwrap();
        std::fs::write(d.join("y"), vec![0u8; 50]).unwrap();
        let mut s = scanned(&d);
        let a = child(&s, 0, "a");
        s.remove(a);
        assert_eq!((s.nodes[0].size, s.nodes[0].files, s.nodes[0].folders), (50, 1, 0));
        assert_eq!(s.nodes[0].children.len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn squarified_tiles_fill_the_area_in_proportion() {
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let r = squarify(&sizes, 0.0, 0.0, 600.0, 400.0);
        assert_eq!(r.len(), 7);
        let total: f32 = r.iter().map(|t| t.2 * t.3).sum();
        assert!((total - 240_000.0).abs() < 1.0, "{total}");
        for (t, s) in r.iter().zip(sizes) {
            assert!(((t.2 * t.3) - (s as f32 / 24.0 * 240_000.0)).abs() < 1.0);
            assert!(t.0 >= -0.01 && t.1 >= -0.01 && t.0 + t.2 <= 600.01 && t.1 + t.3 <= 400.01, "{t:?}");
        }
        // The paper's example: the first two make a column of two squares.
        let r = squarify(&sizes, 0.0, 0.0, 6.0, 4.0);
        assert!((r[0].2 - 3.0).abs() < 0.01 && (r[0].3 - 2.0).abs() < 0.01, "{:?}", r[0]);
    }

    #[test]
    fn map_nests_one_level_inside_big_folders() {
        let d = tmp("map");
        std::fs::create_dir(d.join("big")).unwrap();
        std::fs::write(d.join("big/a"), vec![0u8; 6000]).unwrap();
        std::fs::write(d.join("big/b"), vec![0u8; 3000]).unwrap();
        std::fs::write(d.join("small"), vec![0u8; 1000]).unwrap();
        let s = scanned(&d);
        let t = map(&s, 0, false, 500.0, 300.0, 18.0, 100);
        assert_eq!(t.iter().filter(|t| t.depth == 0).count(), 2);
        assert_eq!(t.iter().filter(|t| t.depth == 1).count(), 2);
        let big = child(&s, 0, "big");
        assert_eq!(t[0].node, big);
        assert!(t.iter().filter(|t| t.depth == 1).all(|t| t.group == 0));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

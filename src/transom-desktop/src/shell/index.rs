//! File search for the start menu: the names of the files and folders in
//! the user's own folder (design 6: indexed only when the computer is idle).
//!
//! The index is built in the background at the lowest CPU and disk
//! priority, starting a minute after sign-in, and rebuilt when the start
//! menu opens if it is over half an hour old. No timer runs for it.
//! Hidden files and folders (starting with '.') are left out.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    lower: String,
    pub path: PathBuf,
    pub folder: bool,
}

#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    built: Option<Instant>,
    running: bool,
}

static INDEX: Mutex<Option<Arc<Mutex<State>>>> = Mutex::new(None);

const LIMIT: usize = 50_000;
const STALE: Duration = Duration::from_secs(30 * 60);

fn state() -> Arc<Mutex<State>> {
    INDEX.lock().unwrap().get_or_insert_with(Arc::default).clone()
}

/// Starts building after `delay`, unless a build is running or fresh.
pub fn refresh(delay: Duration) {
    let st = state();
    {
        let mut s = st.lock().unwrap();
        if s.running || s.built.is_some_and(|t| t.elapsed() < STALE) {
            return;
        }
        s.running = true;
    }
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        // The lowest priorities, so games and work never wait for it.
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            // ioprio_set(IOPRIO_WHO_PROCESS, this thread, class idle).
            libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
        }
        let entries = build();
        let mut s = st.lock().unwrap();
        s.entries = entries;
        s.built = Some(Instant::now());
        s.running = false;
    });
}

fn build() -> Vec<Entry> {
    let mut out = Vec::new();
    let mut stack = vec![(crate::fsview::home(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let folder = ft.is_dir();
            if folder && depth < 12 {
                stack.push((e.path(), depth + 1));
            }
            out.push(Entry { lower: name.to_lowercase(), name, path: e.path(), folder });
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

/// Up to `max` files and folders whose names contain the words typed,
/// names starting with them first.
pub fn search(query: &str, max: usize) -> Vec<Entry> {
    let q = query.trim().to_lowercase();
    if q.len() < 2 {
        return Vec::new();
    }
    let st = state();
    let s = st.lock().unwrap();
    let mut hits: Vec<(u8, &Entry)> = s
        .entries
        .iter()
        .filter_map(|e| {
            if e.lower.starts_with(&q) {
                Some((0, e))
            } else if e.lower.contains(&q) {
                Some((1, e))
            } else {
                None
            }
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())));
    hits.into_iter().take(max).map(|(_, e)| e.clone()).collect()
}

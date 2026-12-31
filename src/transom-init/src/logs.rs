//! Plain-text logs: one file per service, each line stamped with the time.
//!
//! A log is rotated when it passes the size limit: `name.log` becomes
//! `name.1.log`, `name.1.log` becomes `name.2.log`, and so on up to the number
//! of copies kept. Until the data disk is mounted, logs are written to RAM
//! (/var/log/transom) and moved to /data/logs when it appears.

use crate::sys::timestamp;
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const EARLY_DIR: &str = "/var/log/transom";

struct Sink {
    file: Option<File>,
    size: u64,
    /// Bytes after the last newline, waiting for the rest of their line.
    partial: Vec<u8>,
}

pub struct Logs {
    dir: PathBuf,
    max_size: u64,
    keep: u32,
    sinks: HashMap<String, Sink>,
}

impl Logs {
    pub fn new(dir: &Path, max_size: u64, keep: u32) -> Logs {
        let _ = fs::create_dir_all(dir);
        Logs { dir: dir.to_path_buf(), max_size, keep, sinks: HashMap::new() }
    }

    pub fn set_limits(&mut self, max_size: u64, keep: u32) {
        self.max_size = max_size;
        self.keep = keep;
    }

    fn path(&self, name: &str, n: u32) -> PathBuf {
        if n == 0 { self.dir.join(format!("{name}.log")) } else { self.dir.join(format!("{name}.{n}.log")) }
    }

    fn open(&self, name: &str) -> Sink {
        let path = self.path(name, 0);
        let file = OpenOptions::new().create(true).append(true).open(&path).ok();
        let size = file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        Sink { file, size, partial: Vec::new() }
    }

    /// Writes one complete line to `name`'s log.
    pub fn line(&mut self, name: &str, text: &str) {
        let stamped = format!("{} {}\n", timestamp(), text.trim_end_matches(['\r', '\n']));
        if !self.sinks.contains_key(name) {
            let sink = self.open(name);
            self.sinks.insert(name.to_string(), sink);
        }
        let needs_rotation = {
            let sink = self.sinks.get_mut(name).unwrap();
            if let Some(f) = sink.file.as_mut() {
                if f.write_all(stamped.as_bytes()).is_ok() {
                    sink.size += stamped.len() as u64;
                }
            }
            sink.size >= self.max_size
        };
        if needs_rotation {
            self.rotate(name);
        }
    }

    /// Feeds raw output from a service; complete lines are written at once.
    pub fn feed(&mut self, name: &str, bytes: &[u8]) {
        let mut pending = match self.sinks.get_mut(name) {
            Some(s) => std::mem::take(&mut s.partial),
            None => Vec::new(),
        };
        pending.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(pos) = pending[start..].iter().position(|&b| b == b'\n') {
            let text = String::from_utf8_lossy(&pending[start..start + pos]).into_owned();
            self.line(name, &text);
            start += pos + 1;
        }
        let rest = pending[start..].to_vec();
        // A very long line without a newline is written in pieces.
        if rest.len() > 16 * 1024 {
            let text = String::from_utf8_lossy(&rest).into_owned();
            self.line(name, &text);
        } else if !rest.is_empty() {
            if !self.sinks.contains_key(name) {
                let sink = self.open(name);
                self.sinks.insert(name.to_string(), sink);
            }
            self.sinks.get_mut(name).unwrap().partial = rest;
        }
    }

    /// Writes out a half line left when a service's output closes.
    pub fn flush_partial(&mut self, name: &str) {
        if let Some(s) = self.sinks.get_mut(name) {
            if !s.partial.is_empty() {
                let text = String::from_utf8_lossy(&std::mem::take(&mut s.partial)).into_owned();
                self.line(name, &text);
            }
        }
    }

    fn rotate(&mut self, name: &str) {
        if let Some(s) = self.sinks.get_mut(name) {
            s.file = None;
        }
        if self.keep == 0 {
            let _ = fs::remove_file(self.path(name, 0));
        } else {
            let _ = fs::remove_file(self.path(name, self.keep));
            for n in (0..self.keep).rev() {
                let _ = fs::rename(self.path(name, n), self.path(name, n + 1));
            }
        }
        let fresh = self.open(name);
        let partial = self.sinks.get_mut(name).map(|s| std::mem::take(&mut s.partial)).unwrap_or_default();
        self.sinks.insert(name.to_string(), Sink { partial, ..fresh });
    }

    /// Moves every log to a new folder (when the data disk is mounted). What
    /// was written so far is appended to any log already there.
    pub fn move_to(&mut self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        let old = std::mem::replace(&mut self.dir, dir.to_path_buf());
        for sink in self.sinks.values_mut() {
            sink.file = None;
        }
        if let Ok(entries) = fs::read_dir(&old) {
            for e in entries.flatten() {
                let from = e.path();
                let to = dir.join(e.file_name());
                let mut text = fs::read(&from).unwrap_or_default();
                if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&to) {
                    if f.write_all(&text).is_ok() {
                        let _ = fs::remove_file(&from);
                    }
                }
                text.clear();
            }
        }
        let names: Vec<String> = self.sinks.keys().cloned().collect();
        for name in names {
            let fresh = self.open(&name);
            let partial = std::mem::take(&mut self.sinks.get_mut(&name).unwrap().partial);
            self.sinks.insert(name, Sink { partial, ..fresh });
        }
        Ok(())
    }

    /// Closes every file (before unmounting the data disk).
    pub fn close_all(&mut self) {
        let names: Vec<String> = self.sinks.keys().cloned().collect();
        for n in &names {
            self.flush_partial(n);
        }
        for s in self.sinks.values_mut() {
            if let Some(f) = s.file.take() {
                let _ = f.sync_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_rotation() {
        let dir = std::env::temp_dir().join(format!("transom-logs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut logs = Logs::new(&dir, 100, 2);
        logs.feed("svc", b"first li");
        logs.feed("svc", b"ne\nsecond\nthi");
        let text = fs::read_to_string(dir.join("svc.log")).unwrap();
        assert!(text.ends_with(" first line\n") || text.contains(" first line\n"));
        assert!(text.contains(" second\n") && !text.contains("thi"));
        for i in 0..20 {
            logs.line("svc", &format!("filler line {i}"));
        }
        assert!(dir.join("svc.1.log").exists() && dir.join("svc.2.log").exists() && !dir.join("svc.3.log").exists());
        let moved = dir.join("moved");
        logs.move_to(&moved).unwrap();
        logs.line("svc", "after move");
        assert!(fs::read_to_string(moved.join("svc.log")).unwrap().contains("after move"));
        let _ = fs::remove_dir_all(&dir);
    }
}

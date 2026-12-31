//! The session's log kept small. transom-login points the compositor's output
//! (and so that of everything it starts) at `desktop.log` in the runtime
//! folder, which is in memory; nothing trimmed it, so a session left running
//! for months gave it more and more memory (the release candidate's soak,
//! 2026-12-27: about 4 MB a day under constant use, half a megabyte in two
//! days of ordinary use). Every five minutes, a log past `CAP` is copied to
//! `desktop.old.log` (as transom-login keeps the last session's) and starts
//! again, with a line saying so. At most about twice `CAP` in all.

use crate::state::{AnvilState, Backend};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::fs;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const CAP: u64 = 4 << 20;
const EVERY: Duration = Duration::from_secs(300);

/// `desktop.log` -> `desktop.old.log`.
pub fn old_name(log: &Path) -> PathBuf {
    let stem = log.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    log.with_file_name(format!("{stem}.old.log"))
}

/// Whether `out` was opened for appending: only then does every program
/// writing to it carry on at its new end once it is emptied (others would
/// write at their old places, leaving it as long as before).
pub fn appends(out: &fs::File) -> bool {
    use std::os::fd::AsRawFd;
    let flags = unsafe { libc::fcntl(out.as_raw_fd(), libc::F_GETFL) };
    flags >= 0 && flags & libc::O_APPEND != 0
}

/// Moves what `log` holds to its `.old.log` and empties it, when it is past
/// `cap` and is still the file `out` writes to (not one put in its place
/// since). Whether it did.
pub fn trim(log: &Path, out: &fs::File, cap: u64) -> std::io::Result<bool> {
    let m = out.metadata()?;
    if m.len() <= cap {
        return Ok(false);
    }
    let l = fs::metadata(log)?;
    if (l.dev(), l.ino()) != (m.dev(), m.ino()) {
        return Ok(false);
    }
    let old = old_name(log);
    fs::copy(log, &old)?;
    out.set_len(0)?;
    let shown = old.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    writeln!(&*out, "transom-compositor: the log passed {} MB; what came before is in {shown}", cap >> 20)?;
    Ok(true)
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Starts trimming `desktop.log` (in `$XDG_RUNTIME_DIR`) when it is what
    /// the compositor's output goes to.
    pub fn start_log_cap(&mut self) {
        let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else { return };
        let log = Path::new(&dir).join("desktop.log");
        let Ok(out) = std::io::stdout().as_fd().try_clone_to_owned().map(fs::File::from) else { return };
        let same = fs::metadata(&log).ok().zip(out.metadata().ok()).is_some_and(|(l, m)| (l.dev(), l.ino()) == (m.dev(), m.ino()));
        if !same {
            return;
        }
        if !appends(&out) {
            tracing::info!("desktop.log isn't opened for appending, so it isn't trimmed");
            return;
        }
        let _ = self.handle.insert_source(Timer::from_duration(EVERY), move |_, _, _| {
            if let Err(e) = trim(&log, &out, CAP) {
                tracing::debug!("trimming desktop.log: {e}");
            }
            TimeoutAction::ToDuration(EVERY)
        });
    }
}

/// A window's title as the log shows it: only at debug level
/// (`RUST_LOG=debug`, or `transom_compositor::titles=debug` for titles
/// alone). A title can say what someone is reading or watching (a browser's
/// is the page's), and logs go into problem reports.
pub fn title(t: impl AsRef<str>) -> String {
    if tracing::enabled!(target: "transom_compositor::titles", tracing::Level::DEBUG) {
        format!("{:?}", t.as_ref())
    } else {
        "(title not logged)".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(path: &Path) -> fs::File {
        fs::OpenOptions::new().create(true).append(true).open(path).unwrap()
    }

    #[test]
    fn trims_past_the_cap_only() {
        let dir = std::env::temp_dir().join(format!("log-cap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let log = dir.join("desktop.log");
        let out = opened(&log);
        assert!(appends(&out));
        // A second writer, as a program the compositor started would be.
        let other = opened(&log);
        (&out).write_all(&[b'a'; 1000]).unwrap();
        assert!(!trim(&log, &out, 2000).unwrap(), "under the cap: left alone");
        (&other).write_all(&[b'b'; 1500]).unwrap();
        assert!(trim(&log, &out, 2000).unwrap(), "past the cap: trimmed");
        assert_eq!(fs::metadata(old_name(&log)).unwrap().len(), 2500, "what it held is in desktop.old.log");
        let after = fs::read_to_string(&log).unwrap();
        assert!(after.starts_with("transom-compositor: the log passed"), "{after}");
        // Both writers carry on at the new end.
        (&other).write_all(b"next\n").unwrap();
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.ends_with("desktop.old.log\nnext\n"), "{text:?}");
        assert_eq!(fs::metadata(&log).unwrap().len() as usize, text.len());
        // A log put in its place since isn't touched.
        fs::rename(&log, dir.join("moved.log")).unwrap();
        fs::write(&log, vec![b'c'; 3000]).unwrap();
        (&out).write_all(&[b'd'; 3000]).unwrap();
        assert!(!trim(&log, &out, 2000).unwrap(), "not the file the output goes to");
        assert_eq!(fs::metadata(&log).unwrap().len(), 3000);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn titles_only_at_debug() {
        let at = |level| tracing::subscriber::with_default(tracing_subscriber::fmt().with_max_level(level).with_writer(std::io::sink).finish(), || title("A page – Jalousie"));
        assert_eq!(at(tracing::Level::INFO), "(title not logged)");
        assert_eq!(at(tracing::Level::DEBUG), "\"A page – Jalousie\"");
        let only = tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::new("info,transom_compositor::titles=debug")).with_writer(std::io::sink).finish();
        assert_eq!(tracing::subscriber::with_default(only, || title("x")), "\"x\"");
    }

    #[test]
    fn old_name_is_beside_it() {
        assert_eq!(old_name(Path::new("/run/user/1000/desktop.log")), Path::new("/run/user/1000/desktop.old.log"));
    }
}

//! Print to PDF's side in the desktop session (docs/hardware.md, Printing).
//! CUPS's transom-pdf backend hands a printed document, as a PDF, to the
//! person who printed it: into their own folder `/run/cups/pdf/<uid>`
//! (made here, theirs alone, with this shell's process number in `.shell`
//! so the backend knows someone is there to ask). For each document this
//! asks where to save it with Transom's Save window (transom-pick), in
//! Documents at first, named after the document; saves it as this person;
//! and answers the backend (`job-N.done`: saved or cancelled). Nothing runs
//! on a timer: the folder is watched (inotify).

use std::ffi::CString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const BASE: &str = "/run/cups/pdf";

/// A file name from a job's title: what a program called the document,
/// with no folders and ".pdf" at the end.
pub fn file_name(title: &str) -> String {
    let t = title.trim();
    // Programs send paths ("/home/x/report.txt"), URLs or "Untitled".
    let t = t.rsplit(['/', '\\']).next().unwrap_or(t).trim();
    let t = t.strip_suffix(".pdf").or_else(|| t.strip_suffix(".PDF")).unwrap_or(t);
    let stem = t.rsplit_once('.').filter(|(s, e)| !s.is_empty() && e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).map_or(t, |(s, _)| s);
    let clean: String = stem.chars().map(|c| if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_start_matches('.').chars().take(100).collect();
    if clean.is_empty() { "Printed document.pdf".into() } else { format!("{clean}.pdf") }
}

/// The person's folder, made fresh, theirs alone, with this shell named.
fn prepare(dir: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(dir);
    let mine = meta.as_ref().is_ok_and(|m| m.is_dir() && std::os::unix::fs::MetadataExt::uid(m) == unsafe { libc::getuid() });
    if meta.is_ok() && !mine {
        return Err(format!("{} isn't this person's folder", dir.display()));
    }
    if meta.is_err() {
        std::fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    // Documents left from a session that ended are dropped.
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    std::fs::write(dir.join(".shell"), format!("{}\n", std::process::id())).map_err(|e| e.to_string())
}

/// One document: ask, save, answer.
fn handle(dir: &Path, job: &str) {
    let pdf = dir.join(format!("{job}.pdf"));
    let title = std::fs::read_to_string(dir.join(format!("{job}.title"))).unwrap_or_default();
    let documents = crate::fsview::home().join("Documents");
    let start = if documents.is_dir() { documents } else { crate::fsview::home() };
    let name = file_name(&title);
    let out = std::process::Command::new("transom-pick")
        .args(["save", "--name", &name, "--start", &start.to_string_lossy(), "--filter", "PDF document|pdf"])
        .stderr(std::process::Stdio::null())
        .output();
    let answer = match out {
        Ok(o) if o.status.success() => {
            let mut chosen = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if chosen.extension().is_none() {
                chosen.set_extension("pdf");
            }
            // Written afresh (not copied), so it gets the person's usual
            // permissions rather than the hand-over file's private ones.
            match std::fs::read(&pdf).and_then(|b| std::fs::write(&chosen, b)) {
                Ok(()) => format!("saved {}", chosen.display()),
                Err(e) => format!("failed {}: {e}", chosen.display()),
            }
        }
        Ok(_) => "cancelled".to_string(),
        Err(e) => format!("failed transom-pick: {e}"),
    };
    let _ = std::fs::remove_file(&pdf);
    let _ = std::fs::write(dir.join(format!("{job}.done")), format!("{answer}\n"));
    if let Some(why) = answer.strip_prefix("failed ") {
        let body = why.to_string();
        let _ = slint::invoke_from_event_loop(move || {
            super::notification(super::notify::Incoming { id: u32::MAX - 41, app: "Printing".into(), summary: "Print to PDF: not saved".into(), body, actions: Vec::new(), timeout: 0 });
        });
    }
}

/// Watches the person's folder for documents, for as long as the shell runs.
pub fn start() {
    let dir = PathBuf::from(BASE).join(unsafe { libc::getuid() }.to_string());
    if !Path::new(BASE).is_dir() {
        return;
    }
    if let Err(e) = prepare(&dir) {
        eprintln!("transom-shell: Print to PDF: {e}");
        return;
    }
    std::thread::spawn(move || {
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        let Ok(c) = CString::new(dir.to_string_lossy().as_bytes()) else { return };
        if fd < 0 || unsafe { libc::inotify_add_watch(fd, c.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO) } < 0 {
            eprintln!("transom-shell: Print to PDF: can't watch {}", dir.display());
            return;
        }
        let mut buf = [0u8; 4096];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return;
            }
            let mut i = 0usize;
            while i + 16 <= n as usize {
                let len = u32::from_ne_bytes(buf[i + 12..i + 16].try_into().unwrap()) as usize;
                let name = String::from_utf8_lossy(&buf[i + 16..i + 16 + len]).trim_end_matches('\0').to_string();
                i += 16 + len;
                // The backend writes job-N.ready last.
                if let Some(job) = name.strip_suffix(".ready").filter(|j| j.starts_with("job-") && j[4..].chars().all(|c| c.is_ascii_digit())) {
                    let (dir, job) = (dir.clone(), job.to_string());
                    // Several documents at once each get their own window.
                    std::thread::spawn(move || handle(&dir, &job));
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn names_from_titles() {
        assert_eq!(file_name("Test page"), "Test page.pdf");
        assert_eq!(file_name("/users/robin/Documents/report.txt"), "report.pdf");
        assert_eq!(file_name("letter.PDF"), "letter.pdf");
        assert_eq!(file_name("Notepad - a:b"), "Notepad - a b.pdf");
        assert_eq!(file_name("  "), "Printed document.pdf");
        assert_eq!(file_name("..hidden"), "hidden.pdf");
        assert_eq!(file_name("version 1.2 notes"), "version 1.2 notes.pdf");
    }
}

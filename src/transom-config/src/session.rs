//! The person's session cgroup, which transom-login makes:
//!
//!   /<group>/<console unit>/session-NAME          the session (delegated to the person)
//!   /<group>/<console unit>/session-NAME/main     the session's own processes (shell, compositor)
//!   /<group>/<console unit>/session-NAME/app-X    each program the desktop starts (X: its name)
//!   /<group>/<console unit>/session-NAME/bottle-X each Windows program's bottle
//!
//! The session's own processes sit in `main` so the session can hand the
//! cpu, memory, io and pids controllers to the cgroups inside it (cgroup v2
//! lets only a cgroup without processes of its own do that): a program can
//! then have limits of its own (Jalousie's memory limit, Game Mode).

use std::path::PathBuf;

/// The leaf for the session's own processes.
pub const MAIN: &str = "main";

/// A process's cgroup path (`/desktop/console@tty1/session-robin/main`), from
/// /proc/PID/cgroup; "self" for this process.
pub fn cgroup_of(pid: &str) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("0::")).map(|p| p.trim().to_string())
}

/// The session part of a cgroup path, up to and including `session-NAME`.
pub fn session_root(cgroup: &str) -> Option<&str> {
    let mut start = 0;
    for part in cgroup.split('/') {
        let end = start + part.len();
        if part.starts_with("session-") {
            return Some(&cgroup[..end]);
        }
        start = end + 1;
    }
    None
}

/// A program's cgroup name: `app-` and its file name, kept to letters,
/// digits, `-`, `_` and `.`.
pub fn app_name(program: &str) -> String {
    let base = program.rsplit('/').next().unwrap_or(program);
    let clean: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' }).take(64).collect();
    format!("app-{}", if clean.is_empty() || clean.starts_with('.') { "program".to_string() } else { clean })
}

/// The folder of a cgroup named `name` inside this process's session (made
/// if needed), or None outside a session (an SSH shell, a service).
pub fn program_dir(name: &str) -> Option<PathBuf> {
    let own = cgroup_of("self")?;
    let session = session_root(&own)?;
    let dir = PathBuf::from(format!("{}{session}/{name}", crate::CGROUP_ROOT));
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Moves this process (and what it starts later) into a cgroup of its own
/// inside the session; whether it moved.
pub fn join_program(name: &str) -> bool {
    match program_dir(name) {
        Some(dir) => std::fs::write(dir.join("cgroup.procs"), "0").is_ok(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_and_names() {
        assert_eq!(session_root("/desktop/console@tty1/session-robin/main"), Some("/desktop/console@tty1/session-robin"));
        assert_eq!(session_root("/desktop/console@tty1/session-robin"), Some("/desktop/console@tty1/session-robin"));
        assert_eq!(session_root("/desktop/console@tty1/session-robin/bottle-Quill"), Some("/desktop/console@tty1/session-robin"));
        assert_eq!(session_root("/system/sshd"), None);
        assert_eq!(app_name("/usr/bin/transom-notepad"), "app-transom-notepad");
        assert_eq!(app_name("we ird/../x y"), "app-x_y");
        assert_eq!(app_name(".."), "app-program");
    }
}

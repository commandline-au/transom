//! Links from Windows programs in bottles (design 5.5, docs/browser.md J8).
//!
//! A program's web link goes to Wine's winebrowser, which runs `xdg-open`;
//! in a bottle that is transom-bottle's, which writes the address to this
//! socket (`$XDG_RUNTIME_DIR/transom-links/socket`, a folder bottles see at
//! the same place). The shell opens it in the web browser, outside the bottle.
//!
//! Only http and https addresses are taken (a bottled program mustn't open
//! files or other programs outside its bottle this way), and only a few in
//! a short time, so a program can't bury the desktop in browser tabs.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// At most this many links in `WINDOW`.
const BURST: usize = 5;
const WINDOW: Duration = Duration::from_secs(10);

pub fn start() {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else { return };
    let path = transom_config::bottle::links_socket(&runtime);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir(dir);
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    // Left by an earlier shell (the compositor starts it again after a
    // fault).
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("transom-shell: links from Windows programs won't open ({}: {e})", path.display());
            return;
        }
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        let mut recent: Vec<Instant> = Vec::new();
        for conn in listener.incoming().flatten() {
            let Some(url) = read_link(conn) else { continue };
            if !transom_config::bottle::link_allowed(&url) {
                eprintln!("transom-shell: a Windows program's link refused (not a web address)");
                continue;
            }
            let now = Instant::now();
            recent.retain(|t| now.duration_since(*t) < WINDOW);
            if recent.len() >= BURST {
                eprintln!("transom-shell: a Windows program's link refused (too many at once)");
                continue;
            }
            recent.push(now);
            if let Err(e) = crate::open::open_url(&url) {
                eprintln!("transom-shell: a Windows program's link didn't open: {e}");
            }
        }
    });
}

/// One line, read with a time limit, from a program of this person's.
fn read_link(conn: UnixStream) -> Option<String> {
    conn.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut line = String::new();
    BufReader::new(conn).take(8200).read_line(&mut line).ok()?;
    Some(line.trim_end_matches(['\n', '\r']).to_string())
}

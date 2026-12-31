//! `transom-screen-reader on|off|toggle` (R14; docs/accessibility.md): the
//! screen reader, Orca, for the person's session. Windows+Ctrl+Enter (the
//! compositor) and Settings' Accessibility page run it; the desktop runs
//! `on` at sign-in when the person's setting says so.
//!
//! Turning it on tells the session's accessibility bus (AT-SPI) that a
//! screen reader is in use (`org.a11y.Status`: `IsEnabled`,
//! `ScreenReaderEnabled`), so programs start describing their windows
//! (Transom's own through transom-ui's AccessKit bridge, GTK and Qt
//! programs, Jalousie), then starts Orca, which speaks through
//! speech-dispatcher and eSpeak NG.

use std::os::unix::process::CommandExt;

/// Orca running for this person.
pub fn running() -> bool {
    let me = unsafe { libc::getuid() };
    let Ok(rd) = std::fs::read_dir("/proc") else { return false };
    rd.flatten().any(|e| {
        let p = e.path();
        let mine = std::fs::metadata(&p).map(|m| std::os::unix::fs::MetadataExt::uid(&m) == me).unwrap_or(false);
        mine && std::fs::read(p.join("cmdline")).is_ok_and(|c| {
            let args: Vec<&[u8]> = c.split(|b| *b == 0).collect();
            // `python3 /usr/bin/orca ...` (Orca is a Python program).
            args.iter().take(2).any(|a| a.ends_with(b"/orca") || *a == b"orca")
        })
    })
}

/// The accessibility bus's status (on: programs describe their windows).
fn set_status(on: bool) {
    let Ok(conn) = zbus::blocking::Connection::session() else { return };
    for prop in ["IsEnabled", "ScreenReaderEnabled"] {
        let _ = conn.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.freedesktop.DBus.Properties"), "Set", &("org.a11y.Status", prop, zbus::zvariant::Value::from(on)));
    }
}

fn start() -> Result<(), String> {
    if running() {
        return Ok(());
    }
    set_status(true);
    let mut c = std::process::Command::new("orca");
    c.arg("--replace").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    // Its own session (it outlives this program and Settings).
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    c.spawn().map_err(|e| format!("the screen reader (Orca) couldn't start: {e}"))?;
    Ok(())
}

fn stop() {
    let me = unsafe { libc::getuid() };
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let p = e.path();
            let Some(pid) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse::<i32>().ok()) else { continue };
            let mine = std::fs::metadata(&p).map(|m| std::os::unix::fs::MetadataExt::uid(&m) == me).unwrap_or(false);
            let orca = std::fs::read(p.join("cmdline")).is_ok_and(|c| c.split(|b| *b == 0).take(2).any(|a| a.ends_with(b"/orca") || a == b"orca"));
            if mine && orca {
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
        }
    }
    set_status(false);
}

pub fn run(args: Vec<String>) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("on") => start(),
        Some("off") => {
            stop();
            Ok(())
        }
        Some("toggle") | None => {
            if running() {
                stop();
                Ok(())
            } else {
                start()
            }
        }
        Some("status") => {
            println!("{}", if running() { "on" } else { "off" });
            Ok(())
        }
        Some(a) => Err(format!("usage: transom-screen-reader on|off|toggle|status ('{a}'?)")),
    }
}

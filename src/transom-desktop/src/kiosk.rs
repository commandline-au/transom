//! The kiosk (R13, docs/accounts.md, Guest and kiosk): in a kiosk session
//! (transom-login starts it with TRANSOM_SHELL=transom-kiosk) this stands
//! in for the desktop shell. It starts the kiosk's one program (an installed
//! app by its ID, or Jalousie on the kiosk's web page) and starts it again
//! whenever it closes. The compositor shows it full screen and takes none of
//! the desktop's keys; Ctrl+Alt+Del asks for an administrator to leave.

use std::time::{Duration, Instant};

/// The program's command line: the app the kiosk names, or Jalousie with
/// its page.
fn command() -> Result<Vec<String>, String> {
    let app = std::env::var("TRANSOM_KIOSK_APP").ok().filter(|a| !a.is_empty());
    let url = std::env::var("TRANSOM_KIOSK_URL").ok().filter(|u| !u.is_empty());
    match (app, url) {
        (Some(id), url) => {
            let apps = crate::shell::apps::load();
            let a = apps.iter().find(|a| a.id.eq_ignore_ascii_case(&id)).ok_or_else(|| format!("the kiosk's app '{id}' isn't installed"))?;
            Ok(crate::shell::apps::command(&a.exec, url.as_deref()))
        }
        (None, Some(u)) => Ok(vec!["jalousie".into(), u]),
        (None, None) => Err("the kiosk names no app or web page".into()),
    }
}

pub fn run(_args: Vec<String>) -> Result<(), String> {
    let mut quick = 0;
    loop {
        let started = Instant::now();
        match command() {
            Ok(argv) if !argv.is_empty() => {
                eprintln!("transom-kiosk: starting {}", argv.join(" "));
                match std::process::Command::new(&argv[0]).args(&argv[1..]).stdin(std::process::Stdio::null()).status() {
                    Ok(s) => eprintln!("transom-kiosk: {} ended ({s}); starting it again", argv[0]),
                    Err(e) => eprintln!("transom-kiosk: {}: {e}", argv[0]),
                }
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("transom-kiosk: {e}");
                let _ = std::process::Command::new("transom-notify").args(["The kiosk can't start", &e]).status();
            }
        }
        // A program that ends at once again and again (missing, broken)
        // isn't started in a tight loop.
        quick = if started.elapsed() < Duration::from_secs(5) { quick + 1 } else { 0 };
        std::thread::sleep(Duration::from_secs(if quick > 3 { 10 } else { 1 }));
    }
}

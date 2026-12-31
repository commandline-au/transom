//! transom-desktop: the desktop shell and the core apps, in one program.
//!
//! Each is started through its own name, a link to this program
//! (`transom-notepad`, `transom-shell` ...), or as `transom-desktop notepad`.
//! Sharing one program means the windows open at the same time share one
//! copy of the code in memory, which matters on a 2 GB computer.

mod explorer;
mod filedialog;
mod installer;
mod kiosk;
mod archive;
mod calc;
mod clock;
mod sonos;
mod speakers;
mod media;
mod screen_reader;
mod vpn_page;
mod fsview;
mod notepad;
mod open;
mod photos;
mod pick;
mod printers_page;
mod wifi_page;
mod scan;
mod scheme_icons;
mod portal;
mod screencast;
mod screenshot;
mod screenshot_window;
mod security;
mod security_page;
mod recovery_page;
mod updates_page;
mod rows;
mod settings;
mod shell;
mod software;
mod taskmgr;
mod terminal;
mod textfile;
mod time;

slint::include_modules!();

const PROGRAMS: &[(&str, fn(Vec<String>) -> Result<(), String>)] = &[("notepad", notepad::run), ("calculator", calc::run), ("clock", clock::run), ("speakers", speakers::run), ("shell", shell::run), ("terminal", terminal::run), ("explorer", explorer::run), ("taskmgr", taskmgr::run), ("software", software::run_app), ("settings", settings::run), ("installer", installer::run), ("pick", pick::run), ("security", security::run), ("photos", photos::run), ("scan", scan::run), ("kiosk", kiosk::run), ("snip", snip_tool), ("media", media::run), ("screen-reader", screen_reader::run)];

/// `transom-snip` (the start menu's Snipping Tool, R13): asks the shell to
/// open the snip bar, as Windows+Shift+S does; no window of its own.
fn snip_tool(_args: Vec<String>) -> Result<(), String> {
    // Give the start menu a moment to close, so it isn't in the picture.
    std::thread::sleep(std::time::Duration::from_millis(400));
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    conn.call_method(Some("org.transom.Shell"), "/org/transom/Shell", Some("org.transom.Shell1"), "Snip", &()).map_err(|e| e.to_string())?;
    Ok(())
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    let argv0 = std::path::Path::new(&args[0]).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // `xdg-open` is `transom-open` under the name other programs know.
    let argv0 = if argv0 == "xdg-open" { "transom-open".to_string() } else { argv0 };
    let name = match argv0.strip_prefix("transom-") {
        Some("desktop") | None => {
            if args.len() < 2 {
                eprintln!("usage: transom-desktop <program> [arguments]\nprograms: {}", PROGRAMS.iter().map(|p| p.0).collect::<Vec<_>>().join(", "));
                std::process::exit(2);
            }
            args.remove(1)
        }
        Some(n) => n.to_string(),
    };
    // Programs that need no window.
    if name == "portal" {
        if let Err(e) = portal::run(args.split_off(1)) {
            eprintln!("transom-portal: {e}");
            std::process::exit(1);
        }
        return;
    }
    // transom-screenshot (docs/screen-sharing.md): saving and the
    // clipboard need no window; the markup window ("edit") does.
    if name == "screenshot" {
        let rest = args.split_off(1);
        if rest.first().map(String::as_str) == Some("edit") {
            if let Err(e) = transom_ui::init("transom-screenshot") {
                eprintln!("transom-screenshot: {e}");
                std::process::exit(1);
            }
        }
        if let Err(e) = screenshot::run(rest) {
            eprintln!("transom-screenshot: {e}");
            std::process::exit(1);
        }
        return;
    }
    // A screen-sharing app for the tests (screencast/probe.rs).
    if name == "screencast-probe" {
        if let Err(e) = screencast::probe::run(args.split_off(1)) {
            eprintln!("screencast-probe: {e}");
            std::process::exit(1);
        }
        return;
    }
    if name == "notify" {
        std::process::exit(match notify_send(&args[1..]) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("transom-notify: {e}");
                1
            }
        });
    }
    // `transom-open FILE`: opens a file or folder with its program, as
    // double-clicking it in File Explorer does (for other programs, such
    // as Jalousie's downloads); an address with the app for its scheme.
    if name == "open" {
        let Some(path) = args.get(1) else {
            eprintln!("usage: transom-open FILE-OR-FOLDER-OR-ADDRESS");
            std::process::exit(2);
        };
        let opened = if open::is_url(path) {
            open::open_url(path)
        } else if std::env::var_os("TRANSOM_BOTTLE").is_some() {
            Err("files aren't opened outside a bottle".to_string())
        } else {
            open::open(std::path::Path::new(path))
        };
        std::process::exit(match opened {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("transom-open: {e}");
                1
            }
        });
    }
    let Some((_, run)) = PROGRAMS.iter().find(|p| p.0 == name) else {
        eprintln!("transom-desktop: no program called '{name}'");
        std::process::exit(2);
    };
    if let Err(e) = transom_ui::init(&format!("transom-{name}")) {
        eprintln!("transom-{name}: {e}");
        std::process::exit(1);
    }
    if let Err(e) = run(args.split_off(1)) {
        eprintln!("transom-{name}: {e}");
        std::process::exit(1);
    }
}

/// `transom-notify SUMMARY [BODY]`: shows a notification (as notify-send
/// does elsewhere), for scripts and tests.
fn notify_send(args: &[String]) -> Result<(), String> {
    // `--app NAME` first: who it is from (Transom's own programs).
    let (app, args) = match args {
        [flag, name, rest @ ..] if flag == "--app" => (name.as_str(), rest),
        _ => ("transom-notify", args),
    };
    let Some(summary) = args.first() else { return Err("usage: transom-notify [--app NAME] SUMMARY [BODY]".into()) };
    let body = args.get(1).cloned().unwrap_or_default();
    let conn = zbus::blocking::Connection::session().map_err(|e| format!("no session bus: {e}"))?;
    let hints: std::collections::HashMap<&str, zbus::zvariant::Value> = std::collections::HashMap::new();
    let reply = conn
        .call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &(app, 0u32, "", summary.as_str(), body.as_str(), Vec::<&str>::new(), hints, -1i32))
        .map_err(|e| e.to_string())?;
    let id: u32 = reply.body().deserialize().map_err(|e| e.to_string())?;
    println!("{id}");
    Ok(())
}

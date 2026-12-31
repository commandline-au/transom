//! Running a Windows program without installing it (a portable program on a
//! drive or a USB stick, the maintainer's Starsworn): it runs where it is, as on
//! Windows, in a light bottle of its own in the person's profile
//! (`AppData\Bottles\Portable\<name>-p<hash>`), made the first time it runs
//! and kept, so its settings last and programs can't see each other's. Each
//! is a layer over one shared base, a fresh Wine prefix made once (about a
//! minute), so a new program's bottle is ready at once. Nothing is copied and
//! no administrator is asked: it is the person's own, as running a program
//! from a USB stick is on Windows. It may use what an installed program may
//! by default (its own folder too, to save beside itself).

use crate::sandbox::{self, Plan, Source, inside};
use crate::{Me, console, drives, environment, me, plan_direct, prefix, windows_path};
use std::fs;
use std::path::{Path, PathBuf};
use crate::trust;
use transom_config::bottle::{self, Permissions, PREFIX};
use transom_trust::Mode;

/// The bottle's name: the program's, and where it is (two copies of a
/// program in different folders are two programs).
pub fn id(file: &Path) -> String {
    bottle::portable_id(file)
}

/// Makes the shared base if it isn't there: a fresh prefix, set up as an
/// installed bottle's is (Wine's files linked, fonts, the WebView2 runtime),
/// made beside it and moved into place only once complete.
fn ensure_base(me: &Me) -> Result<PathBuf, String> {
    let base = bottle::portable_base(&me.home);
    if bottle::portable_ready(&me.home) {
        return Ok(base);
    }
    let dir = bottle::portable_dir(&me.home);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // One maker at a time: two programs started together both found no base,
    // and each removed the other's half-made one.
    let lock = fs::File::create(dir.join(".base.lock")).map_err(|e| e.to_string())?;
    unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX) };
    if bottle::portable_ready(&me.home) {
        return Ok(base);
    }
    println!("Preparing to run Windows programs without installing them (once, about a minute) ...");
    let new = dir.join(".base-new");
    let _ = fs::remove_dir_all(&new);
    fs::create_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
    let log = dir.join(".base.log");
    let perms = Permissions { folders: Vec::new(), drives: false, network: false, controllers: false, webcam: false };
    let mut plan = plan_direct("Portable", &new, me, perms, Vec::new(), vec!["/usr/bin/wine".into(), "wineboot".into(), "-i".into()], inside("Portable"), log.clone());
    // No Wine Gecko (design 5.1), as for installed bottles.
    for (k, v) in plan.env.iter_mut() {
        if k == "WINEDLLOVERRIDES" {
            *v = format!("{v};mshtml=");
        }
    }
    sandbox::run(&plan)?;
    sandbox::wait_ended(&plan);
    if !prefix::prefix(&new).join("drive_c").is_dir() {
        let _ = fs::remove_dir_all(&new);
        return Err(format!("Wine couldn't make the base; see {}", log.display()));
    }
    prefix::finish_new(&new, "Portable")?;
    let _ = fs::remove_dir_all(prefix::prefix(&new).join("cache"));
    let _ = fs::remove_dir_all(&base);
    fs::rename(&new, &base).map_err(|e| format!("{}: {e}", base.display()))?;
    Ok(base)
}

/// Brings the shared base up to date for this Wine build, if it isn't (a
/// base made before an update of Wine): started once on its own, as it
/// was made, and Wine's start-up refreshes it (refresh.rs). Done before a
/// new program's layer is first used, so new programs start on a current
/// base; programs that have run already have their own registry in their
/// layers, and their bottles are refreshed as they start.
fn refresh_base(me: &Me, base: &Path) -> Result<(), String> {
    let current = crate::refresh::identity();
    if crate::refresh::read_stamp(&prefix::prefix(base)).as_deref() == Some(current.as_str()) || std::env::var_os("TRANSOM_BOTTLE_NO_REFRESH").is_some() {
        return Ok(());
    }
    let dir = bottle::portable_dir(&me.home);
    let lock = fs::File::create(dir.join(".base.lock")).map_err(|e| e.to_string())?;
    unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX) };
    if crate::refresh::read_stamp(&prefix::prefix(base)).as_deref() == Some(current.as_str()) {
        return Ok(());
    }
    let perms = Permissions { folders: Vec::new(), drives: false, network: false, controllers: false, webcam: false };
    let plan = plan_direct("Portable", base, me, perms, Vec::new(), Vec::new(), inside("Portable"), dir.join(".base.log"));
    sandbox::refresh(&plan)?;
    let _ = fs::remove_dir_all(prefix::prefix(base).join("cache"));
    Ok(())
}

/// Where the program is, as its bottle sees it: through your folders or a
/// drive's letter when it is in one; otherwise its folder becomes a drive
/// of its own (the first free letter from P:), as an installer's does.
fn place(id: &str, file: &Path, me: &Me, drives: &mut Vec<(char, PathBuf)>, trial_copy: Option<&Path>) -> Result<String, String> {
    // In trial mode the person's folders and drives aren't there: the
    // program's own folder is always a drive of its own.
    if trial_copy.is_none() {
        if let Ok(win) = windows_path(id, file, me) {
            let letter = win.chars().next().unwrap_or('C');
            if letter == 'C' || drives.iter().any(|(l, _)| *l == letter) {
                return Ok(win);
            }
        }
    }
    let mut folder = file.parent().ok_or("the program has no folder")?.to_path_buf();
    // In trial mode, a program lying loose in Downloads (or another wide
    // folder) gets a folder of its own with only itself in it, in its
    // bottle: what it saves beside itself stays there.
    if let Some(own) = trial_copy.filter(|_| crate::install::broad_folder(&folder, me)) {
        std::fs::create_dir_all(own).map_err(|e| format!("{}: {e}", own.display()))?;
        let copy = own.join(file.file_name().unwrap_or_default());
        let same = std::fs::metadata(&copy).ok().zip(std::fs::metadata(file).ok()).is_some_and(|(a, b)| a.len() == b.len() && a.modified().ok() == b.modified().ok());
        if !same {
            let _ = std::fs::remove_file(&copy);
            if std::fs::hard_link(file, &copy).is_err() {
                std::fs::copy(file, &copy).map_err(|e| format!("{}: {e}", file.display()))?;
                if let Ok(t) = std::fs::metadata(file).and_then(|m| m.modified()) {
                    let _ = std::fs::File::options().write(true).open(&copy).and_then(|f| f.set_modified(t));
                }
            }
        }
        folder = own.to_path_buf();
    }
    // Its folder becomes writable to it: never the home folder itself, the
    // settings in it or a system folder, which would open every other
    // bottle and the person's keys to it.
    if crate::install::broad_folder(&folder, me) {
        return Err(format!(
            "{} is in {}, which a program can't be given as its own folder: move it into a folder of its own (for example Documents\\Programs\\{}) and run it there",
            file.display(),
            folder.display(),
            file.file_stem().unwrap_or_default().to_string_lossy()
        ));
    }
    let letter = ('P'..='Z').find(|l| !drives.iter().any(|(d, _)| d == l)).ok_or("no drive letter is free for the program's folder")?;
    drives.push((letter, folder));
    Ok(format!("{letter}:\\{}", file.file_name().unwrap_or_default().to_string_lossy()))
}

/// An argument as cmd reads it: quoted when it has spaces.
fn quote(a: &str) -> String {
    if a.is_empty() || a.contains([' ', '\t', '&', '(', ')', '^', '|', '<', '>']) { format!("\"{a}\"") } else { a.to_string() }
}

/// `transom-bottle portable-prepare FILE [ARGUMENTS ...]`: run in a Terminal
/// window the first time (File Explorer's double-click), it makes the shared
/// base there, where its progress shows, then starts the program on its own
/// and ends. The program ran inside the Terminal before, and closing that
/// window (it closes when the command ends) hung it up: Starsworn's first
/// start showed nothing on the Dell M4700, the second worked.
pub fn prepare_then_start(file: &Path, args: &[&str]) -> Result<i32, String> {
    use std::os::unix::process::CommandExt;
    let me = me()?;
    ensure_base(&me)?;
    println!("Starting {} ...", file.file_name().unwrap_or_default().to_string_lossy());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(exe);
    c.arg("portable").arg(file).args(args);
    // What it says while starting is kept, to show here if it can't start.
    let said = bottle::portable_dir(&me.home).join(".start.log");
    let err = fs::File::create(&said).map_err(|e| format!("{}: {e}", said.display()))?;
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(err).env_remove("TRANSOM_BOTTLE_PAUSE").env("TRANSOM_BOTTLE_QUIET", "1");
    // A session of its own: no terminal to hang it up.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(|e| format!("starting the program: {e}"))?;
    // A program that can't start fails at once: said here, in the window.
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Ok(Some(st)) = child.try_wait() {
            if !st.success() {
                let text = fs::read_to_string(&said).unwrap_or_default();
                let why = text.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("it stopped at once").trim_start_matches("transom-bottle: ").to_string();
                return Err(why);
            }
            break;
        }
    }
    Ok(0)
}

/// `transom-bottle portable FILE [ARGUMENTS ...]`.
pub fn run(file: &Path, args: &[&str]) -> Result<i32, String> {
    let me = me()?;
    let file = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if !file.is_file() || !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Err(format!("{} isn't a Windows program (.exe)", file.display()));
    }
    let id = id(&file);
    let layer = bottle::portable_dir(&me.home).join(&id);
    fs::create_dir_all(&layer).map_err(|e| format!("{}: {e}", layer.display()))?;
    // The first-run check (docs/security.md): before anything is made for it.
    let sec = transom_config::security();
    let state_file = trust::portable_state(&layer);
    let mut state = trust::read_state(&state_file);
    let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let trial = if sec.check_programs {
        let trusted = state.trusted;
        let d = trust::decide(&file, &mut state, trusted, &sec)?;
        // What it is, for a person looking in the folder (and Transom later).
        trust::write_state(&state_file, &state, &format!("; A Windows program run without installing it (docs/bottles.md).\n[portable]\nexe = {}\n\n", file.display()));
        if d.mode == Mode::Refused {
            return Err(trust::refusal(&file, &d.sha256));
        }
        trust::announce(&name, &d, "right-click it in File Explorer, Trust this program");
        d.mode == Mode::Trial
    } else {
        let _ = fs::write(&state_file, format!("; A Windows program run without installing it (docs/bottles.md).\n[portable]\nexe = {}\n", file.display()));
        false
    };
    let base = ensure_base(&me)?;
    if !crate::refresh::layer_has_own_files(&prefix::prefix(&layer.join("upper"))) {
        refresh_base(&me, &base)?;
    }
    for sub in ["upper", "work"] {
        fs::create_dir_all(layer.join(sub)).map_err(|e| format!("{}: {e}", layer.join(sub).display()))?;
    }
    let _ = fs::create_dir_all(layer.join("upper").join(PREFIX));
    let permissions = if trial { Permissions::trial(sec.trial_network) } else { Permissions::default() };
    for f in bottle::Folder::STANDARD {
        if permissions.folders.contains(&f) {
            let _ = fs::create_dir_all(me.home.join(f.dir()));
        }
    }
    let mut drives = if permissions.drives { drives() } else { Vec::new() };
    let before = drives.len();
    let own_copy = layer.join("program");
    let win = place(&id, &file, &me, &mut drives, trial.then_some(own_copy.as_path()))?;
    // Its folder made a drive of its own: shown in the sandbox where it is,
    // and the program starts there (Wine names it by its letter).
    let own: Option<PathBuf> = (drives.len() > before).then(|| drives.last().map(|d| d.1.clone())).flatten();
    let folder_win = win.rsplit_once('\\').map(|(d, _)| if d.len() == 2 { format!("{d}\\") } else { d.to_string() }).unwrap_or_default();
    let cwd = own.clone().unwrap_or_else(|| prefix::to_unix(&id, &folder_win));
    // In your folders (C:\users\User\Documents ...: links out of the
    // bottle's C:), the folder is set as Windows names it, by cmd's cd: from
    // the link's Linux path Wine named it \\?\unix\users\...
    let argv = if folder_win.starts_with("C:\\users\\") {
        let mut line = format!("cd /d {} && {}", quote(&folder_win), quote(&win));
        for a in args {
            line.push(' ');
            line.push_str(&quote(a));
        }
        vec!["/usr/bin/wine".to_string(), "cmd".into(), "/c".into(), line]
    } else {
        let mut v = vec!["/usr/bin/wine".to_string(), win];
        v.extend(args.iter().map(|s| s.to_string()));
        v
    };
    let plan = Plan {
        id: id.clone(),
        uid: me.uid,
        gid: me.gid,
        home: me.home.clone(),
        game: false,
        source: Source::Layered { lower: base, layer: layer.clone() },
        permissions,
        read_only: Vec::new(),
        writable: own.into_iter().collect(),
        drives,
        env: environment(&id, &me, None),
        cwd,
        argv,
        log: layer.join("run.log"),
        console: console(),
        scratch_folders: false,
    };
    sandbox::run(&plan)
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids() {
        let a = super::id(std::path::Path::new("/volumes/D/Games/Starsworn/Starsworn.exe"));
        assert!(a.starts_with("Starsworn-p") && a.len() == "Starsworn-p".len() + 8, "{a}");
        assert_ne!(a, super::id(std::path::Path::new("/volumes/E/Starsworn/Starsworn.exe")));
        assert_eq!(a, super::id(std::path::Path::new("/volumes/D/Games/Starsworn/Starsworn.exe")));
    }
}

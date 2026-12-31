//! transom-bottle: Windows programs, each in its own sandboxed bottle
//! (design 5.1, docs/bottles.md).

mod icon;
mod install;
mod lnk;
mod portable;
mod prefix;
mod refresh;
mod sandbox;
mod sys;
mod theme;
mod trust;

use sandbox::{Plan, Source};
use std::path::{Path, PathBuf};
use transom_config::bottle::{self, App, Direct3d, Gpu, Permissions};

const USAGE: &str = "\
usage: transom-bottle <command>

  list                        the programs installed in bottles
  run NAME [ARGUMENTS ...]    starts a program (NAME is its folder in C:\\Programs)
  run NAME --exe C:\\PATH.exe [ARGUMENTS ...]
                              starts another program in the same bottle
  open FILE [ARGUMENTS ...]   opens a Windows program: one in a bottle starts;
                              an installer installs; any other runs where it
                              is, without installing (as portable)
  portable FILE [ARGUMENTS ...]
                              runs a program where it is, without installing
                              it, in a light bottle of your own (no
                              administrator needed)
  install FILE|FOLDER [--name NAME]
                              installs a program for everyone (an
                              administrator approves): runs an installer, or
                              copies a folder of a program that needs none
  verb FILE [VERB]            opens a file with the action a program registered
                              for its type (VERB: open, edit ...; the default first)
  open-with NAME FILE         opens a file with a bottle's program
  trust FILE|NAME             trusts a program in trial mode (docs/security.md):
                              yours, run without installing (no administrator
                              needed), or an installed one (an administrator)
  check FILE                  what the first-run check says about a program
  info NAME                   its settings and where your layer is
  reset NAME                  forgets your changes to a program (your layer)
  remove NAME                 uninstalls a program for everyone (administrator)

Programs see only the folders, drives and devices their app.ini allows.";

fn main() {
    // Inside a bottle as its `xdg-open` (Wine's winebrowser runs it for a
    // program's web links): the address goes to the desktop shell.
    let argv0 = std::env::args().next().unwrap_or_default();
    let as_xdg_open = Path::new(&argv0).file_name().is_some_and(|n| n == "xdg-open");
    if as_xdg_open || std::env::args().nth(1).as_deref() == Some("link") {
        sys::handle_inherited_filter();
    }
    if as_xdg_open {
        std::process::exit(send_link(std::env::args().nth(1).as_deref()));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match dispatch(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("transom-bottle: {e}");
            // Started from File Explorer without a window to show it (a
            // double-click): a notification says why nothing opened.
            let unseen = unsafe { libc::isatty(2) } == 0 && std::env::var_os("TRANSOM_BOTTLE_PAUSE").is_none() && std::env::var_os("TRANSOM_BOTTLE_QUIET").is_none();
            if unseen && matches!(args.first().map(String::as_str), Some("portable" | "open" | "run" | "verb")) {
                let _ = std::process::Command::new("transom-notify").args(["Couldn't start the program", &e]).status();
            }
            1
        }
    };
    // Started by File Explorer in a Terminal window: keep a failure on screen.
    if code != 0 && std::env::var_os("TRANSOM_BOTTLE_PAUSE").is_some() {
        eprintln!("\nPress Enter to close this window.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    std::process::exit(code);
}

/// What a limited account is told when a program isn't installed (R13).
const NOT_INSTALLED: &str = "This program isn't installed, and your account runs only installed programs. Ask an administrator to install it (File Explorer: right-click it, Install...).";

fn dispatch(args: &[String]) -> Result<i32, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    // Installed programs only (R13): a limited account runs no program
    // where it lies.
    if matches!(a.first(), Some(&("portable" | "portable-prepare"))) && transom_config::accounts::installed_only(unsafe { libc::getuid() }) {
        transom_config::accounts::note_refusal(&format!("running {} where it is (not installed)", a.get(1).unwrap_or(&"")));
        return Err(NOT_INSTALLED.into());
    }
    match a.as_slice() {
        ["list"] => list(),
        // Inside a bottle (its `xdg-open`, which winebrowser runs for a
        // program's web links): the address goes to the desktop shell.
        ["link", url] => Ok(send_link(Some(url))),
        ["run", id, "--exe", exe, rest @ ..] => run(id, Some(exe), rest),
        // A file with a program's registered verb (double-click: the first).
        ["verb", file] => verb(Path::new(file), None),
        ["verb", file, key] => verb(Path::new(file), Some(key)),
        // A file with a bottle's program (File Explorer's Open with).
        ["open-with", id, file] => {
            let win = windows_path(id, Path::new(file), &me()?)?;
            run(id, None, &[win.as_str()])
        }
        ["run", id, rest @ ..] => run(id, None, rest),
        ["open", file, rest @ ..] => open(Path::new(file), rest),
        ["portable", file, rest @ ..] => portable::run(Path::new(file), rest),
        ["portable-prepare", file, rest @ ..] => portable::prepare_then_start(Path::new(file), rest),
        ["install", file, "--name", name] => install::install(Path::new(file), Some(name)).map(|_| 0),
        ["install", file] => install::install(Path::new(file), None).map(|_| 0),
        ["info", id] => info(id),
        ["trust", what] => trust_program(what),
        ["check", file] => check_file(Path::new(file)),
        ["reset", id] => reset(id),
        ["remove", id] => remove(id),
        [] | ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(0)
        }
        _ => Err(format!("unknown command\n{USAGE}")),
    }
}

/// `transom-bottle link URL` (the bottle's `xdg-open`): hands a web address to the desktop shell,
/// which opens it in the web browser outside the bottle (the shell's
/// `links.rs`). Anything but a web address is refused here as there.
fn send_link(url: Option<&str>) -> i32 {
    use std::io::Write;
    let Some(url) = url else {
        eprintln!("usage: transom-bottle link URL");
        return 2;
    };
    if !bottle::link_allowed(url) {
        eprintln!("xdg-open: only web addresses open outside the bottle ({url})");
        return 3;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    let sent = std::os::unix::net::UnixStream::connect(bottle::links_socket(&runtime)).and_then(|mut s| s.write_all(format!("{url}\n").as_bytes()));
    match sent {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("xdg-open: the desktop isn't taking links: {e}");
            4
        }
    }
}

/// Who is running this: name, uid, gid, home.
pub struct Me {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: PathBuf,
}

pub fn me() -> Result<Me, String> {
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    if uid == 0 {
        return Err("bottles are run by a person's own account, not root".into());
    }
    let name = transom_config::user_name(uid);
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.starts_with("/users")).unwrap_or_else(|| Path::new("/users").join(&name));
    Ok(Me { name, uid, gid, home })
}

fn list() -> Result<i32, String> {
    let all = bottle::list();
    if all.is_empty() {
        println!("No programs are installed in bottles. 'transom-bottle install FILE' installs one.");
    }
    for a in all {
        match a {
            Ok(app) => println!("{:<24} {}", app.id, app.name),
            Err((id, e)) => println!("{id:<24} (app.ini can't be read: {e})"),
        }
    }
    Ok(0)
}

/// Whether DXVK can be used: a GPU with a Vulkan driver, or a virtual or
/// missing GPU (Mesa's software Vulkan). Radeon cards before GCN (radeon)
/// and NVIDIA cards on nouveau use Wine's own Direct3D (OpenGL).
fn vulkan_gpu(gpu: Gpu) -> bool {
    let gpus = transom_config::gpu::list();
    let chosen = match gpu {
        Gpu::Discrete => transom_config::gpu::discrete(&gpus),
        _ => gpus.iter().find(|g| g.boot_vga).or(gpus.first()),
    };
    match chosen {
        None => true,
        Some(g) => !matches!(g.driver.as_str(), "radeon" | "nouveau"),
    }
}

/// The environment a program in a bottle runs with.
fn environment(id: &str, me: &Me, app: Option<&App>) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    let mut set = |k: &str, v: String| env.push((k.to_string(), v));
    set("HOME", me.home.to_string_lossy().into_owned());
    set("USER", prefix::USER.into());
    set("LOGNAME", prefix::USER.into());
    // Transom's `xdg-open` for bottles first (winebrowser runs it).
    set("PATH", format!("{}:/usr/bin", bottle::BIN));
    // Which bottle this is (Transom's own programs, run inside it, hand web
    // addresses to the desktop rather than opening apps in the bottle).
    set("TRANSOM_BOTTLE", id.to_string());
    // With the GPU choice of `transom run-on` (the start menu's "Open on the
    // discrete GPU").
    for k in ["LANG", "LC_ALL", "TZ", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "XCURSOR_THEME", "XCURSOR_SIZE", "DRI_PRIME", "MESA_VK_DEVICE_SELECT", "__NV_PRIME_RENDER_OFFLOAD", "__GLX_VENDOR_LIBRARY_NAME", "__VK_LAYER_NV_optimus"] {
        if let Ok(v) = std::env::var(k) {
            set(k, v);
        }
    }
    let bottle = sandbox::inside(id);
    set("WINEPREFIX", prefix::prefix(&bottle).to_string_lossy().into_owned());
    // Quiet, unless the caller asks for Wine's, DXVK's or VKD3D's messages.
    for (k, quiet) in [("WINEDEBUG", "-all"), ("DXVK_LOG_LEVEL", "none"), ("VKD3D_DEBUG", "none"), ("VKD3D_SHADER_DEBUG", "none")] {
        set(k, std::env::var(k).unwrap_or_else(|_| quiet.into()));
    }
    // The WebView2-compatible runtime's own messages, only when asked for.
    if let Ok(v) = std::env::var("JALOUSIE_WEBVIEW_DEBUG") {
        set("JALOUSIE_WEBVIEW_DEBUG", v);
    }
    // 32-bit games get the whole 4 GB, as Proton gives them.
    set("WINE_LARGE_ADDRESS_AWARE", "1".into());
    // .NET programs sort and format text with Windows' own NLS functions:
    // Wine's icu.dll only forwards to ICU's Windows DLLs, which aren't there.
    set("DOTNET_SYSTEM_GLOBALIZATION_USENLS", "1".into());
    // Shader caches in the person's layer, so they last.
    set("XDG_CACHE_HOME", prefix::prefix(&bottle).join("cache").to_string_lossy().into_owned());
    let (d3d, gpu) = app.map_or((Direct3d::Auto, Gpu::Auto), |a| (a.direct3d, a.gpu));
    let dxvk = match d3d {
        Direct3d::Dxvk => true,
        Direct3d::Wine => false,
        Direct3d::Auto => vulkan_gpu(gpu),
    };
    // No menu entries or file associations on the Linux side: Transom keeps
    // its own (from app.ini). No USB or Bluetooth drivers either: a bottle has
    // no USB devices (/dev/bus/usb) or system bus to use, and wineusb's look
    // through every USB device woke each sleeping one (5.5 s of every start
    // on the Dell M4700).
    set("WINEDLLOVERRIDES", format!("{};winemenubuilder.exe=d;wineusb.sys=d;winebth.sys=d", prefix::d3d_overrides(dxvk)));
    // Game controllers through hidraw and evdev (what the bottle is given),
    // not SDL's libusb route: it read every USB device the same way, and
    // Wine's controller driver waited for it (14 s of every start on the
    // Dell M4700).
    set("SDL_HIDAPI_LIBUSB", "0".into());
    if gpu == Gpu::Discrete {
        let gpus = transom_config::gpu::list();
        if let Some(g) = transom_config::gpu::discrete(&gpus) {
            for (k, v) in g.offload_env() {
                set(&k, v);
            }
        }
    }
    env
}

fn drives() -> Vec<(char, PathBuf)> {
    transom_config::drives::list().into_iter().filter_map(|d| Some((d.letter, d.path?))).filter(|(l, _)| *l != 'C').collect()
}

/// A plan for running `argv` in an installed bottle.
pub fn plan(app: &App, me: &Me, argv: Vec<String>, cwd: PathBuf) -> Result<Plan, String> {
    let layer = bottle::layer(&me.home, &app.id);
    for sub in ["upper", "work"] {
        std::fs::create_dir_all(layer.join(sub)).map_err(|e| format!("{}: {e}", layer.join(sub).display()))?;
    }
    // Wine refuses a prefix someone else owns: the layer's own folder is the
    // person's, so the prefix is too (the overlay shows everything as theirs).
    let _ = std::fs::create_dir_all(layer.join("upper").join(bottle::PREFIX));
    for f in transom_config::bottle::Folder::STANDARD {
        if app.permissions.folders.contains(&f) {
            let _ = std::fs::create_dir_all(me.home.join(f.dir()));
        }
    }
    Ok(Plan {
        id: app.id.clone(),
        uid: me.uid,
        gid: me.gid,
        home: me.home.clone(),
        game: app.game,
        source: Source::Layered { lower: bottle::dir(&app.id), layer: layer.clone() },
        permissions: app.permissions.clone(),
        read_only: Vec::new(),
        writable: Vec::new(),
        drives: if app.permissions.drives { drives() } else { Vec::new() },
        env: environment(&app.id, me, Some(app)),
        cwd,
        argv,
        log: layer.join("run.log"),
        console: console(),
        scratch_folders: false,
    })
}

/// A plan for a bottle being installed: its folder used directly.
pub fn plan_direct(id: &str, folder: &Path, me: &Me, permissions: Permissions, read_only: Vec<PathBuf>, argv: Vec<String>, cwd: PathBuf, log: PathBuf) -> Plan {
    Plan {
        id: id.to_string(),
        uid: me.uid,
        gid: me.gid,
        home: me.home.clone(),
        game: false,
        source: Source::Direct(folder.to_path_buf()),
        drives: if permissions.drives { drives() } else { Vec::new() },
        permissions,
        read_only,
        writable: Vec::new(),
        env: environment(id, me, None),
        cwd,
        argv,
        log,
        console: console(),
        scratch_folders: false,
    }
}

/// Whether this was started from a terminal (the program's output then goes
/// where this one's does, a pipe included); the start menu gives it none.
/// Whether the program's output goes where ours does: yes, unless that is
/// nowhere (/dev/null) or the desktop's own log (started from the start
/// menu or File Explorer); then it goes to the bottle's run.log.
fn console() -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    let desktop = std::env::var_os("XDG_RUNTIME_DIR").and_then(|r| id(&Path::new(&r).join("desktop.log")));
    let null = id(Path::new("/dev/null"));
    [1, 2].into_iter().any(|fd| {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } != 0 {
            return false;
        }
        let this = Some((st.st_dev, st.st_ino));
        this != desktop && this != null
    })
}

fn load(id: &str) -> Result<App, String> {
    if !bottle::valid_id(id) {
        return Err(format!("'{id}' isn't a program's folder name"));
    }
    App::load(id).map_err(|e| if bottle::dir(id).is_dir() { e.to_string() } else { format!("no program called '{id}' is installed ('transom-bottle list' shows them)") })
}

fn run(id: &str, exe: Option<&str>, args: &[&str]) -> Result<i32, String> {
    let app = load(id)?;
    let me = me()?;
    let exe = exe.map(str::to_string).unwrap_or_else(|| app.exe.clone());
    if !bottle::is_windows_path(&exe) {
        return Err(format!("'{exe}' isn't a Windows path (C:\\...)"));
    }
    let mut argv = vec!["/usr/bin/wine".to_string(), exe.clone()];
    if args.is_empty() && !app.arguments.is_empty() && exe == app.exe {
        argv.extend(app.arguments.split_whitespace().map(String::from));
    }
    argv.extend(args.iter().map(|s| s.to_string()));
    let cwd = match &app.folder {
        Some(f) => prefix::to_unix(id, f),
        None => prefix::to_unix(id, &exe).parent().map(Path::to_path_buf).unwrap_or_else(|| sandbox::inside(id)),
    };
    // Upscaling (app.ini's upscale): inside gamescope.
    let argv = app.with_upscale(argv);
    let mut app = app;
    app.permissions = permissions_now(&app, &me, &exe)?;
    let plan = plan(&app, &me, argv, cwd)?;
    // A game: Game Mode while it runs (the connection to transom-authd is
    // held until this returns). Its bottle's cgroup is the one boosted, so
    // this process joins it first.
    let _game = app.game.then(|| {
        transom_config::session::join_program(&format!("bottle-{id}"));
        game_mode(&app.name)
    });
    sandbox::run(&plan)
}

/// What an installed program may use this time (docs/security.md): its
/// app.ini's permissions, or trial mode's when it is in trial mode, or when
/// its program file in this person's layer has changed (it updated itself)
/// and is no longer validly signed. A known harmful file isn't run.
fn permissions_now(app: &App, me: &Me, exe: &str) -> Result<Permissions, String> {
    use transom_config::bottle::TrustMode;
    let sec = transom_config::security();
    if !sec.check_programs {
        return Ok(app.permissions.clone());
    }
    let mut trial = app.trust.mode == TrustMode::Trial;
    let layer = bottle::layer(&me.home, &app.id);
    if let Ok(rel) = prefix::to_unix(&app.id, exe).strip_prefix(sandbox::inside(&app.id)) {
        let changed = layer.join("upper").join(rel);
        if changed.is_file() {
            let state_file = layer.join("check.ini");
            let mut state = trust::read_state(&state_file);
            let d = trust::decide(&changed, &mut state, app.trust.mode == TrustMode::Trusted, &sec)?;
            trust::write_state(&state_file, &state, "; The first-run check of this program as your layer has it (docs/security.md).\n\n");
            if d.mode == transom_trust::Mode::Refused {
                return Err(trust::refusal(&changed, &d.sha256));
            }
            if app.trust.mode == TrustMode::Normal && d.mode == transom_trust::Mode::Trial {
                trial = true;
                trust::announce(&app.name, &d, &format!("an administrator: transom-bottle trust '{}'", app.id));
            }
        }
    }
    // A limited account runs no program in trial mode (R13): an
    // administrator trusts it first.
    if trial && transom_config::accounts::installed_only(me.uid) {
        transom_config::accounts::note_refusal(&format!("{} is in trial mode", app.name));
        return Err(format!("{} hasn't been trusted on this computer yet, and your account runs only trusted programs. Ask an administrator to trust it (transom-bottle trust '{}').", app.name, app.id));
    }
    Ok(if trial { Permissions::trial(sec.trial_network) } else { app.permissions.clone() })
}

/// `transom-bottle trust FILE|NAME`: an installed program (an
/// administrator's change to its app.ini), or a program of yours run
/// without installing (its portable.ini).
fn trust_program(what: &str) -> Result<i32, String> {
    let installed = |id: &str| -> Result<i32, String> {
        let st = std::process::Command::new("/usr/bin/transom").args(["admin", "bottle", "set", id, "trust", "mode", "trusted"]).status().map_err(|e| e.to_string())?;
        Ok(st.code().unwrap_or(1))
    };
    if bottle::valid_id(what) && bottle::dir(what).join(bottle::APP_INI).is_file() {
        return installed(what);
    }
    let file = std::fs::canonicalize(what).map_err(|e| format!("{what}: {e} (give a program's file, or an installed program's name)"))?;
    if let Some(id) = bottle::owning(&file) {
        return installed(&id);
    }
    let me = me()?;
    let layer = bottle::portable_dir(&me.home).join(portable::id(&file));
    std::fs::create_dir_all(&layer).map_err(|e| format!("{}: {e}", layer.display()))?;
    let state_file = trust::portable_state(&layer);
    let mut state = trust::read_state(&state_file);
    state.trusted = true;
    trust::write_state(&state_file, &state, &format!("; A Windows program run without installing it (docs/bottles.md).\n[portable]\nexe = {}\n\n", file.display()));
    println!("You trust {} now: it runs with your folders, other drives and the network from its next start (if it's running, once its windows are closed).", file.file_name().unwrap_or_default().to_string_lossy());
    Ok(0)
}

/// `transom-bottle check FILE`: the first-run check's verdict.
fn check_file(file: &Path) -> Result<i32, String> {
    let sec = transom_config::security();
    let c = transom_trust::check_program(file, &trust::store(&sec), Path::new(transom_trust::lists::DIR), Path::new(transom_trust::lists::ALLOWED))?;
    let mode = trust::policy(&sec).mode(&c);
    println!("{}: {}", file.display(), c.describe());
    println!("  SHA-256  {}", c.sha256_hex());
    if c.known_bad {
        println!("  on the list of known harmful programs{}", if c.allowed { " (an administrator allowed it)" } else { "" });
    }
    if let transom_trust::Signature::Valid(s) = &c.signature {
        println!("  chain    {}", s.chain.join(" > "));
    }
    println!("  runs     {}", match mode {
        transom_trust::Mode::Normal => "normally",
        transom_trust::Mode::Trial => "in trial mode (only its own folder)",
        transom_trust::Mode::Refused => "not at all (known harmful)",
    });
    Ok(0)
}

/// Asks transom-authd for Game Mode; it lasts while the returned
/// connection stays open.
fn game_mode(name: &str) -> Option<std::os::unix::net::UnixStream> {
    use transom_config::proto;
    let conn = std::os::unix::net::UnixStream::connect(proto::SOCKET).ok()?;
    proto::send(&conn, &["gamemode", name]).ok()?;
    let mut r = std::io::BufReader::new(conn.try_clone().ok()?);
    match proto::recv(&mut r).ok()?? {
        a if a.first().map(String::as_str) == Some("ok") => Some(conn),
        a => {
            eprintln!("transom-bottle: no Game Mode: {}", a.get(1).cloned().unwrap_or_default());
            None
        }
    }
}

/// What Explorer does with a Windows program: run it in its bottle, or
/// install it into one first.
fn open(file: &Path, args: &[&str]) -> Result<i32, String> {
    let file = std::fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if let Some(id) = bottle::owning(&file) {
        let rel = file.strip_prefix(bottle::dir(&id)).map_err(|e| e.to_string())?;
        let win = format!("C:\\Programs\\{id}\\{}", rel.to_string_lossy().replace('/', "\\"));
        return run(&id, Some(&win), args);
    }
    // An installer installs (for everyone; an administrator approves); any
    // other program runs where it is (until the fifth update it was always
    // installed: copied into C:\Programs).
    if file.is_dir() || bottle::is_installer(&file) {
        let id = install::install(&file, None)?;
        return run(&id, None, args);
    }
    portable::run(&file, args)
}

/// A file as the bottle sees it: in its own folder (`C:\Programs\ID`),
/// the person's folders (`C:\users\User\Documents` ...) or a drive
/// (`E:\`). Elsewhere it can't be reached from the bottle.
fn windows_path(id: &str, file: &Path, me: &Me) -> Result<String, String> {
    let file = std::fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let win = |prefix: String, rest: &Path| {
        let r = rest.to_string_lossy().replace('/', "\\");
        if r.is_empty() { prefix } else { format!("{prefix}\\{r}") }
    };
    if let Ok(rest) = file.strip_prefix(bottle::dir(id)) {
        return Ok(win(format!("C:\\Programs\\{id}"), rest));
    }
    for f in bottle::Folder::STANDARD {
        if let Ok(rest) = file.strip_prefix(me.home.join(f.dir())) {
            return Ok(win(format!("C:\\users\\{}\\{}", prefix::USER, f.dir()), rest));
        }
    }
    if let Ok(rest) = file.strip_prefix(transom_config::drives::VOLUMES) {
        let mut parts = rest.components();
        if let Some(letter) = parts.next().map(|c| c.as_os_str().to_string_lossy().into_owned()).filter(|l| l.len() == 1) {
            return Ok(win(format!("{letter}:"), parts.as_path()));
        }
    }
    Err(format!("{} isn't in a folder Windows programs can see (your Desktop, Documents, Downloads, Music, Pictures and Videos, or a drive)", file.display()))
}

/// Runs a file's registered verb (Quill's .qll: Run, Edit with qupid,
/// Check for errors): its command line with %1 as the file's Windows path.
fn verb(file: &Path, key: Option<&str>) -> Result<i32, String> {
    let me = me()?;
    let types = bottle::file_types_for(&me.home, file);
    let t = types.first().ok_or_else(|| format!("no Windows program has registered {}", file.display()))?;
    let v = match key {
        Some(k) => t.verbs.iter().find(|v| v.key.eq_ignore_ascii_case(k)).ok_or_else(|| format!("no '{k}' for {}", file.display()))?,
        None => t.verbs.first().ok_or("no verbs")?,
    };
    let path = windows_path(&t.bottle, file, &me)?;
    let mut words = split_command(&v.command);
    if words.is_empty() {
        return Err(format!("{}'s command is empty", v.label));
    }
    let exe = words.remove(0);
    let mut used = false;
    let mut args: Vec<String> = words
        .into_iter()
        .map(|w| {
            if w.contains("%1") || w.contains("%L") || w.contains("%l") {
                used = true;
                w.replace("%1", &path).replace("%L", &path).replace("%l", &path)
            } else {
                w
            }
        })
        .filter(|w| !w.starts_with('%'))
        .collect();
    if !used {
        args.push(path);
    }
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    run(&t.bottle, Some(&exe), &argv)
}

/// A Windows command line in words: quoted ones keep their spaces.
fn split_command(cmd: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any || !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            _ => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn info(id: &str) -> Result<i32, String> {
    let app = load(id)?;
    let me = me()?;
    let p = &app.permissions;
    println!("{} (C:\\Programs\\{})", app.name, app.id);
    println!("  program     {} {}", app.exe, app.arguments);
    println!("  folders     {}", if p.folders.is_empty() { "none".to_string() } else { p.folders.iter().map(|f| f.word()).collect::<Vec<_>>().join(", ") });
    let yn = |b| if b { "yes" } else { "no" };
    println!("  drives {}  network {}  controllers {}  webcam {}", yn(p.drives), yn(p.network), yn(p.controllers), yn(p.webcam));
    if !app.trust.check.is_empty() || app.trust.mode != bottle::TrustMode::Normal {
        println!("  check       {} ({}); runs {}", app.trust.check, app.trust.detail, match app.trust.mode {
            bottle::TrustMode::Normal => "normally",
            bottle::TrustMode::Trial => "in trial mode (only its own folder)",
            bottle::TrustMode::Trusted => "normally (an administrator trusts it)",
        });
    }
    println!("  Direct3D    {}", match app.direct3d {
        Direct3d::Auto => if vulkan_gpu(app.gpu) { "auto (DXVK on this computer)" } else { "auto (Wine's own on this computer)" },
        Direct3d::Dxvk => "DXVK",
        Direct3d::Wine => "Wine's own (OpenGL)",
    });
    let layer = bottle::layer(&me.home, id);
    println!("  your layer  {} ({})", layer.display(), human(du(&layer.join("upper"))));
    println!("  last run    {}", layer.join("run.log").display());
    Ok(0)
}

fn du(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    std::fs::read_dir(p).map_or(0, |rd| rd.flatten().map(|e| du(&e.path())).sum())
}

fn human(b: u64) -> String {
    match b {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB", b.div_ceil(1024)),
    }
}

fn reset(id: &str) -> Result<i32, String> {
    let _ = load(id)?;
    let me = me()?;
    let layer = bottle::layer(&me.home, id);
    if !layer.exists() {
        println!("You have no changes to {id}.");
        return Ok(0);
    }
    std::fs::remove_dir_all(&layer).map_err(|e| format!("{}: {e}", layer.display()))?;
    println!("Your changes to {id} are gone; it starts as installed next time.");
    Ok(0)
}

fn remove(id: &str) -> Result<i32, String> {
    let _ = load(id)?;
    let status = std::process::Command::new("/usr/bin/transom").args(["admin", "bottle", "remove", id]).status().map_err(|e| e.to_string())?;
    if !status.success() {
        return Ok(status.code().unwrap_or(1));
    }
    if let Ok(me) = me() {
        let _ = std::fs::remove_dir_all(bottle::layer(&me.home, id));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_command_lines() {
        assert_eq!(super::split_command(r#""C:\Programs\Quill\Quill.exe" --check "%1""#), vec!["C:\\Programs\\Quill\\Quill.exe", "--check", "%1"]);
        assert_eq!(super::split_command("notepad.exe %1"), vec!["notepad.exe", "%1"]);
    }
}

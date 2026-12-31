//! Server roles' administrator actions (docs/roles.md): installing the
//! Freelancer server, and sending a line to a service's console.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use transom_config::{FREELANCER_DIR, MEDIA_DIR, STEPHUB_DIR};

/// The pipe a service with `input = yes` reads (transom-init makes it).
const INPUT_DIR: &str = "/run/transom/input";

fn data_disk() -> bool {
    fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(4) == Some("/data")))
}

/// Copies one file without following a link at either end: the source is
/// opened only if it's a plain file (a link swapped in after the folder
/// was listed, pointing at the password file, is refused), and the copy is
/// a new file (never written through a link planted where it goes).
fn copy_file(src: &Path, dst: &Path, mode: u32) -> Result<u64, String> {
    let mut from = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    if !from.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{} isn't a file", src.display()));
    }
    let _ = fs::remove_file(dst);
    let mut to = fs::OpenOptions::new().write(true).create_new(true).mode(mode).custom_flags(libc::O_NOFOLLOW).open(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let n = std::io::copy(&mut from, &mut to).map_err(|e| format!("{}: {e}", src.display()))?;
    fs::set_permissions(dst, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    Ok(n)
}

/// Gives a path to an account without following a link there (lchown).
fn give(p: &Path, uid: u32, gid: u32) {
    if let Ok(c) = std::ffi::CString::new(p.display().to_string()) {
        unsafe { libc::lchown(c.as_ptr(), uid, gid) };
    }
}

/// Copies a folder tree: owned by root, folders 755, files 644 (`exec`
/// names the files that may run, 755). Links aren't followed or copied.
fn copy_tree(from: &Path, to: &Path, exec: &[&str]) -> Result<u64, String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    fs::set_permissions(to, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let mut bytes = 0;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if kind.is_dir() {
            bytes += copy_tree(&src, &dst, exec)?;
        } else if kind.is_file() {
            let mode = if exec.iter().any(|n| entry.file_name() == *n) { 0o755 } else { 0o644 };
            bytes += copy_file(&src, &dst, mode)?;
        }
    }
    Ok(bytes)
}

pub fn describe_install(folder: &str) -> String {
    format!("install the Freelancer server from {folder} into {FREELANCER_DIR} (replacing an installed one)")
}

/// Installs a folder made by the Freelancer remake's build-linux-server.cmd
/// (server/LLServer, game/data/base): copied in owned by root, so the
/// server (its own account) can't change its own program or data; its
/// state folder is the account's.
pub fn install_freelancer(folder: &str) -> Result<String, String> {
    let src = Path::new(folder);
    if !src.join("server/LLServer").is_file() || !src.join("game/data/base").is_dir() {
        return Err(format!("{folder} isn't a Freelancer server folder (server/LLServer and game/data/base): make one with the remake's build-linux-server.cmd"));
    }
    if !data_disk() {
        return Err("the Freelancer server needs a data disk (it is about 1 GB, and keeps its players' characters)".into());
    }
    let base = Path::new(FREELANCER_DIR);
    fs::create_dir_all(base).map_err(|e| format!("{FREELANCER_DIR}: {e}"))?;
    let _ = fs::set_permissions(base, fs::Permissions::from_mode(0o755));
    let mut total = 0;
    for part in ["server", "game"] {
        let new = base.join(format!("{part}.new"));
        let _ = fs::remove_dir_all(&new);
        total += copy_tree(&src.join(part), &new, &["LLServer", "createdump"])?;
        let old = base.join(part);
        let _ = fs::remove_dir_all(&old);
        fs::rename(&new, &old).map_err(|e| format!("{}: {e}", old.display()))?;
    }
    let state = base.join("state");
    fs::create_dir_all(&state).map_err(|e| format!("{}: {e}", state.display()))?;
    let _ = fs::set_permissions(&state, fs::Permissions::from_mode(0o700));
    if let Some(u) = transom_config::lookup_user("freelancer") {
        give(&state, u.uid, u.gid);
    }
    Ok(format!(
        "Installed the Freelancer server ({} MB) in {FREELANCER_DIR}. Switch it on: transom admin config set startup freelancer yes (then transom service start freelancer, or restart it if it was running).",
        total / 1_000_000
    ))
}

pub fn describe_stephub(folder: &str) -> String {
    format!("install StepHub from {folder} into {STEPHUB_DIR}/app (replacing an installed one; its data is kept)")
}

/// Copies a program folder as it was made: owned by root, folders 755,
/// files 755 when they could run in the package and 644 otherwise, and links
/// that stay inside the folder (relative, never climbing out of it) made
/// again; any other link is refused. StepHub's bundled Python is full of
/// such links (python3 -> python3.12).
fn copy_program(from: &Path, to: &Path, root_depth: usize) -> Result<u64, String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    fs::set_permissions(to, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let mut bytes = 0;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if kind.is_dir() {
            bytes += copy_program(&src, &dst, root_depth + 1)?;
        } else if kind.is_file() {
            let runs = entry.metadata().map_err(|e| e.to_string())?.permissions().mode() & 0o111 != 0;
            bytes += copy_file(&src, &dst, if runs { 0o755 } else { 0o644 })?;
        } else if kind.is_symlink() {
            let target = fs::read_link(&src).map_err(|e| format!("{}: {e}", src.display()))?;
            // relative, and never above the folder being installed
            let mut depth = root_depth as i64;
            let inside = !target.is_absolute() && target.components().all(|c| {
                match c {
                    std::path::Component::ParentDir => depth -= 1,
                    std::path::Component::Normal(_) => depth += 1,
                    _ => {}
                }
                depth >= 0
            });
            if !inside {
                return Err(format!("{} links outside the package ({}): refused", src.display(), target.display()));
            }
            let _ = fs::remove_file(&dst);
            std::os::unix::fs::symlink(&target, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        }
    }
    Ok(bytes)
}

/// Where StepHub's ODBC drivers are listed (its service's ODBCSYSINI; /etc is
/// the system's own): root's, since StepHub loads the programs named there.
/// Lists made already are kept.
fn odbc_folder(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    for (name, text) in [
        ("odbcinst.ini", "# ODBC drivers StepHub may use, one section each (docs/roles.md):\n# [Driver name]\n# Driver = /data/roles/stephub/odbc/driver.so\n"),
        ("odbc.ini", "# ODBC data sources (DSN=name in a connection string), one section each.\n"),
    ] {
        let f = dir.join(name);
        if !f.exists() {
            fs::write(&f, text).map_err(|e| format!("{}: {e}", f.display()))?;
            let _ = fs::set_permissions(&f, fs::Permissions::from_mode(0o644));
        }
    }
    Ok(())
}

/// Installs StepHub from its unpacked Linux package (tools/package-linux.sh
/// in the Step family: stephub, stephub-worker, extensions/, maybe python/):
/// the program owned by root in app/ (the server can't change itself), its
/// data folder (accounts, libraries, people's folders) the stephub account's
/// and kept across installs.
pub fn install_stephub(folder: &str) -> Result<String, String> {
    let src = Path::new(folder);
    for need in ["stephub", "stephub-worker"] {
        if !src.join(need).is_file() {
            return Err(format!("{folder} isn't a StepHub package (no {need}): unpack stephub-VERSION-linux-x64.tar.gz and give that folder"));
        }
    }
    if !data_disk() {
        return Err("StepHub needs a data disk (its program is about 400 MB, and it keeps its people's data there)".into());
    }
    let base = Path::new(STEPHUB_DIR);
    fs::create_dir_all(base).map_err(|e| format!("{STEPHUB_DIR}: {e}"))?;
    let _ = fs::set_permissions(base, fs::Permissions::from_mode(0o755));
    let new = base.join("app.new");
    let _ = fs::remove_dir_all(&new);
    let total = copy_program(src, &new, 0)?;
    let old = base.join("app");
    let _ = fs::remove_dir_all(&old);
    fs::rename(&new, &old).map_err(|e| format!("{}: {e}", old.display()))?;
    let data = base.join("data");
    for d in [data.clone(), data.join("tmp")] {
        fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
        if let Some(u) = transom_config::lookup_user("stephub") {
            give(&d, u.uid, u.gid);
        }
    }
    odbc_folder(&base.join("odbc"))?;
    Ok(format!(
        "Installed StepHub ({} MB) in {STEPHUB_DIR}/app. Switch it on: transom admin config set startup stephub yes (then transom service start stephub, or restart it if it was running), and open http://{}:8642 to make its first administrator.",
        total / 1_000_000,
        fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_else(|_| "NAME".into())
    ))
}

pub fn describe_send(name: &str, text: &str) -> String {
    format!("send \"{text}\" to the console of the service {name}")
}

/// Writes one line to a running service's console input.
pub fn send(name: &str, text: &str) -> Result<String, String> {
    let path = format!("{INPUT_DIR}/{name}");
    if !Path::new(&path).exists() {
        return Err(format!("the service {name} takes no console input, or hasn't started (input = yes in its settings)"));
    }
    let mut f = fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(&path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(format!("{}\n", text.replace('\n', " ")).as_bytes()).map_err(|e| format!("{path}: {e}"))?;
    Ok(format!("Sent to {name}; its log shows the answer: transom log {name}"))
}


/// The Media role's downloads: Jellyfin's own Linux build (with its .NET)
/// and its ffmpeg, pinned to the versions Transom was tested with. A newer
/// Jellyfin comes with a Transom update.
const MEDIA_FILES: [(&str, &str, &str); 2] = [
    ("jellyfin", "https://repo.jellyfin.org/files/server/linux/latest-stable/amd64/jellyfin_12.4-amd64.tar.xz", "29831bfda5699018d1d3058085c6b837fb31da34b5eab3c98259aa12da80375f"),
    ("ffmpeg", "https://repo.jellyfin.org/files/ffmpeg/linux/latest-7.x/amd64/jellyfin-ffmpeg_7.1.4-3_portable_linux64-gpl.tar.xz", "cab9ff40a47e4232d231e4eb7e4e85fabfeec56c6905266bc94291fc0881f83f"),
];

pub fn describe_media(from: Option<&str>) -> String {
    match from {
        Some(f) => format!("install the media server (Jellyfin 12.4 and its ffmpeg) from {f} into {MEDIA_DIR}"),
        None => format!("download the media server (Jellyfin 12.4 and its ffmpeg, about 150 MB) from jellyfin.org and install it into {MEDIA_DIR}"),
    }
}

fn sha256_file(p: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn run(cmd: &str, args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("{cmd}: {}", String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("failed")))
    }
}

/// Installs Jellyfin and its ffmpeg: downloaded from jellyfin.org, or from a
/// folder holding the same two files (no internet). Each must match its
/// pinned SHA-256. They are unpacked owned by root (the server, its own
/// account, can't change them); its state folder is the account's.
pub fn install_media(from: Option<&str>) -> Result<String, String> {
    if !data_disk() {
        return Err("the media server needs a data disk (about 400 MB, plus its library's pictures and data)".into());
    }
    let base = Path::new(MEDIA_DIR);
    let dl = base.join("download");
    fs::create_dir_all(&dl).map_err(|e| format!("{}: {e}", dl.display()))?;
    let _ = fs::set_permissions(base, fs::Permissions::from_mode(0o755));
    for (part, url, sha) in MEDIA_FILES {
        let name = url.rsplit('/').next().unwrap_or(part);
        let file = dl.join(name);
        match from {
            Some(f) => {
                fs::copy(Path::new(f).join(name), &file).map_err(|e| format!("{f}/{name}: {e}"))?;
            }
            None => run("/usr/bin/curl", &["-fsSL", "--proto", "=https", "-o", &file.display().to_string(), url])?,
        }
        if sha256_file(&file)? != sha {
            let _ = fs::remove_file(&file);
            return Err(format!("{name} isn't the file Transom expects (its checksum differs): not installed"));
        }
        let new = base.join(format!("{part}.new"));
        let _ = fs::remove_dir_all(&new);
        fs::create_dir_all(&new).map_err(|e| e.to_string())?;
        // Jellyfin's archive has a jellyfin/ folder; ffmpeg's has the programs.
        let strip = if part == "jellyfin" { "1" } else { "0" };
        run("/usr/bin/bsdtar", &["-xf", &file.display().to_string(), "-C", &new.display().to_string(), "--strip-components", strip, "--no-same-owner"])?;
        let _ = run("/usr/bin/chown", &["-R", "root:root", &new.display().to_string()]);
        let old = base.join(part);
        let _ = fs::remove_dir_all(&old);
        fs::rename(&new, &old).map_err(|e| format!("{}: {e}", old.display()))?;
        let _ = fs::remove_file(&file);
    }
    let _ = fs::remove_dir(&dl);
    let state = base.join("state");
    for d in ["", "data", "cache", "config", "log"] {
        let p = state.join(d);
        fs::create_dir_all(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        // Not following links: the folder is the media server's own, so
        // it could have put one there aimed at a system file.
        if let Some(u) = transom_config::lookup_user("jellyfin") {
            give(&p, u.uid, u.gid);
        }
    }
    let _ = fs::set_permissions(&state, fs::Permissions::from_mode(0o700));
    Ok(format!(
        "Installed the media server (Jellyfin 12.4) in {MEDIA_DIR}. Switch it on: transom admin config set startup media yes (then transom service start media), and set it up at http://{}:8096 from a browser on the home network.",
        transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map(|l| l.config.system.hostname).unwrap_or_else(|_| "this-computer".into())
    ))
}


pub fn describe_gameserver(name: &str, folder: &str) -> String {
    format!("install the game server {name} from {folder} into {}/{name}", transom_config::GAMESERVERS_DIR)
}

/// Copies a folder tree for the gameservers account: its files keep their
/// permissions (a server's programs stay runnable), never setuid.
fn copy_owned(from: &Path, to: &Path, uid: u32, gid: u32) -> Result<u64, String> {
    use std::os::unix::fs::MetadataExt;
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let own = |p: &Path| give(p, uid, gid);
    let mut bytes = 0;
    for entry in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if kind.is_dir() {
            bytes += copy_owned(&src, &dst, uid, gid)?;
        } else if kind.is_file() {
            let mode = entry.metadata().map(|m| m.mode() & 0o777).unwrap_or(0o644);
            bytes += copy_file(&src, &dst, mode)?;
            own(&dst);
        } else if kind.is_symlink() {
            if let Ok(target) = fs::read_link(&src) {
                let _ = std::os::unix::fs::symlink(target, &dst);
                own(&dst);
            }
        }
    }
    // The folder becomes the account's once it is filled, so it can't
    // plant links in it for root to write through while copying.
    own(to);
    Ok(bytes)
}

/// Installs a game server's files into its folder, for its section in
/// system.ini ([gameservers.NAME]; docs/roles.md).
pub fn install_gameserver(name: &str, folder: &str) -> Result<String, String> {
    if !data_disk() {
        return Err("game servers need a data disk".into());
    }
    let src = Path::new(folder);
    if !src.is_dir() {
        return Err(format!("{folder} isn't a folder"));
    }
    let u = transom_config::lookup_user("gameservers").ok_or("there is no gameservers account")?;
    let base = Path::new(transom_config::GAMESERVERS_DIR);
    fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let _ = fs::set_permissions(base, fs::Permissions::from_mode(0o755));
    let dst = base.join(name);
    let new = base.join(format!("{name}.new"));
    let _ = fs::remove_dir_all(&new);
    let bytes = copy_owned(src, &new, u.uid, u.gid)?;
    let _ = fs::remove_dir_all(&dst);
    fs::rename(&new, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o750));
    Ok(format!(
        "Installed the game server {name} ({} MB) in {}. Describe it in [gameservers.{name}] (exec, ports, enabled = yes), then transom service start gs-{name}.",
        bytes / 1_000_000,
        dst.display()
    ))
}

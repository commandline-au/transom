//! Installing and removing programs for every account (design 5.1): a
//! bottle set up in a person's profile becomes `C:\Programs\<name>`, owned
//! by the system and read-only to everyone, who each get their own layer
//! over it when they run it.

use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use transom_config::bottle::{self, App};

fn lchown(p: &Path, uid: u32, gid: u32) -> Result<(), String> {
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    if unsafe { libc::lchown(c.as_ptr(), uid, gid) } < 0 {
        return Err(format!("{}: {}", p.display(), std::io::Error::last_os_error()));
    }
    Ok(())
}

/// The mode an installed file gets: readable by everyone, writable by
/// nobody but the system, runnable if it was; never setuid.
fn sanitised(mode: u32, dir: bool) -> u32 {
    if dir || mode & 0o111 != 0 { 0o755 } else { 0o644 }
}

/// Makes `root`, which `owner` has just handed over, the system's: each
/// folder before what's in it, so nothing can be added part-way; anything
/// in it the person doesn't own (a link to a system file, say) stops the
/// install.
fn take_over(root: &Path, owner: u32, top: bool) -> Result<(), String> {
    let m = fs::symlink_metadata(root).map_err(|e| format!("{}: {e}", root.display()))?;
    if m.uid() != owner {
        return Err(format!("{} isn't the installer's own file", root.display()));
    }
    // The program's folder itself must be a folder: a link there would leave
    // C:\Programs\<name> pointing into the person's own files.
    if top && !m.is_dir() {
        return Err(format!("{} isn't a folder", root.display()));
    }
    if m.file_type().is_symlink() {
        return lchown(root, 0, 0);
    }
    if !m.is_dir() && !m.is_file() {
        // Devices, pipes and sockets have no place in a program's folder.
        return fs::remove_file(root).map_err(|e| format!("{}: {e}", root.display()));
    }
    lchown(root, 0, 0)?;
    fs::set_permissions(root, fs::Permissions::from_mode(sanitised(m.mode(), m.is_dir()))).map_err(|e| format!("{}: {e}", root.display()))?;
    if m.is_dir() {
        for e in fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?.flatten() {
            take_over(&e.path(), owner, false)?;
        }
    }
    Ok(())
}

/// Copies `from` (the person's) to `to` (the system's), checking each
/// file is theirs as it's read: for a profile on another filesystem (a
/// live session keeps it in memory).
fn copy_over(from: &Path, to: &Path, owner: u32) -> Result<(), String> {
    let m = fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    if m.uid() != owner {
        return Err(format!("{} isn't the installer's own file", from.display()));
    }
    if m.file_type().is_symlink() {
        let t = fs::read_link(from).map_err(|e| e.to_string())?;
        return std::os::unix::fs::symlink(t, to).map_err(|e| format!("{}: {e}", to.display()));
    }
    if m.is_dir() {
        fs::create_dir(to).map_err(|e| format!("{}: {e}", to.display()))?;
        fs::set_permissions(to, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
        for e in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
            copy_over(&e.path(), &to.join(e.file_name()), owner)?;
        }
        return Ok(());
    }
    if !m.is_file() {
        return Ok(());
    }
    use std::os::unix::fs::OpenOptionsExt;
    let mut src = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(from).map_err(|e| format!("{}: {e}", from.display()))?;
    // Checked again on the open file: it can't have been swapped since.
    if src.metadata().map_err(|e| e.to_string())?.uid() != owner {
        return Err(format!("{} isn't the installer's own file", from.display()));
    }
    let mut dst = fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    std::io::copy(&mut src, &mut dst).map_err(|e| format!("copying {}: {e}", from.display()))?;
    fs::set_permissions(to, fs::Permissions::from_mode(sanitised(m.mode(), false))).map_err(|e| e.to_string())
}

/// The same place by its path under /data. With a data disk, /users and
/// /apps are bind mounts of /data/users and /data/apps: one filesystem, but
/// a rename from one mount to the other fails, while under /data it works.
fn under_data(p: &Path) -> Option<PathBuf> {
    let rest = p.strip_prefix("/").ok()?;
    let top = rest.components().next()?;
    let id = |q: &Path| fs::metadata(q).ok().map(|m| (m.dev(), m.ino()));
    let shown = Path::new("/").join(top);
    let real = Path::new("/data").join(top);
    (shown != real && id(&shown).is_some() && id(&shown) == id(&real)).then(|| Path::new("/data").join(rest))
}

/// Writes the newly installed program out to disk before saying it's
/// installed: it is then safe from a power cut, and its first start doesn't
/// wait behind gigabytes still being written (Wine gives up on a desktop
/// that takes too long, and the program fails to open its window).
fn write_out(dest: &Path) {
    if let Ok(dir) = fs::File::open(dest) {
        unsafe { libc::syncfs(std::os::fd::AsRawFd::as_raw_fd(&dir)) };
    }
}

/// Moves the staging folder into place without copying it, if it is on
/// the same filesystem.
fn move_in(staging: &Path, dest: &Path) -> bool {
    if fs::rename(staging, dest).is_ok() {
        return true;
    }
    matches!((under_data(staging), under_data(dest)), (Some(a), Some(b)) if fs::rename(&a, &b).is_ok())
}

/// The staging folder a request names, if it's a bottle set up in the
/// caller's own profile.
pub fn staging(caller: &str, uid: u32, path: &str) -> Result<PathBuf, String> {
    let user = transom_config::lookup_user(caller).ok_or("unknown caller")?;
    let base = Path::new(&user.home).join("AppData").join("Bottles");
    let p = Path::new(path);
    let m = fs::symlink_metadata(p).map_err(|e| format!("{path}: {e}"))?;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !m.is_dir() || m.uid() != uid || p.parent() != Some(base.as_path()) || !name.starts_with(".install-") {
        return Err(format!("{path} isn't a bottle being installed in your profile"));
    }
    let real = fs::canonicalize(p).map_err(|e| e.to_string())?;
    if real != p {
        return Err(format!("{path} isn't a bottle being installed in your profile"));
    }
    Ok(real)
}

/// A bottle's app.ini, read without following a link or waiting on a pipe,
/// and only if it's a file of a sensible size: authd reads one from a
/// folder the person controls before anyone has approved anything.
fn read_app_ini(dir: &Path) -> Result<transom_config::transom_ini::Document, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let path = dir.join(bottle::APP_INI);
    let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > 256 * 1024 {
        return Err(format!("{} isn't a program's settings file", path.display()));
    }
    let mut text = String::new();
    f.take(256 * 1024).read_to_string(&mut text).map_err(|e| format!("{}: {e}", path.display()))?;
    transom_config::transom_ini::Document::parse(&text, &path.to_string_lossy()).map_err(|e| e.to_string())
}

/// The install prompt names what the program may use (from the app.ini
/// being installed), so the administrator knows before approving.
pub fn describe_install(staging: &str, id: &str) -> String {
    match read_app_ini(Path::new(staging)).ok().and_then(|d| App::parse(&d, id).ok()) {
        Some(app) if app.trust.mode == bottle::TrustMode::Trial => format!(
            "install the program '{}' for every account (C:\\Programs\\{id}). The first-run check: {}. So it runs in trial mode: nothing outside its own folder (docs/security.md).",
            app.name,
            app.trust.detail
        ),
        Some(app) => format!(
            "install the program '{}' for every account (C:\\Programs\\{id}). {}It may use {}.",
            app.name,
            if app.trust.detail.is_empty() { String::new() } else { format!("The first-run check: {}. ", app.trust.detail) },
            app.permissions.describe()
        ),
        None => format!("install the program '{id}' for every account (C:\\Programs\\{id})"),
    }
}

/// A program's name from its installed app.ini (read safely).
fn name_of(id: &str) -> String {
    if !bottle::valid_id(id) {
        return id.to_string();
    }
    read_app_ini(&bottle::dir(id)).ok().and_then(|d| App::parse(&d, id).ok()).map_or(id.to_string(), |a| a.name)
}

pub fn describe_remove(id: &str) -> String {
    let name = name_of(id);
    format!("uninstall the program '{name}' for every account (C:\\Programs\\{id})")
}

pub fn install(caller: &str, uid: u32, staging_path: &str, id: &str) -> Result<String, String> {
    if !bottle::valid_id(id) {
        return Err(format!("'{id}' can't be a program's folder name"));
    }
    let staging = staging(caller, uid, staging_path)?;
    // Which folder was checked: it is moved by its path, so the folder that
    // arrives must be this one (not a link swapped in meanwhile).
    let checked = fs::symlink_metadata(&staging).map(|m| (m.dev(), m.ino())).map_err(|e| e.to_string())?;
    let doc = read_app_ini(&staging)?;
    let app = App::parse(&doc, id).map_err(|e| e.to_string())?;
    let apps = Path::new(bottle::APPS);
    fs::create_dir_all(apps).map_err(|e| e.to_string())?;
    let dest = bottle::dir(id);
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(format!("C:\\Programs\\{id} already exists"));
    }
    let moved = move_in(&staging, &dest);
    if moved && fs::symlink_metadata(&dest).map(|m| (m.is_dir(), m.dev(), m.ino())).ok() != Some((true, checked.0, checked.1)) {
        // Something else came in its place: put it back where it was.
        let _ = fs::rename(&dest, &staging);
        return Err("not installed: the program's folder changed while it was being installed".into());
    }
    let result = if moved {
        take_over(&dest, uid, true)
    } else {
        copy_over(&staging, &dest, uid).map(|_| {
            let _ = fs::remove_dir_all(&staging);
        })
    };
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&dest);
        return Err(format!("not installed: {e}"));
    }
    write_out(&dest);
    crate::log(&format!("bottle: installed {} (C:\\Programs\\{id}) for {caller}", app.name));
    Ok(format!("{} is installed for every account (C:\\Programs\\{id}).", app.name))
}

pub fn describe_set(id: &str, section: &str, key: &str, value: &str) -> String {
    let name = name_of(id);
    format!("set [{section}] {key} = {value} for the program '{name}' (C:\\Programs\\{id}\\app.ini)")
}

/// Changes one setting in a bottle's app.ini; the result must still be a
/// valid app.ini.
pub fn set(caller: &str, id: &str, section: &str, key: &str, value: &str) -> Result<String, String> {
    if !bottle::valid_id(id) || !bottle::dir(id).join(bottle::APP_INI).is_file() {
        return Err(format!("no program called '{id}' is installed"));
    }
    let path = bottle::dir(id).join(bottle::APP_INI);
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let new = transom_config::transom_ini::edit::set(&text, section, key, value)?;
    let doc = transom_config::transom_ini::Document::parse(&new, &path.to_string_lossy()).map_err(|e| e.to_string())?;
    App::parse(&doc, id).map_err(|e| format!("not changed: {}", e.message))?;
    let tmp = path.with_extension("ini.new");
    let _ = fs::remove_file(&tmp);
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o644).custom_flags(libc::O_NOFOLLOW).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(new.as_bytes()).map_err(|e| e.to_string())?;
    }
    fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    crate::log(&format!("bottle: [{section}] {key} = {value} for C:\\Programs\\{id}, by {caller}"));
    Ok("Set. It applies the next time the program starts (if it's running, once all its windows are closed).".to_string())
}

/// Whether anything runs in a bottle: a process whose cgroup is the
/// bottle's (`.../bottle-<id>`, or a cgroup inside it).
fn running(id: &str) -> bool {
    let want = format!("/bottle-{id}");
    let Ok(rd) = fs::read_dir("/proc") else { return false };
    rd.flatten().filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit())).any(|e| {
        fs::read_to_string(e.path().join("cgroup")).is_ok_and(|c| c.lines().any(|l| l.strip_prefix("0::").is_some_and(|p| p.ends_with(&want) || p.contains(&format!("{want}/")))))
    })
}

pub fn remove(caller: &str, id: &str) -> Result<String, String> {
    if !bottle::valid_id(id) || !bottle::dir(id).join(bottle::APP_INI).is_file() {
        return Err(format!("no program called '{id}' is installed"));
    }
    let name = App::load(id).map_or(id.to_string(), |a| a.name);
    // Not while it runs, in anyone's session: its files would go from under
    // it (each bottle's processes are in a `bottle-<id>` cgroup).
    if running(id) {
        return Err(format!("{name} is running (perhaps in another account's session): close it first, then uninstall it"));
    }
    fs::remove_dir_all(bottle::dir(id)).map_err(|e| format!("C:\\Programs\\{id}: {e}"))?;
    crate::log(&format!("bottle: removed {name} (C:\\Programs\\{id}) for {caller}"));
    Ok(format!("{name} is uninstalled. Each account's own changes to it stay in its profile (AppData\\Bottles\\{id}) until removed there."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn modes() {
        assert_eq!(super::sanitised(0o4777, false), 0o755);
        assert_eq!(super::sanitised(0o666, false), 0o644);
        assert_eq!(super::sanitised(0o700, true), 0o755);
    }
}

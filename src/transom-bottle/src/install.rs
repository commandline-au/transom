//! Installing a program into a new bottle (design 5.1): it is set up in the
//! person's own profile first (`AppData\Bottles\.install-<name>`), with a
//! fresh Wine prefix; the installer runs there in a sandbox, or a folder
//! that needs no installer is copied in. Then an administrator approves,
//! and authd moves it to `C:\Programs\<name>` for every account.

use crate::sandbox::{self, inside};
use crate::{Me, icon, lnk, me, plan_direct, prefix};
use std::fs;
use std::path::{Path, PathBuf};
use transom_config::bottle::{self, App, Direct3d, Gpu, Permissions};

enum Kind {
    /// An installer (setup.exe) or a Windows Installer package (.msi).
    Installer,
    Msi,
    /// A program that needs no installer: its folder is copied.
    Folder,
    /// A lone program file: only it is copied.
    File,
}

use transom_config::bottle::is_installer;

/// The folder a lone program is in, if it is a folder of its own rather
/// than one of the person's standard folders or a drive's top level.
fn own_folder(file: &Path, me: &Me) -> Option<PathBuf> {
    let dir = file.parent()?;
    let shared = dir == me.home
        || bottle::Folder::STANDARD.iter().any(|f| dir == me.home.join(f.dir()))
        || dir.parent() == Some(Path::new(transom_config::drives::VOLUMES))
        || dir.starts_with("/tmp");
    (!shared).then(|| dir.to_path_buf())
}

/// A folder too wide to hand to a program as a whole: the home folder (or
/// above it), one of the person's standard folders, their settings
/// (AppData, dot folders) or a shared temporary folder. A program sitting
/// in one gets only its own file, or (run without installing) is asked to
/// move into a folder of its own, so it can't read or change everything
/// beside it: other bottles, keys, the rest of Downloads.
pub fn broad_folder(dir: &Path, me: &Me) -> bool {
    let in_settings = dir.strip_prefix(&me.home).ok().and_then(|r| r.components().next()).is_some_and(|c| {
        let c = c.as_os_str().to_string_lossy();
        c == "AppData" || c.starts_with('.')
    });
    me.home.starts_with(dir)
        || bottle::Folder::STANDARD.iter().any(|f| dir == me.home.join(f.dir()))
        || in_settings
        || ["/tmp", "/run", "/dev", "/proc", "/sys", "/usr", "/etc", "/config", "/data/users", "/data/apps"].iter().any(|p| dir.starts_with(p))
        || dir == Path::new("/data")
}

/// A program's name from its file or folder name: "ComPair-setup-1.2" is
/// "ComPair 1.2".
fn name_from(stem: &str) -> String {
    let marker = |w: &str| ["setup", "install", "installer", "x64", "x86", "win64", "win32", "windows", "amd64"].contains(&w.to_ascii_lowercase().as_str());
    let words: Vec<String> = stem
        .split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        // Within a dotted word ("npp.8.6.Installer.x64") only the markers go.
        .map(|w| w.split('.').filter(|p| !p.is_empty() && !marker(p)).collect::<Vec<_>>().join("."))
        .filter(|w| !w.is_empty())
        .collect();
    let n = words.join(" ");
    if n.is_empty() { stem.to_string() } else { n }
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let t = e.file_type().map_err(|e| e.to_string())?;
        if t.is_dir() {
            copy_tree(&src, &dst)?;
        } else if t.is_symlink() {
            let target = fs::read_link(&src).map_err(|e| e.to_string())?;
            let _ = std::os::unix::fs::symlink(target, &dst);
        } else if t.is_file() {
            fs::copy(&src, &dst).map_err(|e| format!("copying {}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// Every Windows shortcut in the prefix's start menus.
fn shortcuts(prefix: &Path) -> Vec<(String, lnk::Shortcut)> {
    let c = prefix.join("drive_c");
    let roots = [c.join("ProgramData/Microsoft/Windows/Start Menu/Programs"), c.join(format!("users/{}/AppData/Roaming/Microsoft/Windows/Start Menu/Programs", prefix::USER)), c.join("users/Public/Desktop"), c.join(format!("users/{}/Desktop", prefix::USER))];
    let mut found = Vec::new();
    fn walk(dir: &Path, found: &mut Vec<(String, lnk::Shortcut)>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, found);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                if let Some(s) = fs::read(&p).ok().and_then(|b| lnk::parse(&b)) {
                    let name = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    found.push((name, s));
                }
            }
        }
    }
    for r in roots {
        walk(&r, &mut found);
    }
    found
}

/// The program an installer's shortcuts start: not its uninstaller, readme
/// or website. The one named most like the program comes first.
fn main_program(found: &[(String, lnk::Shortcut)], hint: &str) -> Option<(String, lnk::Shortcut)> {
    let skip = ["unins", "uninstall", "remove", "readme", "read me", "help", "manual", "website", "web site", "license", "licence", "update", "support", "documentation"];
    let mut ok: Vec<&(String, lnk::Shortcut)> = found
        .iter()
        .filter(|(n, s)| s.target.to_ascii_lowercase().ends_with(".exe") && !skip.iter().any(|k| n.to_ascii_lowercase().contains(k) || s.target.to_ascii_lowercase().rsplit('\\').next().is_some_and(|f| f.contains(k))))
        .collect();
    let hint = hint.to_ascii_lowercase();
    ok.sort_by_key(|(n, _)| {
        let n = n.to_ascii_lowercase();
        (!(n.contains(&hint) || hint.contains(&n)), n.len())
    });
    ok.first().map(|x| (*x).clone())
}

/// The main exe of a copied folder: the only one, or the one named after
/// the folder, or the largest (between equal sizes, the first by name, so
/// the choice doesn't depend on the order the folder lists them in).
fn folder_program(dir: &Path, name: &str) -> Option<String> {
    let mut exes: Vec<(String, u64)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0)))
        .filter(|(n, _)| !n.to_ascii_lowercase().starts_with("unins"))
        .collect();
    let lname = name.to_ascii_lowercase().replace(' ', "");
    exes.sort_by_key(|(n, size)| (!n.to_ascii_lowercase().trim_end_matches(".exe").replace(' ', "").eq(&lname), std::cmp::Reverse(*size), n.to_ascii_lowercase()));
    exes.first().map(|(n, _)| n.clone())
}

/// What an installer may touch while it runs: the network (installers often
/// download), and the folder it came from, read-only. Not the person's
/// folders: shortcuts it puts on "the desktop" stay in the bottle.
/// The drive letter an installer's folder has while it runs.
const INSTALLER_DRIVE: char = 'D';

fn install_permissions() -> Permissions {
    Permissions { folders: Vec::new(), drives: false, network: true, controllers: false, webcam: false }
}

/// Installs `file` (an installer, a program, or a program's folder) for
/// everyone. Returns the new bottle's folder name.
pub fn install(file: &Path, name: Option<&str>) -> Result<String, String> {
    let me = me()?;
    let file = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let ext = file.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let kind = if file.is_dir() {
        Kind::Folder
    } else if ext == "msi" {
        Kind::Msi
    } else if ext == "exe" && is_installer(&file) {
        Kind::Installer
    } else if ext == "exe" {
        if own_folder(&file, &me).is_some() { Kind::Folder } else { Kind::File }
    } else {
        return Err(format!("{} isn't a Windows program (.exe or .msi) or a folder", file.display()));
    };
    let source_dir = match kind {
        Kind::Folder if file.is_dir() => file.clone(),
        Kind::Folder => file.parent().unwrap().to_path_buf(),
        _ => file.parent().unwrap_or(Path::new("/")).to_path_buf(),
    };
    let stem = match kind {
        Kind::Folder => source_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        _ => file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    // The first-run check (docs/security.md): a known harmful installer or
    // program isn't run or copied at all.
    let sec = transom_config::security();
    let check = |f: &Path| transom_trust::check_program(f, &crate::trust::store(&sec), Path::new(transom_trust::lists::DIR), Path::new(transom_trust::lists::ALLOWED));
    let pre = if sec.check_programs && file.is_file() { Some(check(&file)?) } else { None };
    if let Some(c) = pre.as_ref().filter(|c| c.known_bad && !c.allowed) {
        return Err(crate::trust::refusal(&file, &c.sha256_hex()));
    }
    let mut display = name.map(str::to_string).unwrap_or_else(|| name_from(&stem));
    let mut id = bottle::id_for(&display);
    if bottle::dir(&id).exists() {
        return Err(format!("{id} is already installed (C:\\Programs\\{id}); 'transom-bottle remove {id}' uninstalls it first"));
    }
    let bottles = me.home.join("AppData").join("Bottles");
    let staging = bottles.join(format!(".install-{id}"));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let log = bottles.join(format!(".install-{id}.log"));
    let result = (|| -> Result<String, String> {
        println!("Setting up a new bottle for {display} ...");
        let run = |argv: Vec<String>, read_only: Vec<PathBuf>, cwd: PathBuf, overrides: Option<&str>| -> Result<i32, String> {
            let mut plan = plan_direct(&id, &staging, &me, install_permissions(), read_only.clone(), argv, cwd, log.clone());
            // The installer's own folder is its drive, as a CD or a USB
            // stick would be: installers look for their other files there.
            if let Some(dir) = read_only.first() {
                plan.drives.push((INSTALLER_DRIVE, dir.clone()));
            }
            if let Some(o) = overrides {
                for (k, v) in plan.env.iter_mut() {
                    if k == "WINEDLLOVERRIDES" {
                        *v = format!("{v};{o}");
                    }
                }
            }
            let code = sandbox::run(&plan)?;
            // Installers often start a second program and leave.
            sandbox::wait_ended(&plan);
            Ok(code)
        };
        // A new prefix; Wine Gecko isn't installed (design 5.1).
        run(vec!["/usr/bin/wine".into(), "wineboot".into(), "-i".into()], Vec::new(), inside(&id), Some("mshtml="))?;
        if !prefix::prefix(&staging).join("drive_c").is_dir() {
            return Err(format!("Wine couldn't make the bottle; see {}", log.display()));
        }
        prefix::finish_new(&staging, &id)?;
        let exe = match kind {
            Kind::Folder => {
                println!("Copying {} ...", source_dir.display());
                copy_tree(&source_dir, &staging)?;
                let exe = if file.is_dir() { folder_program(&staging, &display).ok_or_else(|| format!("{} has no program (.exe) at its top level", file.display()))? } else { file.file_name().unwrap().to_string_lossy().into_owned() };
                format!("C:\\Programs\\{id}\\{exe}")
            }
            Kind::File => {
                let n = file.file_name().unwrap();
                fs::copy(&file, staging.join(n)).map_err(|e| e.to_string())?;
                format!("C:\\Programs\\{id}\\{}", n.to_string_lossy())
            }
            Kind::Installer | Kind::Msi => {
                println!("Running the installer ...");
                // Its folder is its drive (a CD's other files), unless that
                // folder is the home folder, Downloads and the like: then
                // only the installer itself, in a folder of its own.
                let alone = bottles.join(format!(".installer-{id}"));
                let source_dir = if broad_folder(&source_dir, &me) {
                    let _ = fs::remove_dir_all(&alone);
                    fs::create_dir_all(&alone).map_err(|e| format!("{}: {e}", alone.display()))?;
                    let n = file.file_name().unwrap();
                    if fs::hard_link(&file, alone.join(n)).is_err() {
                        fs::copy(&file, alone.join(n)).map_err(|e| format!("{}: {e}", file.display()))?;
                    }
                    alone.clone()
                } else {
                    source_dir.clone()
                };
                let path = format!("{INSTALLER_DRIVE}:\\{}", file.file_name().unwrap().to_string_lossy());
                let argv = match kind {
                    Kind::Msi => vec!["/usr/bin/wine".into(), "msiexec".into(), "/i".into(), path],
                    _ => vec!["/usr/bin/wine".into(), path],
                };
                let code = run(argv, vec![source_dir.clone()], inside(&id), None);
                let _ = fs::remove_dir_all(&alone);
                let code = code?;
                let found = shortcuts(&prefix::prefix(&staging));
                let (lnk_name, main) = main_program(&found, &display).ok_or_else(|| {
                    if code != 0 { format!("the installer stopped (status {code}) without installing a program; see {}", log.display()) } else { "the installer made no shortcut to a program, so it's not clear what to start".to_string() }
                })?;
                if name.is_none() && !lnk_name.is_empty() {
                    // The program's own name is better than the installer's.
                    let better = bottle::id_for(&lnk_name);
                    if !bottle::dir(&better).exists() && better != id {
                        let c = prefix::prefix(&staging).join("drive_c").join("Programs");
                        let _ = fs::rename(c.join(&id), c.join(&better));
                        id = better;
                    }
                    display = lnk_name;
                }
                main.target
            }
        };
        // The icon, from the program's exe.
        let unix = staging_path(&staging, &id, &exe);
        if let Some(png) = fs::read(&unix).ok().and_then(|b| icon::png(&b)) {
            let _ = fs::write(staging.join(bottle::ICON), png);
        }
        // Trial mode or not: an installer's signature vouches for what it
        // installed; without one, the program's own (docs/security.md).
        let trust = if sec.check_programs {
            let main = if unix.is_file() { Some(check(&unix)?) } else { None };
            if let Some(c) = main.as_ref().filter(|c| c.known_bad && !c.allowed) {
                return Err(crate::trust::refusal(&unix, &c.sha256_hex()));
            }
            let decider = match kind {
                Kind::Installer | Kind::Msi => pre.clone(),
                Kind::Folder | Kind::File => main.or_else(|| pre.clone()),
            };
            match decider {
                Some(c) => {
                    let mode = match crate::trust::policy(&sec).mode(&c) {
                        transom_trust::Mode::Normal => bottle::TrustMode::Normal,
                        _ => bottle::TrustMode::Trial,
                    };
                    println!("The first-run check of {}: {}.", file.file_name().unwrap_or_default().to_string_lossy(), c.describe());
                    if mode == bottle::TrustMode::Trial {
                        println!("So {display} runs in trial mode: only its own folder (no personal folders or other drives) until an administrator trusts it.");
                    }
                    bottle::Trust { mode, check: c.signature.word().to_string(), detail: c.describe() }
                }
                None => bottle::Trust::default(),
            }
        } else {
            bottle::Trust::default()
        };
        let app = App { id: id.clone(), name: display.clone(), exe, arguments: String::new(), folder: None, game: false, direct3d: Direct3d::Auto, gpu: Gpu::Auto, upscale: bottle::Upscale::None, render: (1280, 720), permissions: Permissions::default(), trust };
        fs::write(staging.join(bottle::APP_INI), app.to_ini()).map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(prefix::prefix(&staging).join("cache"));
        println!("Installing {display} for everyone (C:\\Programs\\{id}) needs an administrator's approval.");
        let st = std::process::Command::new("/usr/bin/transom")
            .args(["admin", "bottle", "install", &staging.to_string_lossy(), &id])
            .status()
            .map_err(|e| format!("transom: {e}"))?;
        if !st.success() {
            return Err("not installed: the change wasn't approved".into());
        }
        println!("{display} is installed. Start it from the start menu, or: transom-bottle run '{id}'");
        println!("To change what it may use: transom admin bottle set '{id}' permissions folders documents,downloads (for example)");
        Ok(id.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// A Windows path of a bottle being installed, as a path in its staging
/// folder (outside the sandbox).
fn staging_path(staging: &Path, id: &str, win: &str) -> PathBuf {
    let inner = prefix::to_unix(id, win);
    let bottle = inside(id);
    let programs = prefix::prefix(&bottle).join("drive_c").join("Programs").join(id);
    if let Ok(rest) = inner.strip_prefix(&programs) {
        return staging.join(rest);
    }
    match inner.strip_prefix(&bottle) {
        Ok(rest) => staging.join(rest),
        Err(_) => inner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(name_from("ComPair-setup-1.2"), "ComPair 1.2");
        assert_eq!(name_from("npp.8.6.Installer.x64"), "npp.8.6");
        assert_eq!(name_from("setup"), "setup");
    }

    #[test]
    fn choosing_the_program() {
        let s = |t: &str| lnk::Shortcut { target: t.into(), arguments: String::new(), working_dir: String::new() };
        let found = vec![
            ("Uninstall Notepad++".to_string(), s("C:\\Program Files\\Notepad++\\uninstall.exe")),
            ("Notepad++ Website".to_string(), s("C:\\Program Files\\Notepad++\\site.url")),
            ("Notepad++".to_string(), s("C:\\Program Files\\Notepad++\\notepad++.exe")),
        ];
        assert_eq!(main_program(&found, "npp").unwrap().0, "Notepad++");
        assert_eq!(staging_path(Path::new("/s"), "Game", "C:\\Programs\\Game\\bin\\game.exe"), PathBuf::from("/s/bin/game.exe"));
        assert_eq!(staging_path(Path::new("/s"), "Game", "C:\\Program Files\\G\\g.exe"), PathBuf::from("/s/.wine/drive_c/Program Files/G/g.exe"));
    }

    #[test]
    fn folder_program_ties_go_by_name() {
        let dir = std::env::temp_dir().join(format!("transom-folder-program-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (n, len) in [("Launcher.exe", 10), ("lancer.exe", 10), ("small.exe", 1), ("unins000.exe", 99)] {
            fs::write(dir.join(n), vec![0u8; len]).unwrap();
        }
        assert_eq!(folder_program(&dir, "Freelancer").as_deref(), Some("lancer.exe"));
        assert_eq!(folder_program(&dir, "Small").as_deref(), Some("small.exe"));
        fs::remove_dir_all(&dir).unwrap();
    }
}

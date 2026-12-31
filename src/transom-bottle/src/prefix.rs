//! The Wine prefix inside a bottle (`/apps/<id>/.wine`).
//!
//! Inside the bottle, `C:` is the prefix's `drive_c`, and the bottle folder
//! itself is `C:\Programs\<id>`, as it is everywhere else in Transom. Other
//! drives keep their letters. The profile is `C:\users\User` for everyone
//! (Wine keeps its path in the shared registry), with the person's own
//! folders linked into it.

use crate::sandbox::{Plan, inside};
use crate::sys;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use transom_config::bottle::{Folder, PREFIX};

/// The profile name every bottle uses.
pub const USER: &str = "User";

/// Where Direct3D's replacement DLLs are, for 64- and 32-bit programs.
const DXVK: &str = "/usr/lib/transom/dxvk";
const VKD3D: &str = "/usr/lib/transom/vkd3d-proton";
/// The WebView2-compatible runtime (the browser project's; Transom's
/// docs/browser.md): its DLL, and a file with its version.
const WEBVIEW: &str = "/usr/lib/jalousie/webview";
/// The registry key Microsoft's WebView2 loader reads the runtime's folder
/// from (the stable channel's). Loaders read the 32-bit view (where
/// Microsoft's runtime registers); the 64-bit one is written too, so a
/// loader reading either finds it. (As written in Wine's registry files,
/// with each backslash doubled.)
const WEBVIEW_KEYS: [&str; 2] = [
    r"Software\\Wow6432Node\\Microsoft\\EdgeUpdate\\ClientState\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    r"Software\\Microsoft\\EdgeUpdate\\ClientState\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
];
/// Where Wine's own Windows files are: 64-bit, 32-bit, locale data.
const WINE_FILES: [&str; 3] = ["/usr/lib/wine/x86_64-windows", "/usr/lib/wine/i386-windows", "/usr/share/wine/nls"];

pub fn prefix(bottle: &Path) -> PathBuf {
    bottle.join(PREFIX)
}

fn drive_c(bottle: &Path) -> PathBuf {
    prefix(bottle).join("drive_c")
}

/// The bottle folder as `C:\Programs\<id>` inside its own `C:`: a bind of
/// the bottle onto itself, one level deep, so Wine finds programs, and their
/// working folders, on drive C.
pub fn bind_programs(id: &str) -> Result<(), String> {
    let bottle = inside(id);
    let c = drive_c(&bottle);
    if !c.is_dir() {
        // Not made yet (the first run of an install creates the prefix).
        return Ok(());
    }
    let target = c.join("Programs").join(id);
    fs::create_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    sys::mount(&bottle.to_string_lossy(), &target.to_string_lossy(), "", libc::MS_BIND, None)
}

/// A Windows path inside the bottle as a path in its sandbox.
pub fn to_unix(id: &str, win: &str) -> PathBuf {
    let win = win.trim();
    let bottle = inside(id);
    let rest: Vec<&str> = win.get(3..).unwrap_or("").split('\\').filter(|p| !p.is_empty()).collect();
    let letter = win.chars().next().unwrap_or('C').to_ascii_uppercase();
    let mut p = if letter == 'C' {
        drive_c(&bottle)
    } else {
        Path::new(transom_config::drives::VOLUMES).join(letter.to_string())
    };
    for part in rest {
        p.push(part);
    }
    p
}

/// Brings the person's view of the prefix up to date at each start (the
/// changes land in their layer): drive letters as they are now, and their
/// folders, where the bottle may see them, in the profile.
pub fn fix_up(plan: &Plan) {
    let bottle = inside(&plan.id);
    let pfx = prefix(&bottle);
    let dosdevices = pfx.join("dosdevices");
    if !dosdevices.is_dir() {
        return;
    }
    if let Ok(rd) = fs::read_dir(&dosdevices) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_ascii_lowercase();
            // d: to z:, and their raw devices (d::); C: stays.
            if n.len() >= 2 && n.as_bytes()[1] == b':' && n.as_bytes()[0] > b'c' && n.as_bytes()[0].is_ascii_lowercase() {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    for (letter, path) in &plan.drives {
        let _ = symlink(path, dosdevices.join(format!("{}:", letter.to_ascii_lowercase())));
    }
    let profile = drive_c(&bottle).join("users").join(USER);
    let whole = plan.permissions.folders.contains(&Folder::Home);
    for f in Folder::STANDARD {
        let at = profile.join(f.dir());
        let shown = whole || plan.permissions.folders.contains(&f);
        let target = plan.home.join(f.dir());
        let is_link = fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink());
        if shown {
            if is_link && fs::read_link(&at).is_ok_and(|t| t == target) {
                continue;
            }
            if is_link {
                let _ = fs::remove_file(&at);
            } else if at.is_dir() {
                // Keep anything the program saved there when it couldn't see
                // the real folder: rename it rather than lose it (file by
                // file when the layer can't rename the folder itself).
                let kept = profile.join(format!("{} (in this program)", f.dir()));
                if fs::remove_dir(&at).is_err() && fs::rename(&at, &kept).is_err() {
                    let _ = fs::create_dir_all(&kept);
                    if let Ok(rd) = fs::read_dir(&at) {
                        for e in rd.flatten() {
                            let _ = fs::rename(e.path(), kept.join(e.file_name()));
                        }
                    }
                    let _ = fs::remove_dir(&at);
                    let _ = fs::remove_dir(&kept);
                }
            }
            if let Some(p) = at.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = symlink(&target, &at);
        } else if is_link {
            let _ = fs::remove_file(&at);
            let _ = fs::create_dir_all(&at);
        } else {
            let _ = fs::create_dir_all(&at);
        }
    }
}

/// After `wineboot` has made a new prefix in `bottle` (outside the
/// sandbox, as its owner): no Z: drive (Wine's view of everything),
/// Direct3D through DXVK and VKD3D-Proton available, and the folder
/// `C:\Programs\<id>` is mounted on.
pub fn finish_new(bottle: &Path, id: &str) -> Result<(), String> {
    let pfx = prefix(bottle);
    let _ = fs::remove_file(pfx.join("dosdevices").join("z:"));
    let c = drive_c(bottle);
    // Wine copies its own DLLs and programs into C:\windows (some 330 MB);
    // links to the system's copies instead, as Proton does.
    link_same(&c.join("windows"));
    add_font_replacements(&pfx)?;
    add_font_files(&c);
    add_webview(&pfx, &c)?;
    fs::create_dir_all(c.join("Programs").join(id)).map_err(|e| e.to_string())?;
    // The profile's standard folders become links to the person's own when
    // the bottle runs. Wine fills some (Documents\My Music and the like);
    // emptied now, the person's layer can swap them for links.
    let profile = c.join("users").join(USER);
    for f in Folder::STANDARD {
        let at = profile.join(f.dir());
        if at.is_dir() && !fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = fs::remove_dir_all(&at);
            let _ = fs::create_dir(&at);
        }
    }
    for (dir, src32, src64) in [(DXVK, "x32", "x64"), (VKD3D, "x86", "x64")] {
        for (sub, into) in [(src64, "system32"), (src32, "syswow64")] {
            let Ok(rd) = fs::read_dir(Path::new(dir).join(sub)) else { continue };
            for e in rd.flatten() {
                let dest = c.join("windows").join(into).join(e.file_name());
                let _ = fs::remove_file(&dest);
                symlink(e.path(), &dest).map_err(|err| format!("{}: {err}", dest.display()))?;
            }
        }
    }
    // Made by this Wine build: no refresh needed until Wine changes.
    crate::refresh::write_stamp(&pfx, &crate::refresh::identity())
}

/// The folders Wine's update makes in the profile (Proton's: Downloads,
/// Music, Pictures, Templates and Videos inside Documents, and Screenshots
/// in Pictures), where the profile's folders aren't the person's own: in a
/// portable programs' base, and in a bottle that may not see them.
const UPDATE_FOLDERS: [(&str, &str); 6] = [("Documents", "Downloads"), ("Documents", "Music"), ("Documents", "Pictures"), ("Documents", "Templates"), ("Documents", "Videos"), ("Pictures", "Screenshots")];

/// Which of those folders are there now.
pub fn update_folders(pfx: &Path) -> Vec<bool> {
    let profile = pfx.join("drive_c").join("users").join(USER);
    UPDATE_FOLDERS.iter().map(|(f, sub)| fs::symlink_metadata(profile.join(f).join(sub)).is_ok()).collect()
}

/// After Wine's update: removes those it made (not there `before`) while
/// still empty. In a new prefix finish_new empties the folders instead; a
/// bottle in use may hold the program's own files there.
pub fn remove_update_folders(pfx: &Path, before: &[bool]) {
    let profile = pfx.join("drive_c").join("users").join(USER);
    for ((f, sub), was) in UPDATE_FOLDERS.iter().zip(before) {
        if !was {
            let _ = fs::remove_dir(profile.join(f).join(sub));
        }
    }
}

/// After Wine has brought a prefix up to date: the files it added to
/// C:\windows (DLLs new in this Wine build) become links to the system's
/// copies, as in a new prefix. The rest are links already, which Wine's
/// update leaves alone (they match its files).
pub fn relink_windows(pfx: &Path) {
    link_same(&pfx.join("drive_c").join("windows"));
}

/// The WebView2-compatible runtime, where WebView2 programs look for
/// Microsoft's: its DLL linked into the folder Microsoft's runtime would
/// have (named after its version), and that folder in the registry. Without
/// the runtime installed, nothing is done.
fn add_webview(pfx: &Path, c: &Path) -> Result<(), String> {
    let Ok(version) = fs::read_to_string(Path::new(WEBVIEW).join("version")) else { return Ok(()) };
    let version = version.trim();
    let folder = c.join("Program Files (x86)/Microsoft/EdgeWebView/Application").join(version).join("EBWebView");
    for arch in ["x64"] {
        let dir = folder.join(arch);
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let dest = dir.join("EmbeddedBrowserWebView.dll");
        let _ = fs::remove_file(&dest);
        symlink(Path::new(WEBVIEW).join(arch).join("EmbeddedBrowserWebView.dll"), &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    let reg = pfx.join("system.reg");
    let text = fs::read_to_string(&reg).map_err(|e| format!("{}: {e}", reg.display()))?;
    let value = format!("\"C:\\\\Program Files (x86)\\\\Microsoft\\\\EdgeWebView\\\\Application\\\\{version}\"");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut text = text;
    for key in WEBVIEW_KEYS {
        text = set_reg_values(&text, key, &[("EBWebView".to_string(), value.clone())], now);
    }
    fs::write(&reg, text).map_err(|e| format!("{}: {e}", reg.display()))
}

/// Windows fonts programs ask for by name, and the installed fonts that
/// stand in for them (the first five with the same letter widths). Wine
/// falls back to Segoe UI Symbol and Segoe UI Emoji (through their files in
/// FONT_FILES) for characters a program's font doesn't have, as Windows does.
const FONT_REPLACEMENTS: [(&str, &str); 7] = [
    ("Arial", "Liberation Sans"),
    ("Times New Roman", "Liberation Serif"),
    ("Courier New", "Liberation Mono"),
    ("Segoe UI", "Selawik"),
    ("Consolas", "Cascadia Mono"),
    ("Segoe UI Symbol", "DejaVu Sans"),
    ("Segoe UI Emoji", "Noto Emoji"),
];

/// Sets Wine's font replacements in a new prefix's user registry (Wine
/// isn't running: the file is read when it next starts). Wine's setup has
/// made the key already, with Proton's own (Segoe UI as Times New Roman).
fn add_font_replacements(pfx: &Path) -> Result<(), String> {
    let reg = pfx.join("user.reg");
    let text = fs::read_to_string(&reg).map_err(|e| format!("{}: {e}", reg.display()))?;
    let values: Vec<(String, String)> = FONT_REPLACEMENTS.iter().map(|(name, font)| (name.to_string(), format!("\"{font}\""))).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let text = set_reg_values(&text, "Software\\\\Wine\\\\Fonts\\\\Replacements", &values, now);
    fs::write(&reg, text).map_err(|e| format!("{}: {e}", reg.display()))
}

/// Inside the bottle as it starts (Wine isn't running in it, so its server
/// can't write the file back over the change): sets values in the
/// prefix's user.reg (the person's theme, Wine Mono's folder), if any
/// changed, beside it and then renamed into place, so a cut-off write
/// can't lose the registry. A prefix not made yet is left alone (Wine
/// makes it with its defaults; the values follow at the next start).
pub fn set_user_values(pfx: &Path, keys: &[(&str, Vec<(String, String)>)]) -> Result<(), String> {
    let reg = pfx.join("user.reg");
    let Ok(text) = fs::read_to_string(&reg) else { return Ok(()) };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut new = text.clone();
    for (key, values) in keys {
        new = set_reg_values(&new, key, values, now);
    }
    if new == text {
        return Ok(());
    }
    let tmp = pfx.join("user.reg.transom-new");
    fs::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, &reg).map_err(|e| format!("{}: {e}", reg.display()))
}

/// The values of a key in a registry file's text (`"name"=data` lines).
fn reg_values(text: &str, key: &str) -> Option<Vec<(String, String)>> {
    let header = format!("[{key}]").to_ascii_lowercase();
    let mut lines = text.lines();
    lines.by_ref().find(|l| l.to_ascii_lowercase().starts_with(&header))?;
    let mut v = Vec::new();
    for l in lines {
        if l.is_empty() || l.starts_with('[') {
            break;
        }
        if let Some(rest) = l.strip_prefix('"') {
            if let Some((name, data)) = rest.split_once("\"=") {
                v.push((name.to_string(), data.to_string()));
            }
        }
    }
    Some(v)
}

/// Takes a key out of a registry file's text.
fn remove_reg_key(text: &str, key: &str) -> String {
    let header = format!("[{key}]").to_ascii_lowercase();
    let mut out = Vec::new();
    let mut skipping = false;
    for l in text.lines() {
        if l.starts_with('[') {
            skipping = l.to_ascii_lowercase().starts_with(&header);
        } else if skipping && l.is_empty() {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push(l);
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Where the bottle's own colours wait while high contrast is on.
const SAVED_COLOURS: &str = "Software\\\\Transom\\\\Colors before high contrast";
const COLOURS: &str = "Control Panel\\\\Colors";

/// High contrast's colours in the bottle as it starts (R14), keeping its
/// own: Wine wrote them when it made the bottle, and its light style draws
/// with them (white menus). On, they are copied aside first (once) and
/// High Contrast Black's set; off, the copy is put back and dropped. A
/// bottle that never had high contrast is left as it is. (Taking the
/// colours away when it was turned off left Wine's built-in grey, the
/// classic Windows look: win-menus.)
pub fn set_user_colours(pfx: &Path, high_contrast: Option<&[(String, String)]>) -> Result<(), String> {
    let reg = pfx.join("user.reg");
    let Ok(text) = fs::read_to_string(&reg) else { return Ok(()) };
    let new = user_colours(&text, high_contrast);
    if new == text {
        return Ok(());
    }
    let tmp = pfx.join("user.reg.transom-new");
    fs::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, &reg).map_err(|e| format!("{}: {e}", reg.display()))
}

fn user_colours(text: &str, high_contrast: Option<&[(String, String)]>) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let saved = reg_values(text, SAVED_COLOURS);
    match (high_contrast, saved) {
        (Some(colours), saved) => {
            let mut t = text.to_string();
            if saved.is_none() {
                let own = reg_values(text, COLOURS).unwrap_or_default();
                t = set_reg_values(&t, SAVED_COLOURS, &own, now);
            }
            set_reg_values(&t, COLOURS, colours, now)
        }
        (None, Some(own)) => {
            let t = set_reg_values(text, COLOURS, &own, now);
            remove_reg_key(&t, SAVED_COLOURS)
        }
        (None, None) => text.to_string(),
    }
}

/// Where Wine Mono (the wine-mono package: the .NET Framework for Windows
/// programs) is.
const WINE_MONO: &str = "/usr/share/wine/mono";
/// Where Wine looks for it first (as written in Wine's registry files).
const MONO_KEY: &str = r"Software\\Wine\\Mono";

/// Wine Mono's folder, by its Linux path, where Wine looks first
/// (`HKCU\Software\Wine\Mono`, `RuntimePath`). Otherwise Wine looks for
/// it under /usr/share/wine/mono only through a drive letter, and bottles
/// have no drive for the system's folders (no Z:): Wine didn't find it,
/// and bringing a bottle up to date (refresh.rs) put up Wine Mono's
/// download window and waited for it. None without Wine Mono.
pub fn mono_values() -> Vec<(&'static str, Vec<(String, String)>)> {
    let Ok(rd) = fs::read_dir(WINE_MONO) else { return Vec::new() };
    let mut dirs: Vec<String> = rd.flatten().filter(|e| e.path().join("bin").is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("wine-mono-")).collect();
    dirs.sort();
    match dirs.last() {
        Some(d) => vec![(MONO_KEY, vec![("RuntimePath".to_string(), mono_path_data(&format!("{WINE_MONO}/{d}")))])],
        None => Vec::new(),
    }
}

/// A Linux folder as a Windows `\\?\unix\...` path, as a string value
/// in Wine's registry file format (each backslash doubled, quoted).
fn mono_path_data(unix: &str) -> String {
    let win = format!(r"\\?\unix{}", unix.replace('/', "\\"));
    format!("\"{}\"", win.replace('\\', "\\\\"))
}

/// Sets values (name, data in Wine's registry file format) in a key of a
/// registry file's text, replacing values of the same name; adds the key
/// (stamped `now`) if the file hasn't got it.
pub(crate) fn set_reg_values(text: &str, key: &str, values: &[(String, String)], now: u64) -> String {
    let header = format!("[{key}]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = match lines.iter().position(|l| l.to_ascii_lowercase().starts_with(&header.to_ascii_lowercase())) {
        Some(i) => i,
        None => {
            if lines.last().is_some_and(|l| !l.is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("{header} {now}"));
            lines.len() - 1
        }
    };
    // The key's lines run to the next blank line or key.
    let mut end = at + 1;
    while end < lines.len() && !lines[end].is_empty() && !lines[end].starts_with('[') {
        end += 1;
    }
    let names: Vec<String> = values.iter().map(|(n, _)| format!("\"{}\"=", n.to_ascii_lowercase())).collect();
    // A replaced value goes with the lines it continues on (Wine wraps long
    // hex values, ending each line but the last with a backslash).
    let mut section: Vec<String> = Vec::new();
    let mut dropping = false;
    for l in &lines[at + 1..end] {
        if dropping {
            dropping = l.ends_with('\\');
            continue;
        }
        if names.iter().any(|n| l.to_ascii_lowercase().starts_with(n)) {
            dropping = l.ends_with('\\');
            continue;
        }
        section.push(l.clone());
    }
    // An empty value takes the value away (high contrast turned off, theme.rs).
    section.extend(values.iter().filter(|(_, d)| !d.is_empty()).map(|(n, d)| format!("\"{n}\"={d}")));
    lines.splice(at + 1..end, section);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Windows' font files, by the names programs open them by (games and
/// PDF writers read them directly), and the installed fonts in /usr/share/fonts
/// that stand in for them. Selawik has no italics; Cascadia Mono's one file
/// holds every weight.
const FONT_FILES: [(&str, &str); 25] = [
    ("segoeui.ttf", "selawik/selawk.ttf"),
    ("segoeuib.ttf", "selawik/selawkb.ttf"),
    ("segoeuil.ttf", "selawik/selawkl.ttf"),
    ("segoeuisl.ttf", "selawik/selawksl.ttf"),
    ("seguisb.ttf", "selawik/selawksb.ttf"),
    ("arial.ttf", "liberation/LiberationSans-Regular.ttf"),
    ("arialbd.ttf", "liberation/LiberationSans-Bold.ttf"),
    ("ariali.ttf", "liberation/LiberationSans-Italic.ttf"),
    ("arialbi.ttf", "liberation/LiberationSans-BoldItalic.ttf"),
    ("times.ttf", "liberation/LiberationSerif-Regular.ttf"),
    ("timesbd.ttf", "liberation/LiberationSerif-Bold.ttf"),
    ("timesi.ttf", "liberation/LiberationSerif-Italic.ttf"),
    ("timesbi.ttf", "liberation/LiberationSerif-BoldItalic.ttf"),
    ("cour.ttf", "liberation/LiberationMono-Regular.ttf"),
    ("courbd.ttf", "liberation/LiberationMono-Bold.ttf"),
    ("couri.ttf", "liberation/LiberationMono-Italic.ttf"),
    ("courbi.ttf", "liberation/LiberationMono-BoldItalic.ttf"),
    ("consola.ttf", "cascadia-code/CascadiaMono.ttf"),
    ("consolab.ttf", "cascadia-code/CascadiaMono.ttf"),
    ("consolai.ttf", "cascadia-code/CascadiaMonoItalic.ttf"),
    ("consolaz.ttf", "cascadia-code/CascadiaMonoItalic.ttf"),
    ("seguisym.ttf", "dejavu/DejaVuSans.ttf"),
    ("seguiemj.ttf", "noto-emoji/NotoEmoji.ttf"),
    ("cascadiamono.ttf", "cascadia-code/CascadiaMono.ttf"),
    ("cascadiacode.ttf", "cascadia-code/CascadiaCode.ttf"),
];

/// Links Windows' font file names in C:\windows\Fonts to their stand-ins,
/// where Wine hasn't put a file of that name.
fn add_font_files(c: &Path) {
    let fonts = c.join("windows").join("Fonts");
    let _ = fs::create_dir_all(&fonts);
    for (name, file) in FONT_FILES {
        let target = Path::new("/usr/share/fonts").join(file);
        let at = fonts.join(name);
        if target.is_file() && fs::symlink_metadata(&at).is_err() {
            let _ = symlink(&target, &at);
        }
    }
}

/// Replaces each file under `dir` that is the same as one of Wine's own
/// files of that name (64-bit, 32-bit, or its locale data) with a link to it.
fn link_same(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            link_same(&e.path());
            continue;
        }
        if !t.is_file() {
            continue;
        }
        let name = e.file_name().to_ascii_lowercase();
        let Ok(len) = e.metadata().map(|m| m.len()) else { continue };
        let mut mine = None;
        for lib in WINE_FILES {
            let ours = Path::new(lib).join(&name);
            if fs::metadata(&ours).is_ok_and(|m| m.len() == len) {
                let mine = mine.get_or_insert_with(|| fs::read(e.path()).ok());
                if mine.is_some() && *mine == fs::read(&ours).ok() {
                    let _ = fs::remove_file(e.path());
                    let _ = symlink(&ours, e.path());
                    break;
                }
            }
        }
    }
}

/// The DLL load order for Direct3D: DXVK's and VKD3D-Proton's DLLs, or
/// Wine's own (OpenGL).
pub fn d3d_overrides(dxvk: bool) -> &'static str {
    if dxvk { "d3d8,d3d9,d3d10core,d3d11,dxgi,d3d12,d3d12core=n,b" } else { "d3d8,d3d9,d3d10core,d3d11,dxgi,d3d12,d3d12core=b" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(name: &str, data: &str) -> (String, String) {
        (name.to_string(), data.to_string())
    }

    #[test]
    fn reg_values_replace_within_the_key() {
        let text = "WINE REGISTRY Version 2\n\n[Software\\\\Wine\\\\Fonts\\\\Replacements] 1\n#time=1\n\"Palatino Linotype\"=\"Times New Roman\"\n\"Segoe UI\"=\"Times New Roman\"\n\n[Software\\\\Wine\\\\Other] 1\n\"Segoe UI\"=\"x\"\n";
        let out = set_reg_values(text, "Software\\\\Wine\\\\Fonts\\\\Replacements", &[v("segoe ui", "\"Selawik\""), v("Arial", "\"Liberation Sans\"")], 9);
        assert_eq!(
            out,
            "WINE REGISTRY Version 2\n\n[Software\\\\Wine\\\\Fonts\\\\Replacements] 1\n#time=1\n\"Palatino Linotype\"=\"Times New Roman\"\n\"segoe ui\"=\"Selawik\"\n\"Arial\"=\"Liberation Sans\"\n\n[Software\\\\Wine\\\\Other] 1\n\"Segoe UI\"=\"x\"\n"
        );
    }

    #[test]
    fn mono_folder_by_its_linux_path() {
        // \\?\unix\usr\share\wine\mono\wine-mono-10.4.1, each backslash
        // doubled in the file.
        assert_eq!(mono_path_data("/usr/share/wine/mono/wine-mono-10.4.1"), r#""\\\\?\\unix\\usr\\share\\wine\\mono\\wine-mono-10.4.1""#);
    }

    #[test]
    fn webview_keys_are_in_wine_file_form() {
        // Each separator doubled, as Wine's registry files write them (a
        // single one is read as an escape, and the key isn't found).
        for key in WEBVIEW_KEYS.iter().chain([&MONO_KEY]) {
            assert!(key.starts_with("Software\\\\") && !key.replace("\\\\", "").contains('\\'), "{key}");
        }
    }

    #[test]
    fn reg_values_replace_wrapped_ones_whole() {
        // As Wine writes a long hex value: wrapped, each line but the last
        // ending with a backslash.
        let text = "[Software\\\\Accent] 1\n\"AccentPalette\"=hex:ff,d3,ba,00,ff,b2,88,00,ff,93,58,00,ff,6b,1a,00,be,50,13,\\\n  00,8c,3b,0e,00,50,21,08,\\\n  00,50,21,08,00\n\"StartColorMenu\"=dword:ff1350be\n";
        let out = set_reg_values(text, "Software\\\\Accent", &[v("AccentPalette", "hex:01,02")], 9);
        assert_eq!(out, "[Software\\\\Accent] 1\n\"StartColorMenu\"=dword:ff1350be\n\"AccentPalette\"=hex:01,02\n");
    }

    #[test]
    fn update_folders_go_if_new_and_empty() {
        let dir = std::env::temp_dir().join(format!("transom-update-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let docs = dir.join("drive_c/users/User/Documents");
        fs::create_dir_all(docs.join("Music")).unwrap();
        fs::write(docs.join("Music/song.txt"), "").unwrap();
        let before = update_folders(&dir);
        assert_eq!(before, vec![false, true, false, false, false, false]);
        // What Wine's update made: Videos (empty), Templates (with a file),
        // Pictures\Screenshots (empty).
        fs::create_dir_all(docs.join("Videos")).unwrap();
        fs::create_dir_all(docs.join("Templates")).unwrap();
        fs::write(docs.join("Templates/t.txt"), "").unwrap();
        fs::create_dir_all(dir.join("drive_c/users/User/Pictures/Screenshots")).unwrap();
        remove_update_folders(&dir, &before);
        assert!(!docs.join("Videos").exists());
        assert!(docs.join("Templates/t.txt").exists());
        assert!(docs.join("Music/song.txt").exists());
        assert!(!dir.join("drive_c/users/User/Pictures/Screenshots").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reg_values_add_a_missing_key() {
        let out = set_reg_values("WINE REGISTRY Version 2\n", "Software\\\\Wine\\\\Fonts\\\\Replacements", &[v("Arial", "\"Liberation Sans\"")], 9);
        assert_eq!(out, "WINE REGISTRY Version 2\n\n[Software\\\\Wine\\\\Fonts\\\\Replacements] 9\n\"Arial\"=\"Liberation Sans\"\n");
    }
}

#[cfg(test)]
mod colour_tests {
    use super::*;

    #[test]
    fn high_contrast_keeps_and_restores_own_colours() {
        let start = "WINE REGISTRY Version 2\n\n[Control Panel\\\\Colors] 1\n\"Menu\"=\"255 255 255\"\n\"Window\"=\"255 255 255\"\n\n[Other] 1\n\"A\"=\"b\"\n";
        let hc = vec![("Menu".to_string(), "\"0 0 0\"".to_string()), ("Window".to_string(), "\"0 0 0\"".to_string())];
        let on = user_colours(start, Some(&hc));
        assert!(on.contains("\"Menu\"=\"0 0 0\""), "{on}");
        assert!(on.contains("Colors before high contrast"), "{on}");
        // On again: the saved copy is the bottle's own, not high contrast's.
        let again = user_colours(&on, Some(&hc));
        assert_eq!(reg_values(&again, SAVED_COLOURS).unwrap(), vec![("Menu".to_string(), "\"255 255 255\"".to_string()), ("Window".to_string(), "\"255 255 255\"".to_string())]);
        let off = user_colours(&again, None);
        assert!(off.contains("\"Menu\"=\"255 255 255\""), "{off}");
        assert!(!off.contains("Colors before high contrast"), "{off}");
        assert!(off.contains("[Other] 1"), "{off}");
        // Never on: untouched.
        assert_eq!(user_colours(start, None), start);
    }
}

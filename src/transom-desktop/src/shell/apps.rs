//! The installed apps: freedesktop `.desktop` files from Transom itself,
//! the user's own (`~/.local/share/applications`) and Flatpak's exports,
//! and the Windows programs in bottles (`C:\Programs\<app>\app.ini`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct App {
    /// The file name without `.desktop` (transom-notepad).
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub keywords: Vec<String>,
    pub wm_class: Option<String>,
    pub terminal: bool,
    pub mime: Vec<String>,
}

/// Folders holding `applications/`, `icons/` and so on, most important first.
/// When the person's own app entries (`~/.local/share/applications`) last
/// changed: the folder's time, which a new, removed or replaced entry
/// moves (Jalousie replaces a site app's entry to change its icon).
pub fn own_entries_changed() -> Option<std::time::SystemTime> {
    std::fs::metadata(own_entries_dir()?).and_then(|m| m.modified()).ok()
}

/// The person's own app entries' folder (none for a limited account, whose
/// own entries aren't shown).
pub fn own_entries_dir() -> Option<PathBuf> {
    if crate::fsview::installed_only_me() {
        return None;
    }
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| crate::fsview::home().join(".local/share"));
    Some(base.join("applications"))
}

pub fn data_dirs() -> Vec<PathBuf> {
    let home = crate::fsview::home();
    let mut v = Vec::new();
    // A limited account's own entries could name anything (R13): only the
    // system's and those installed for everyone.
    if !crate::fsview::installed_only_me() {
        v.push(std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share")));
        v.push(home.join(".local/share/flatpak/exports/share"));
    }
    v.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    // What Transom shows only now (the installer, on the live disc).
    v.push(PathBuf::from("/run/transom/share"));
    let sys = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let sys: Vec<&str> = if sys.is_empty() { vec!["/usr/local/share", "/usr/share"] } else { sys.split(':').collect() };
    v.extend(sys.into_iter().filter(|s| !s.is_empty()).map(PathBuf::from));
    let mut seen = Vec::new();
    v.retain(|p| {
        let keep = !seen.contains(p);
        seen.push(p.clone());
        keep
    });
    v
}

/// Every app that asks to be shown, by name. A file in an earlier folder
/// hides one of the same name in a later one (so users can override).
pub fn load() -> Vec<App> {
    let mut found: HashMap<String, App> = HashMap::new();
    let mut hidden: Vec<String> = Vec::new();
    for dir in data_dirs() {
        let Ok(rd) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "desktop") {
                continue;
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if found.contains_key(&id) || hidden.contains(&id) {
                continue;
            }
            match parse(&path, &id) {
                Some(Some(a)) => {
                    found.insert(id, a);
                }
                Some(None) => hidden.push(id),
                None => {}
            }
        }
    }
    let mut v: Vec<App> = found.into_values().collect();
    // Terminal is a shell: never for a limited account (R13).
    if crate::fsview::installed_only_me() {
        v.retain(|a| a.id != "transom-terminal");
    }
    v.extend(bottles());
    v.sort_by(|a, b| crate::fsview::natural_cmp(&a.name, &b.name));
    v
}

/// The Windows programs installed in bottles. Wine names their windows
/// after the exe (`game.exe`), which is how the taskbar knows them.
fn bottles() -> Vec<App> {
    transom_config::bottle::list()
        .into_iter()
        .flatten()
        .flat_map(|b| {
            let exe = b.exe.rsplit('\\').next().unwrap_or("").to_lowercase();
            let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
            let icon = transom_config::bottle::dir(&b.id).join(transom_config::bottle::ICON).to_string_lossy().into_owned();
            // The folder's other windowed programs (Quill's qupid), each its own entry.
            let others: Vec<App> = transom_config::bottle::other_programs(&b.id, &b.exe)
                .into_iter()
                .map(|other| {
                    let stem = other.rsplit_once('.').map_or(other.as_str(), |(s, _)| s).to_string();
                    App {
                        id: format!("bottle.{}.{}", b.id, stem.to_lowercase()),
                        name: stem.clone(),
                        exec: format!("transom-bottle run {} --exe {}", quoted(&b.id), quoted(&format!("C:\\Programs\\{}\\{}", b.id, other))),
                        icon: icon.clone(),
                        keywords: vec!["Windows".into(), b.name.clone()],
                        wm_class: Some(other.to_lowercase()),
                        terminal: false,
                        mime: Vec::new(),
                    }
                })
                .collect();
            std::iter::once(App {
                id: format!("bottle.{}", b.id),
                name: b.name.clone(),
                exec: format!("transom-bottle run \"{}\"", b.id.replace('\\', "\\\\").replace('"', "\\\"")),
                icon: transom_config::bottle::dir(&b.id).join(transom_config::bottle::ICON).to_string_lossy().into_owned(),
                keywords: vec!["Windows".into()],
                wm_class: Some(exe),
                terminal: false,
                mime: Vec::new(),
            })
            .chain(others)
        })
        .collect()
}

/// Some(None) for an entry that hides itself (NoDisplay, Hidden).
fn parse(path: &Path, id: &str) -> Option<Option<App>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut kv: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            kv.entry(k.trim().to_string()).or_insert_with(|| v.trim().to_string());
        }
    }
    if kv.get("Type").map(String::as_str) != Some("Application") {
        return None;
    }
    let yes = |k: &str| kv.get(k).is_some_and(|v| v == "true");
    if yes("NoDisplay") || yes("Hidden") {
        return Some(None);
    }
    let list = |k: &str| kv.get(k).map(|v| v.split(';').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
    // English (Australian) names are preferred where a file has them.
    let name = kv.get("Name[en_AU]").or_else(|| kv.get("Name[en_GB]")).or_else(|| kv.get("Name")).cloned()?;
    let exec = kv.get("Exec").cloned()?;
    Some(Some(App {
        id: id.to_string(),
        name,
        exec,
        icon: kv.get("Icon").cloned().unwrap_or_default(),
        keywords: list("Keywords"),
        wm_class: kv.get("StartupWMClass").cloned(),
        terminal: yes("Terminal"),
        mime: list("MimeType"),
    }))
}

/// The command line from an Exec value, with the file (if any) put where
/// the entry asks for one. Quoting follows the desktop entry rules.
pub fn command(exec: &str, file: Option<&str>) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut has = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                has = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' if !quoted => {
                if has || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            _ => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        args.push(cur);
    }
    let mut out = Vec::new();
    for a in args {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                if let Some(f) = file {
                    out.push(f.to_string());
                }
            }
            "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => out.push(a.replace("%%", "%")),
        }
    }
    out
}

/// Starts an app (with a file, for "open with").
pub fn launch(app: &App, file: Option<&str>) -> std::io::Result<()> {
    let mut argv = command(&app.exec, file);
    if argv.is_empty() {
        return Err(std::io::Error::other("the app has no command"));
    }
    if app.terminal {
        argv.splice(0..0, ["transom-terminal".to_string(), "--".to_string()]);
    }
    let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    transom_ui::spawn(&argv[0], &args)?;
    super::toplevels::launching();
    Ok(())
}

/// Starts an app on the discrete GPU of a hybrid laptop, through
/// `transom run-on discrete` (PRIME render offload).
pub fn launch_discrete(app: &App) -> std::io::Result<()> {
    let mut argv = command(&app.exec, None);
    if argv.is_empty() {
        return Err(std::io::Error::other("the app has no command"));
    }
    argv.splice(0..0, ["run-on".to_string(), "discrete".to_string()]);
    let args: Vec<&str> = argv.iter().map(String::as_str).collect();
    transom_ui::spawn("transom", &args)?;
    super::toplevels::launching();
    Ok(())
}

/// Where an app's icon file is: Transom's own apps draw theirs from the
/// program itself (None here); others come from the icon theme.
pub fn icon_path(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let p = Path::new(name);
    if p.is_absolute() {
        return p.exists().then(|| p.to_path_buf());
    }
    const SIZES: [&str; 8] = ["48x48", "64x64", "scalable", "32x32", "128x128", "256x256", "24x24", "512x512"];
    for dir in data_dirs() {
        for size in SIZES {
            for ext in ["png", "svg"] {
                let f = dir.join(format!("icons/hicolor/{size}/apps/{name}.{ext}"));
                if f.exists() {
                    return Some(f);
                }
            }
        }
        for ext in ["png", "svg"] {
            let f = dir.join(format!("pixmaps/{name}.{ext}"));
            if f.exists() {
                return Some(f);
            }
        }
    }
    None
}

/// How well an app matches what was typed (higher is better; 0 is no match).
pub fn score(app: &App, query: &str) -> u32 {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return 0;
    }
    let name = app.name.to_lowercase();
    if name == q {
        return 100;
    }
    if name.starts_with(&q) {
        return 80;
    }
    if name.split_whitespace().any(|w| w.starts_with(&q)) {
        return 60;
    }
    if app.keywords.iter().any(|k| k.to_lowercase().starts_with(&q)) {
        return 40;
    }
    if name.contains(&q) || app.id.to_lowercase().contains(&q) {
        return 20;
    }
    0
}

/// Whether a window (by its app id or X11 class) belongs to an app.
pub fn owns_window(app: &App, app_id: &str) -> bool {
    let a = app_id.to_lowercase();
    if a.is_empty() {
        return false;
    }
    app.id.to_lowercase() == a
        || app.wm_class.as_ref().is_some_and(|c| c.to_lowercase() == a)
        || app.id.to_lowercase().rsplit('.').next() == Some(a.as_str())
        || app.name.to_lowercase() == a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_lines() {
        assert_eq!(command("transom-notepad %f", Some("/a b.txt")), ["transom-notepad", "/a b.txt"]);
        assert_eq!(command("transom-notepad %f", None), ["transom-notepad"]);
        assert_eq!(command(r#""/opt/My App/run" --x %U"#, None), ["/opt/My App/run", "--x"]);
        assert_eq!(command("flatpak run com.valvesoftware.Steam %u", None), ["flatpak", "run", "com.valvesoftware.Steam"]);
    }
}

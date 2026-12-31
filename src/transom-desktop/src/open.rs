//! Opening a file or folder with the right program, as double-clicking
//! does on Windows.

use std::path::Path;

/// The MIME type for common extensions (enough to choose a program).
pub fn mime_of(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "txt" | "log" | "ini" | "conf" | "cfg" | "md" | "nfo" | "diz" | "bat" | "cmd" | "ps1" | "sh" | "rs" | "c" | "h" | "py" | "js" | "css" | "sas" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "htm" | "html" => "text/html",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "wav" => "audio/x-wav",
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "webm" => "video/webm",
        "zip" => "application/zip",
        "exe" | "msi" => "application/x-ms-dos-executable",
        // Quill scripts: Transom's own scripting language (quill).
        "qll" => "text/x-quill",
        // SQLite databases: qupid's (Quill's database designer).
        "sl3" | "sqlite" | "sqlite3" | "db3" => "application/vnd.sqlite3",
        // Anything else: the freedesktop database (LibreOffice's .odt ...).
        _ => glob_type(&ext).unwrap_or("application/octet-stream"),
    }
}

/// The type of an extension the list above doesn't have, from the
/// freedesktop file-type database: shared-mime-info's `globs2` (the
/// system's), and the types apps add (`mime/packages/*.xml`, Flatpak apps'
/// among them), read once. Transom knew only its own short list before,
/// so double-clicking a LibreOffice document opened nothing.
fn glob_type(ext: &str) -> Option<&'static str> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static MAP: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    if ext.is_empty() {
        return None;
    }
    MAP.get_or_init(load_globs).get(ext).copied()
}

fn load_globs() -> std::collections::HashMap<String, &'static str> {
    use std::collections::HashMap;
    let mut names: HashMap<String, &'static str> = HashMap::new();
    let mut intern = |t: &str| -> &'static str {
        if let Some(s) = names.get(t) {
            return s;
        }
        let s: &'static str = Box::leak(t.to_string().into_boxed_str());
        names.insert(t.to_string(), s);
        s
    };
    let mut map: HashMap<String, &'static str> = HashMap::new();
    // A simple "*.ext" pattern's extension, lower case.
    let ext_of = |pat: &str| -> Option<String> {
        let e = pat.strip_prefix("*.")?;
        (!e.is_empty() && !e.contains(['*', '?', '[', '/'])).then(|| e.to_lowercase())
    };
    // Earlier folders win (the person's own, then Flatpak's, then the system's).
    for dir in crate::shell::apps::data_dirs() {
        let mime = dir.join("mime");
        if let Ok(text) = std::fs::read_to_string(mime.join("globs2")) {
            // weight:type:pattern[:flags], highest weight first.
            for line in text.lines().filter(|l| !l.starts_with('#')) {
                let mut f = line.splitn(4, ':');
                let (_, Some(t), Some(pat)) = (f.next(), f.next(), f.next()) else { continue };
                if let Some(e) = ext_of(pat) {
                    if !map.contains_key(&e) {
                        let t = intern(t);
                        map.insert(e, t);
                    }
                }
            }
        }
        let Ok(rd) = std::fs::read_dir(mime.join("packages")) else { continue };
        for entry in rd.flatten() {
            let Ok(xml) = std::fs::read_to_string(entry.path()) else { continue };
            let mut current: Option<&'static str> = None;
            for part in xml.split('<') {
                if let Some(rest) = part.strip_prefix("mime-type ") {
                    current = attr(rest, "type").map(|t| intern(&t));
                } else if let Some(rest) = part.strip_prefix("glob ") {
                    if let (Some(t), Some(e)) = (current, attr(rest, "pattern").and_then(|p| ext_of(&p))) {
                        map.entry(e).or_insert(t);
                    }
                }
            }
        }
    }
    map
}

/// An XML attribute's value (name="value").
fn attr(tag: &str, name: &str) -> Option<String> {
    let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

/// Whether an argument is a web address (or another address with a
/// scheme), not a file.
pub fn is_url(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else { return false };
    scheme.len() >= 2 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && (rest.starts_with("//") || scheme.eq_ignore_ascii_case("mailto"))
}

/// Opens an address with the app that takes its scheme (the web browser,
/// Jalousie, for http and https: `x-scheme-handler/http` in its desktop
/// file). A `file://` address opens as its file does.
pub fn open_url(url: &str) -> Result<(), String> {
    // Inside a bottle (a program there ran `xdg-open`): only the desktop,
    // outside, opens it.
    if std::env::var_os("TRANSOM_BOTTLE").is_some() {
        let ok = std::process::Command::new("transom-bottle").args(["link", url]).status().map_err(|e| e.to_string())?.success();
        return if ok { Ok(()) } else { Err("the desktop didn't take the address".into()) };
    }
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    if scheme == "file" {
        let path = url.trim_start_matches("file://");
        return open(std::path::Path::new(&percent_decode(path)));
    }
    let mime = format!("x-scheme-handler/{scheme}");
    let apps = crate::shell::apps::load();
    // mail: links (R13): the person's webmail page when they set one, which
    // wins over an installed mail app; else the app that takes them.
    if scheme == "mailto" {
        let web = transom_ui::desktop().mail_web;
        if !web.is_empty() {
            let to = url.split_once(':').map(|(_, r)| r).unwrap_or("");
            let page = if web.contains("%s") { web.replace("%s", &percent_encode(to)) } else { web };
            return open_url(&page);
        }
    }
    match apps.iter().find(|a| a.mime.iter().any(|m| *m == mime)) {
        Some(app) => crate::shell::apps::launch(app, Some(url)).map_err(|e| e.to_string()),
        None if scheme == "mailto" => Err("No mail app opens mail links: install one (Thunderbird, in Software), or set your webmail page in Settings, Personalise.".into()),
        None => Err(format!("no app opens {scheme}: addresses")),
    }
}

/// Asks for the busy pointer: directly in the shell, else through it.
fn busy(seconds: u32) {
    if std::env::args().next().is_some_and(|a| a.ends_with("transom-shell")) {
        crate::shell::toplevels::launching_for(seconds);
    } else {
        crate::shell::toplevels::launching_elsewhere(seconds);
    }
}

/// An address for a web page's query (mail links' recipients and the like).
fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Opens a path: folders in File Explorer, text in Notepad, anything else
/// with the first installed app that says it handles that type. Files no
/// app takes are shown in their folder.
/// Installs a Windows program for everyone (File Explorer's Install, and
/// installers), in a Terminal window that shows how it goes.
pub fn install(path: &Path) -> Result<(), String> {
    let s = path.to_string_lossy().into_owned();
    transom_ui::spawn("transom-terminal", &["--", "env", "TRANSOM_BOTTLE_PAUSE=1", "transom-bottle", "install", &s]).map_err(|e| e.to_string())
}

pub fn open(path: &Path) -> Result<(), String> {
    let s = path.to_string_lossy().into_owned();
    // An archive opens as a folder in File Explorer (R14), as on Windows.
    if path.is_dir() || crate::archive::is_archive(path) {
        return transom_ui::spawn("transom-explorer", &[&s]).map_err(|e| e.to_string());
    }
    let mime = mime_of(path);
    // The busy pointer until its window appears (R13): a Windows program
    // can take a while (its bottle refreshed after an update), others less.
    busy(if mime == "application/x-ms-dos-executable" || !transom_config::bottle::file_types_for(&crate::fsview::home(), path).is_empty() { 45 } else { 10 });
    if mime == "application/x-ms-dos-executable" {
        // A program in a bottle starts at once. An installer installs, in a
        // Terminal window that shows how it goes (design 5.1). Any other
        // program runs where it is, without installing (as Windows runs it;
        // File Explorer's right-click offers Install): in the Terminal only
        // the first time, while the shared base is made (about a minute).
        if transom_config::bottle::owning(path).is_some() {
            return transom_ui::spawn("transom-bottle", &["open", &s]).map_err(|e| e.to_string());
        }
        if transom_config::bottle::is_installer(path) {
            return install(path);
        }
        // A limited account (R13): transom-bottle refuses and says why.
        if crate::fsview::installed_only_me() {
            return transom_ui::spawn("transom-bottle", &["portable", &s]).map_err(|e| e.to_string());
        }
        if transom_config::bottle::portable_ready(&crate::fsview::home()) {
            return transom_ui::spawn("transom-bottle", &["portable", &s]).map_err(|e| e.to_string());
        }
        return transom_ui::spawn("transom-terminal", &["--", "env", "TRANSOM_BOTTLE_PAUSE=1", "transom-bottle", "portable-prepare", &s]).map_err(|e| e.to_string());
    }
    // Video and music in Media Player (R14), as Windows' default; other
    // players (a Windows program's, a Flatpak's) are in Open with.
    if crate::media::is_media(path) {
        return transom_ui::spawn("transom-media", &[&s]).map_err(|e| e.to_string());
    }
    if mime == "text/plain" || mime == "text/csv" || mime == "application/json" || mime == "application/xml" {
        return transom_ui::spawn("transom-notepad", &[&s]).map_err(|e| e.to_string());
    }
    // A type a Transom program claims (Quill for Transom's .qll) is its,
    // before any Windows program's registration: uninstalling Windows Quill
    // leaves .qll working (the migration in docs/bottles.md).
    if mime != "application/octet-stream" {
        if let Some(app) = crate::shell::apps::load().into_iter().find(|a| a.mime.iter().any(|m| m == mime)) {
            return crate::shell::apps::launch(&app, Some(&s)).map_err(|e| e.to_string());
        }
    }
    // A type a Windows program registered: its default action, in its bottle.
    if !transom_config::bottle::file_types_for(&crate::fsview::home(), path).is_empty() {
        return transom_ui::spawn("transom-bottle", &["verb", &s]).map_err(|e| e.to_string());
    }
    // Pictures in Photos (Transom's own viewer), as Windows opens them.
    if matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/bmp" | "image/webp") {
        return transom_ui::spawn("transom-photos", &[&s]).map_err(|e| e.to_string());
    }
    let apps = crate::shell::apps::load();
    if let Some(app) = apps.iter().find(|a| a.mime.iter().any(|m| m == mime)) {
        return crate::shell::apps::launch(app, Some(&s)).map_err(|e| e.to_string());
    }
    let parent = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "/".into());
    transom_ui::spawn("transom-explorer", &[&parent]).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert!(is_url("https://example.com/x"));
        assert!(is_url("http://10.0.2.2:8079/page"));
        assert!(is_url("mailto:someone@example.com"));
        assert!(is_url("file:///users/robin/a.html"));
        assert!(!is_url("/users/robin/a.html"));
        assert!(!is_url("C:\\Programs\\x.exe"));
        assert!(!is_url("notes.txt"));
        assert_eq!(percent_decode("/a%20b/c%23.html"), "/a b/c#.html");
        assert_eq!(percent_decode("/50%"), "/50%");
    }
}

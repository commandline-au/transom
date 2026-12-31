//! Flatpak apps installed for everyone (design 3.3 and 5.2; roadmap step
//! 10): authd runs `flatpak --system` itself, as Flatpak's own system
//! helper would (Transom has no polkit). Installing for oneself
//! (`flatpak --user`) needs no authorisation.

use std::process::Command;

const FLATPAK: &str = "/usr/bin/flatpak";

/// A remote's name: letters, digits, `-` and `_`.
pub fn valid_remote(s: &str) -> bool {
    // Not starting with '-': flatpak would read it as an option.
    !s.is_empty() && s.len() <= 64 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

/// An app's ID or ref (`org.videolan.VLC`, `app/org.videolan.VLC/x86_64/stable`).
pub fn valid_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c))
}

/// A remote's address: a repository or a .flatpakrepo file, over https
/// (http, or a folder with file://, only with `unsigned`: a local
/// repository, such as a test's).
pub fn valid_url(s: &str, unsigned: bool) -> bool {
    !s.contains(char::is_whitespace) && s.len() <= 2048 && (s.starts_with("https://") || (unsigned && (s.starts_with("http://") || s.starts_with("file:///"))))
}

fn run(args: &[&str]) -> Result<String, String> {
    let out = Command::new(FLATPAK).args(args).env("LANG", "en_AU.UTF-8").output().map_err(|e| format!("flatpak: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let text = text.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n");
    if out.status.success() { Ok(text) } else { Err(if text.is_empty() { format!("flatpak ended with {}", out.status) } else { text }) }
}

pub fn remote_add(name: &str, url: &str, unsigned: bool) -> Result<String, String> {
    let mut args = vec!["--system", "remote-add", "--if-not-exists"];
    if url.ends_with(".flatpakrepo") {
        args.push("--from");
    }
    if unsigned {
        args.push("--no-gpg-verify");
    }
    args.extend([name, url]);
    run(&args)?;
    Ok(format!("Added the Flatpak repository '{name}' for everyone{}.", if unsigned { " (its signatures aren't checked)" } else { "" }))
}

pub fn install(remote: &str, app: &str) -> Result<String, String> {
    let text = run(&["--system", "install", "-y", "--noninteractive", remote, app])?;
    Ok(format!("Installed {app} from '{remote}' for everyone.{}", if text.is_empty() { String::new() } else { format!("\n{text}") }))
}

/// The list of apps the repositories offer (AppStream), for searching.
pub fn refresh() -> Result<String, String> {
    run(&["--system", "update", "--appstream", "--noninteractive"])?;
    Ok("Fetched the list of apps from the repositories.".into())
}

/// Updates one app installed for everyone, or (None) all of them.
pub fn update(app: Option<&str>) -> Result<String, String> {
    let mut args = vec!["--system", "update", "-y", "--noninteractive"];
    if let Some(a) = app {
        args.push(a);
    }
    let text = run(&args)?;
    Ok(match app {
        Some(a) => format!("Updated {a} (installed for everyone)."),
        None => format!("Updated the Flatpak apps installed for everyone.{}", if text.trim().is_empty() || text.contains("Nothing to do") { " Nothing needed updating.".to_string() } else { String::new() }),
    })
}

pub fn remove(app: &str) -> Result<String, String> {
    run(&["--system", "uninstall", "-y", "--noninteractive", app])?;
    Ok(format!("Removed {app} (installed for everyone)."))
}

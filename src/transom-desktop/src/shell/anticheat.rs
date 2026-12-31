//! Games with anti-cheat (R15, docs/compatibility.md): a one-time notice
//! when a game installed in a Steam library or as a Windows program carries
//! a known anti-cheat. Kernel-driver anti-cheat (Vanguard, XIGNCODE,
//! nProtect GameGuard, FACEIT) never runs under Wine; Easy Anti-Cheat and
//! BattlEye run when the game's maker allows Proton, so those games may or
//! may not work. Looked for a while after sign-in, then every hour; each
//! game is said once (~/.local/share/transom/anticheat-told).

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Easy Anti-Cheat or BattlEye: works when the maker allows Proton.
    Maybe(&'static str),
    /// A Windows kernel driver: never runs.
    Never(&'static str),
}

/// The anti-cheat a file or folder name shows, if any.
pub fn kind_of(name: &str) -> Option<Kind> {
    let n = name.to_ascii_lowercase();
    if n.starts_with("easyanticheat") {
        Some(Kind::Maybe("Easy Anti-Cheat"))
    } else if n == "battleye" || n.starts_with("beservice") || n.starts_with("beclient") {
        Some(Kind::Maybe("BattlEye"))
    } else if n == "vgc.exe" || n == "vgk.sys" || n == "riot vanguard" {
        Some(Kind::Never("Riot Vanguard"))
    } else if n.starts_with("xigncode") || n == "x3.xem" {
        Some(Kind::Never("XIGNCODE3"))
    } else if n == "gameguard" || n == "gameguard.des" || n.starts_with("npgamemon") {
        Some(Kind::Never("nProtect GameGuard"))
    } else if n.starts_with("faceit") {
        Some(Kind::Never("FACEIT"))
    } else {
        None
    }
}

/// Looks through a game's folder, three levels down.
fn scan_dir(dir: &Path, depth: u32) -> Option<Kind> {
    let mut found = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        match kind_of(&name) {
            Some(k @ Kind::Never(_)) => return Some(k),
            Some(k) => found = found.or(Some(k)),
            None => {}
        }
        if depth > 0 && e.file_type().is_ok_and(|t| t.is_dir()) {
            match scan_dir(&e.path(), depth - 1) {
                Some(k @ Kind::Never(_)) => return Some(k),
                Some(k) => found = found.or(Some(k)),
                None => {}
            }
        }
    }
    found
}

fn value(line: &str, key: &str) -> Option<String> {
    let l = line.trim();
    let rest = l.strip_prefix(&format!("\"{key}\""))?.trim();
    Some(rest.trim_matches('"').replace("\\\\", "\\"))
}

/// Steam's libraries (libraryfolders.vdf), from Flatpak's Steam or another.
fn steam_games(home: &Path) -> Vec<(String, String, PathBuf)> {
    let roots = [home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"), home.join(".local/share/Steam"), home.join(".steam/steam")];
    let mut libs: Vec<PathBuf> = Vec::new();
    for r in roots {
        let vdf = std::fs::read_to_string(r.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
        for l in vdf.lines() {
            if let Some(p) = value(l, "path") {
                let p = PathBuf::from(p);
                if !libs.contains(&p) {
                    libs.push(p);
                }
            }
        }
        if r.join("steamapps").is_dir() && !libs.contains(&r) {
            libs.push(r);
        }
    }
    let mut games = Vec::new();
    for lib in libs {
        let apps = lib.join("steamapps");
        for e in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if !(f.starts_with("appmanifest_") && f.ends_with(".acf")) {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let name = text.lines().find_map(|l| value(l, "name")).unwrap_or_default();
            let dir = text.lines().find_map(|l| value(l, "installdir")).unwrap_or_default();
            if !dir.is_empty() {
                games.push((format!("steam:{f}"), name, apps.join("common").join(dir)));
            }
        }
    }
    games
}

fn told_file(home: &Path) -> PathBuf {
    home.join(".local/share/transom/anticheat-told")
}

/// Games found with anti-cheat that haven't been said yet: (name, kind).
/// They are noted as said.
pub fn new_finds() -> Vec<(String, Kind)> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/tmp".into());
    let told_path = told_file(&home);
    let told: Vec<String> = std::fs::read_to_string(&told_path).unwrap_or_default().lines().map(str::to_string).collect();
    let mut games = steam_games(&home);
    for a in transom_config::bottle::list().into_iter().flatten() {
        games.push((format!("bottle:{}", a.id), a.name.clone(), PathBuf::from(transom_config::bottle::APPS).join(&a.id)));
    }
    let mut out = Vec::new();
    let mut now_told = told.clone();
    for (key, name, dir) in games {
        if told.contains(&key) {
            continue;
        }
        if let Some(k) = scan_dir(&dir, 3) {
            out.push((if name.is_empty() { dir.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { name }, k));
            now_told.push(key);
        }
    }
    if now_told.len() != told.len() {
        if let Some(d) = told_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&told_path, now_told.join("\n") + "\n");
    }
    out
}

/// What the notice says.
pub fn notice(name: &str, k: Kind) -> (String, String) {
    match k {
        Kind::Never(ac) => (
            format!("{name} uses {ac}"),
            format!("{ac} runs as a Windows kernel driver, which Wine and Proton can't run: {name} won't start, or its online play is refused. Transom can't change that. areweanticheatyet.com lists each game."),
        ),
        Kind::Maybe(ac) => (
            format!("{name} uses {ac}"),
            format!("{ac} works under Proton only when the game's maker allows it: many such games play, some refuse to start or block online play. areweanticheatyet.com says which."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(kind_of("EasyAntiCheat"), Some(Kind::Maybe("Easy Anti-Cheat")));
        assert_eq!(kind_of("EasyAntiCheat_EOS_Setup.exe"), Some(Kind::Maybe("Easy Anti-Cheat")));
        assert_eq!(kind_of("BEService_x64.exe"), Some(Kind::Maybe("BattlEye")));
        assert_eq!(kind_of("vgc.exe"), Some(Kind::Never("Riot Vanguard")));
        assert_eq!(kind_of("game.exe"), None);
    }

    #[test]
    fn a_game_folder() {
        let d = std::env::temp_dir().join(format!("ac-test-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Game/Binaries/Win64/EasyAntiCheat")).unwrap();
        assert_eq!(scan_dir(&d, 3), None.or(Some(Kind::Maybe("Easy Anti-Cheat"))));
        std::fs::write(d.join("Game/vgk.sys"), "").unwrap();
        assert_eq!(scan_dir(&d, 3), Some(Kind::Never("Riot Vanguard")));
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(value("\t\t\"path\"\t\t\"/volumes/D/steam\"", "path").as_deref(), Some("/volumes/D/steam"));
    }
}

//! Bringing a bottle's Windows folder (its Wine prefix) up to date when
//! Wine changes (docs/bottles.md, Sound; R12 patch).
//!
//! Wine updates a prefix itself only when wine.inf's modification time
//! differs from the prefix's `.update-timestamp`. Transom's builds are
//! reproducible, so every Wine build's wine.inf has the same time, and
//! prefixes made before R12 were never updated for R12's Wine: they had
//! no `winepulse.drv`, Wine's PulseAudio driver, so programs in them had
//! no sound. So Transom keeps its own stamp in each prefix
//! (`.transom-wine`): which Wine build it was last brought up to date
//! for, the wine package's version and release from the image and a hash
//! of wine.inf and the names of Wine's own DLLs. When a bottle starts
//! (not when a program joins a running one) and the stamp differs,
//! Transom first runs the bottle on its own (sandbox.rs,
//! bring_up_to_date): its prefix's `.update-timestamp` removed in the
//! bottle's own view of it, Wine's start-up (`wineboot --init`, which
//! every Wine start runs) brings it up to date as Wine does after an
//! update, in the bottle's sandbox but with empty folders standing in for
//! the person's (Wine's update makes folders in the profile's Documents
//! and Pictures). New files Wine puts in C:\windows are linked to the
//! system's copies as that run ends, as in a new prefix. Then the program
//! starts as usual.
//!
//! Which view is refreshed: a person's layer over an installed bottle (or
//! a portable program's over the shared base) holds its own registry files
//! (Wine rewrites them on every run), which hide the lower prefix's, and
//! may hold its own C:\windows files; so the bottle as that person sees it
//! is refreshed, and the changes land in their layer. A layer that has
//! nothing of its own yet sees the lower prefix as it is: it is current if
//! the lower one is. Installed bottles themselves (root's, read-only) are
//! never run by Wine as root: their files came from an installer, and
//! running Wine on them outside a sandbox would run what it left there.

use std::fs;
use std::path::Path;

/// Transom's stamp, in the prefix.
pub const STAMP: &str = ".transom-wine";
/// Wine's own, which it compares with wine.inf's time.
pub const WINE_TIMESTAMP: &str = ".update-timestamp";
const IMAGE_INI: &str = "/usr/lib/transom/image.ini";
const WINE_INF: &str = "/usr/share/wine/wine.inf";
const WINE_DLLS: [&str; 2] = ["/usr/lib/wine/x86_64-windows", "/usr/lib/wine/i386-windows"];

/// The Wine build on this system: "VERSION-RELEASE HASH".
pub fn identity() -> String {
    let image = fs::read_to_string(IMAGE_INI).unwrap_or_default();
    let inf = fs::read(WINE_INF).unwrap_or_default();
    let names: Vec<Vec<String>> = WINE_DLLS
        .iter()
        .map(|d| fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_ascii_lowercase()).collect()).unwrap_or_default())
        .collect();
    identity_from(&image, &inf, &names)
}

/// The identity from image.ini's text, wine.inf and the names of Wine's
/// DLLs (each folder's, in any order).
fn identity_from(image_ini: &str, inf: &[u8], dll_dirs: &[Vec<String>]) -> String {
    let mut h = Fnv::new();
    h.add(inf);
    for (i, names) in dll_dirs.iter().enumerate() {
        let mut names = names.clone();
        names.sort();
        h.add(format!("\0{i}\0").as_bytes());
        for n in names {
            h.add(n.as_bytes());
            h.add(b"\n");
        }
    }
    format!("{} {:016x}", wine_package(image_ini).unwrap_or("unknown"), h.0)
}

/// The wine package's "version-release" in image.ini's [packages].
fn wine_package(image_ini: &str) -> Option<&str> {
    let mut in_packages = false;
    for line in image_ini.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_packages = l.eq_ignore_ascii_case("[packages]");
        } else if in_packages {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == "wine" {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

/// 64-bit FNV-1a: enough to tell builds apart (nothing hinges on it being
/// hard to forge: a person could only make their own bottle skip a refresh).
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn add(&mut self, b: &[u8]) {
        for &c in b {
            self.0 ^= c as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// A prefix's stamp, if it has one.
pub fn read_stamp(prefix: &Path) -> Option<String> {
    parse_stamp(&fs::read_to_string(prefix.join(STAMP)).ok()?)
}

fn parse_stamp(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.trim().strip_prefix("build").map(str::trim_start).and_then(|r| r.strip_prefix('=')).map(|v| v.trim().to_string())).filter(|v| !v.is_empty())
}

fn stamp_text(identity: &str) -> String {
    format!("; The Wine build this Windows folder was last brought up to date for (Transom, docs/bottles.md, Sound).\nbuild = {identity}\n")
}

/// Writes the stamp into a prefix (beside it, then renamed into place).
pub fn write_stamp(prefix: &Path, identity: &str) -> Result<(), String> {
    let tmp = prefix.join(format!("{STAMP}.new"));
    fs::write(&tmp, stamp_text(identity)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, prefix.join(STAMP)).map_err(|e| format!("{}: {e}", prefix.display()))
}

/// What a bottle's start does about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Decision {
    /// Have Wine bring the prefix up to date as it starts.
    pub refresh: bool,
    /// Write the stamp (the view is, or is being made, current).
    pub stamp: bool,
}

const NOTHING: Decision = Decision { refresh: false, stamp: false };
const REFRESH: Decision = Decision { refresh: true, stamp: true };

/// A prefix used as it is (a bottle being installed, the portable base):
/// refreshed if it exists and its stamp isn't the current build's. A new
/// prefix (not made yet) is stamped when it's finished (prefix.rs).
pub fn decide_direct(current: &str, exists: bool, stamp: Option<&str>) -> Decision {
    if exists && stamp != Some(current) { REFRESH } else { NOTHING }
}

/// What a layer over a prefix holds.
pub struct Layer<'a> {
    /// Its own stamp (not the lower prefix's).
    pub stamp: Option<&'a str>,
    /// Whether it holds registry files or C:\windows files of its own,
    /// which hide the lower prefix's.
    pub own_files: bool,
}

/// A layer over a prefix (an installed bottle, the portable base): the
/// view through it is current if the layer was stamped for this build, or
/// if it holds nothing of its own and the lower prefix is current (it is
/// then stamped, so later runs, once Wine has written its registry there,
/// know it was current). Otherwise it is refreshed: a layer stamped for
/// another build, or one made before Transom kept stamps.
pub fn decide_layered(current: &str, lower: Option<&str>, layer: &Layer) -> Decision {
    match layer.stamp {
        Some(s) if s == current => NOTHING,
        Some(_) => REFRESH,
        None if !layer.own_files && lower == Some(current) => Decision { refresh: false, stamp: true },
        None => REFRESH,
    }
}

/// Whether a layer's upper folder holds prefix files that hide the lower
/// prefix's: the registry, or anything in C:\windows.
pub fn layer_has_own_files(upper_prefix: &Path) -> bool {
    ["system.reg", "user.reg", "userdef.reg"].iter().any(|f| upper_prefix.join(f).exists()) || upper_prefix.join("drive_c").join("windows").exists()
}

/// Inside the bottle, as it starts (Wine isn't running in it yet): has
/// Wine's start-up update the prefix (its own timestamp gone, as in a
/// prefix Wine has never updated), and writes the stamp.
pub fn apply(prefix: &Path, d: Decision, identity: &str) -> Result<(), String> {
    if !prefix.join("drive_c").is_dir() {
        return Ok(());
    }
    if d.refresh {
        match fs::remove_file(prefix.join(WINE_TIMESTAMP)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", prefix.join(WINE_TIMESTAMP).display())),
        }
    }
    if d.stamp {
        write_stamp(prefix, identity)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: &str = "; What this Transom image contains.\n[image]\nname = live\nversion = 12\n\n[packages]\nwayland = 1.24.0-1\nwine = 11.0.2e-3\nwine-mono = 10.4.1-1\n";

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn identity_follows_the_package_and_wines_files() {
        let dlls = vec![names(&["winealsa.drv", "kernel32.dll"]), names(&["kernel32.dll"])];
        let a = identity_from(IMAGE, b"[Version]\n", &dlls);
        assert!(a.starts_with("11.0.2e-3 ") && a.len() == "11.0.2e-3 ".len() + 16, "{a}");
        // The order a folder lists its files in doesn't matter.
        assert_eq!(a, identity_from(IMAGE, b"[Version]\n", &[names(&["kernel32.dll", "winealsa.drv"]), names(&["kernel32.dll"])]));
        // A new DLL (R12's winepulse.drv), a changed wine.inf or a new
        // release each make it another build.
        assert_ne!(a, identity_from(IMAGE, b"[Version]\n", &[names(&["winealsa.drv", "winepulse.drv", "kernel32.dll"]), names(&["kernel32.dll"])]));
        assert_ne!(a, identity_from(IMAGE, b"[Version]\r\n", &dlls));
        assert_ne!(a, identity_from(&IMAGE.replace("2e-3", "2e-4"), b"[Version]\n", &dlls));
        // A DLL moved between the 64- and 32-bit folders too.
        assert_ne!(a, identity_from(IMAGE, b"[Version]\n", &[names(&["kernel32.dll"]), names(&["winealsa.drv", "kernel32.dll"])]));
        // Without image.ini (a development system) the hash still tells.
        assert!(identity_from("", b"", &[]).starts_with("unknown "));
    }

    #[test]
    fn the_wine_package_only() {
        assert_eq!(wine_package(IMAGE), Some("11.0.2e-3"));
        assert_eq!(wine_package("[image]\nwine = 1-1\n"), None);
    }

    #[test]
    fn stamps_read_back() {
        assert_eq!(parse_stamp(&stamp_text("11.0.2e-3 0011223344556677")).as_deref(), Some("11.0.2e-3 0011223344556677"));
        assert_eq!(parse_stamp("; nothing\n"), None);
        assert_eq!(parse_stamp("build =\n"), None);
        let dir = std::env::temp_dir().join(format!("transom-stamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("drive_c")).unwrap();
        fs::write(dir.join(WINE_TIMESTAMP), "1792195200\n").unwrap();
        apply(&dir, Decision { refresh: false, stamp: true }, "a 1").unwrap();
        assert_eq!(read_stamp(&dir).as_deref(), Some("a 1"));
        assert!(dir.join(WINE_TIMESTAMP).exists());
        apply(&dir, REFRESH, "b 2").unwrap();
        assert_eq!(read_stamp(&dir).as_deref(), Some("b 2"));
        assert!(!dir.join(WINE_TIMESTAMP).exists());
        // Again with Wine's timestamp already gone.
        apply(&dir, REFRESH, "b 2").unwrap();
        assert!(!dir.join(format!("{STAMP}.new")).exists());
        // A prefix not made yet is left alone.
        let none = dir.join("none");
        fs::create_dir_all(&none).unwrap();
        apply(&none, REFRESH, "c 3").unwrap();
        assert_eq!(read_stamp(&none), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn direct_prefixes() {
        assert_eq!(decide_direct("b", true, Some("b")), NOTHING);
        assert_eq!(decide_direct("b", true, Some("a")), REFRESH);
        // Made before Transom kept stamps (the portable base before R12).
        assert_eq!(decide_direct("b", true, None), REFRESH);
        // Not made yet: Wine makes it new (and it's stamped then).
        assert_eq!(decide_direct("b", false, None), NOTHING);
    }

    #[test]
    fn layers() {
        let l = |stamp, own_files| Layer { stamp, own_files };
        // Stamped for this build: nothing, whatever the lower prefix.
        assert_eq!(decide_layered("b", None, &l(Some("b"), true)), NOTHING);
        assert_eq!(decide_layered("b", Some("a"), &l(Some("b"), true)), NOTHING);
        // Stamped for another build: its registry hides the lower one's.
        assert_eq!(decide_layered("b", Some("b"), &l(Some("a"), true)), REFRESH);
        // Made before stamps, with its own registry (a person's layer over
        // a bottle installed before R12, a portable program's).
        assert_eq!(decide_layered("b", Some("b"), &l(None, true)), REFRESH);
        assert_eq!(decide_layered("b", None, &l(None, true)), REFRESH);
        // New (nothing of its own) over a current prefix: just stamped.
        assert_eq!(decide_layered("b", Some("b"), &l(None, false)), Decision { refresh: false, stamp: true });
        // New over a stale or unstamped one (a bottle installed before R12).
        assert_eq!(decide_layered("b", Some("a"), &l(None, false)), REFRESH);
        assert_eq!(decide_layered("b", None, &l(None, false)), REFRESH);
    }

    #[test]
    fn own_files_in_a_layer() {
        let dir = std::env::temp_dir().join(format!("transom-layer-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dosdevices")).unwrap();
        fs::create_dir_all(dir.join("drive_c/users/User")).unwrap();
        // Drive letters and the profile's links (fix_up's) aren't Wine's own.
        assert!(!layer_has_own_files(&dir));
        fs::write(dir.join("user.reg"), "").unwrap();
        assert!(layer_has_own_files(&dir));
        fs::remove_file(dir.join("user.reg")).unwrap();
        fs::create_dir_all(dir.join("drive_c/windows/system32")).unwrap();
        assert!(layer_has_own_files(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}

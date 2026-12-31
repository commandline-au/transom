//! Updates (roadmap step 14; docs/updates.md): an installed Transom has two
//! system slots, /transom/A and /transom/B on its system partition. An
//! update is written to the slot not in use, and GRUB tries it at the next
//! start, up to three times; once it starts properly Transom marks it good,
//! and otherwise GRUB goes back to the slot that worked.
//!
//! An update (and each slot) is described by manifest.ini, signed with
//! Ed25519 in manifest.sig by a key whose public half is in KEYS:
//!
//! ```ini
//! [update]
//! name = live
//! version = 0.1
//! serial = 1794960000
//! edition = server        (left out by the ordinary Transom)
//! [files]
//! system.erofs = <sha256> <size> transom/system.erofs
//! ```
//!
//! Each file is listed by its name in the slot, its SHA-256 and size, and
//! where it is on the live disc. An update is taken only if it is for the
//! edition running (one key may sign several) and its serial is higher than
//! the running system's.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::io::Write;
use std::path::Path;
use std::fs;

/// Public keys that may sign updates: one file each, <name>.pub, holding the
/// key in hex (64 digits).
pub const KEYS: &str = "/usr/lib/transom/update-keys";
/// Where the system partition is mounted (by transom-boot, read-only).
pub const MEDIUM: &str = "/run/medium";
/// GRUB's environment block on the system partition.
pub const GRUBENV: &str = "/run/medium/boot/grub/grubenv";
/// The GPT partition name and ext4 label of an installed system partition.
pub const SYSTEM_LABEL: &str = "TRANSOM-SYSTEM";

#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub name: String,
    pub sha256: String,
    pub size: u64,
    /// Where it is on the live disc.
    pub iso_path: String,
}

#[derive(Debug, Clone)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub serial: u64,
    /// Which Transom it is: "" the ordinary one, else a name for one made
    /// for something else (a server without the desktop), from the image's
    /// `edition`.
    pub edition: String,
    pub files: Vec<FileEntry>,
}

/// An edition's name, as an image's and a manifest's `edition` may give it.
pub fn valid_edition(s: &str) -> bool {
    s.len() <= 32 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let doc = transom_ini::Document::parse(text, "manifest.ini").map_err(|e| e.to_string())?;
        let get = |k: &str| doc.value("update", k).map(|v| v.trim().to_string()).ok_or_else(|| format!("manifest.ini has no [update] {k}"));
        let serial = get("serial")?.parse().map_err(|_| "manifest.ini: serial must be a number".to_string())?;
        let mut files = Vec::new();
        if let Some(sec) = doc.section("files") {
            for e in sec.entries() {
                let parts: Vec<&str> = e.value.split_whitespace().collect();
                let [sha, size, iso] = parts.as_slice() else { return Err(format!("manifest.ini: {} needs a hash, a size and a path", e.key)) };
                if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(format!("manifest.ini: {}'s hash isn't SHA-256", e.key));
                }
                if e.key.contains('/') || e.key.starts_with('.') {
                    return Err(format!("manifest.ini: '{}' isn't a plain file name", e.key));
                }
                files.push(FileEntry { name: e.key.clone(), sha256: sha.to_ascii_lowercase(), size: size.parse().map_err(|_| format!("manifest.ini: {}'s size isn't a number", e.key))?, iso_path: iso.to_string() });
            }
        }
        if !files.iter().any(|f| f.name == "slot.cfg") || !files.iter().any(|f| f.name == "system.erofs") {
            return Err("manifest.ini doesn't list slot.cfg and system.erofs".into());
        }
        let edition = doc.value("update", "edition").unwrap_or("").trim().to_string();
        if !valid_edition(&edition) {
            return Err("manifest.ini: edition must be lower-case letters, digits and hyphens".into());
        }
        Ok(Manifest { name: get("name")?, version: get("version")?, serial, edition, files })
    }

    pub fn write(&self) -> String {
        let edition = if self.edition.is_empty() { String::new() } else { format!("edition = {}\n", self.edition) };
        let mut s = format!("[update]\nname = {}\nversion = {}\nserial = {}\n{edition}\n[files]\n", self.name, self.version, self.serial);
        for f in &self.files {
            s.push_str(&format!("{} = {} {} {}\n", f.name, f.sha256, f.size, f.iso_path));
        }
        s
    }

    /// Whether this update is for the edition that runs: a server's slot
    /// never gets the desktop's system, nor the other way round, though the
    /// same key signed both.
    pub fn is_for(&self, running: &Manifest) -> Result<(), String> {
        let name = |e: &str| if e.is_empty() { "the ordinary Transom".to_string() } else { format!("Transom's '{e}' edition") };
        if self.edition == running.edition { Ok(()) } else { Err(format!("the update is for {}; this computer runs {}", name(&self.edition), name(&running.edition))) }
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    (s.len() % 2 == 0).then(|| (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect::<Option<Vec<u8>>>()).flatten()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Checks a manifest's signature (hex, 128 digits) against the keys in
/// `keys`; returns the name of the key that signed it.
pub fn verify(manifest: &[u8], signature: &str, keys: &Path) -> Result<String, String> {
    let sig = unhex(signature).and_then(|b| <[u8; 64]>::try_from(b).ok()).ok_or("manifest.sig isn't an Ed25519 signature")?;
    let sig = Signature::from_bytes(&sig);
    let mut names: Vec<_> = std::fs::read_dir(keys).map_err(|e| format!("{}: {e}", keys.display()))?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "pub")).collect();
    names.sort();
    for p in names {
        let Some(key) = std::fs::read_to_string(&p).ok().and_then(|t| unhex(t.lines().find(|l| !l.starts_with('#') && !l.trim().is_empty())?)).and_then(|b| <[u8; 32]>::try_from(b).ok()) else { continue };
        let Ok(key) = VerifyingKey::from_bytes(&key) else { continue };
        if key.verify(manifest, &sig).is_ok() {
            return Ok(p.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        }
    }
    Err("the update isn't signed by a key this Transom trusts".into())
}

/// A new Ed25519 signing key (managed mode's settings key, R13): its
/// private seed and public key, both hex, from the kernel's random numbers.
pub fn new_key() -> Result<(String, String), String> {
    use std::io::Read;
    let mut seed = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).map_err(|e| format!("/dev/urandom: {e}"))?;
    let k = SigningKey::from_bytes(&seed);
    Ok((hex(&seed), hex(k.verifying_key().as_bytes())))
}

/// Signs `data` with a key's private seed (hex): the signature, hex.
pub fn sign(seed_hex: &str, data: &[u8]) -> Result<String, String> {
    let seed = unhex(seed_hex.lines().find(|l| !l.starts_with('#') && !l.trim().is_empty()).unwrap_or("")).and_then(|b| <[u8; 32]>::try_from(b).ok()).ok_or("that isn't a signing key (64 hex digits)")?;
    Ok(hex(&SigningKey::from_bytes(&seed).sign(data).to_bytes()))
}

/// Whether a text is a public key: one line of 64 hex digits (after any
/// # comments). Returns the key.
pub fn public_key(text: &str) -> Option<String> {
    let l = text.lines().find(|l| !l.starts_with('#') && !l.trim().is_empty())?.trim().to_ascii_lowercase();
    unhex(&l).filter(|b| b.len() == 32).map(|_| l)
}

/// GRUB's environment block: `key=value` lines in exactly 1024 bytes.
pub fn grubenv_parse(text: &str) -> Vec<(String, String)> {
    text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

pub fn grubenv_write(vars: &[(String, String)]) -> Result<Vec<u8>, String> {
    let mut s = String::from("# GRUB Environment Block\n# WARNING: Do not edit this file by tools other than grub-editenv!!!\n");
    for (k, v) in vars.iter().filter(|(_, v)| !v.is_empty()) {
        s.push_str(&format!("{k}={v}\n"));
    }
    if s.len() > 1024 {
        return Err("GRUB's environment block is full".into());
    }
    let mut b = s.into_bytes();
    b.resize(1024, b'#');
    Ok(b)
}

pub fn set(vars: &mut Vec<(String, String)>, key: &str, value: &str) {
    vars.retain(|(k, _)| k != key);
    vars.push((key.to_string(), value.to_string()));
}

/// The slot this system started from (A or B), if it is an installed one.
pub fn running_slot() -> Option<String> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").ok()?;
    if let Some(s) = cmdline.split_whitespace().find_map(|w| w.strip_prefix("transom.slot=/transom/")) {
        return Some(s.to_string());
    }
    // A signed kernel image (UEFI, docs/updates.md) names no slot: it is
    // the slot whose entry has this system's root hash, as transom-boot found.
    if !cmdline.split_whitespace().any(|w| w == format!("transom.label={SYSTEM_LABEL}")) {
        return None;
    }
    let hash = cmdline.split_whitespace().find_map(|w| w.strip_prefix("transom.roothash="))?;
    let matching: Vec<&str> = ["A", "B"].into_iter().filter(|s| std::fs::read_to_string(format!("{MEDIUM}/transom/{s}/slot.cfg")).is_ok_and(|c| c.contains(&format!("transom.roothash={hash}")))).collect();
    pick_slot(&matching, &std::fs::read_to_string(GRUBENV).unwrap_or_default())
}

/// Of the slots holding the running system's root hash, the one started:
/// both do when the same build went into the other slot as an update (a
/// test, or a build signed again with a higher serial). GRUB started the
/// slot on trial (`next_slot`) if there is one, else the good one (as
/// transom-boot decides).
pub fn pick_slot(matching: &[&str], grubenv: &str) -> Option<String> {
    if matching.len() > 1 {
        let env = grubenv_parse(grubenv);
        let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
        for want in [get("next_slot"), get("good_slot")] {
            if matching.contains(&want.as_str()) {
                return Some(want);
            }
        }
    }
    matching.first().map(|s| s.to_string())
}

pub fn other(slot: &str) -> &'static str {
    if slot == "A" { "B" } else { "A" }
}


/// Writes GRUB's environment block in place (GRUB itself writes into the
/// same 1024 bytes).
pub fn write_env(path: &Path, vars: &[(String, String)]) -> Result<(), String> {
    let b = grubenv_write(vars)?;
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(false).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(&b).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())
}

/// The system partition, writable for the length of `f`.
pub fn with_medium_writable<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let at = std::ffi::CString::new(MEDIUM).unwrap();
    let none = std::ffi::CString::new("").unwrap();
    if unsafe { libc::mount(none.as_ptr(), at.as_ptr(), std::ptr::null(), libc::MS_REMOUNT, std::ptr::null()) } != 0 {
        return Err(format!("making the system partition writable: {}", std::io::Error::last_os_error()));
    }
    let r = f();
    unsafe { libc::mount(none.as_ptr(), at.as_ptr(), std::ptr::null(), libc::MS_REMOUNT | libc::MS_RDONLY, std::ptr::null()) };
    r
}

/// After a successful start: the running slot becomes the one GRUB starts.
/// Returns what changed, if anything.
pub fn mark_good() -> Result<Option<String>, String> {
    let Some(slot) = running_slot() else { return Ok(None) };
    let env_path = Path::new(GRUBENV);
    let mut env = grubenv_parse(&fs::read_to_string(env_path).map_err(|e| format!("{GRUBENV}: {e}"))?);
    let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
    if get("good_slot") == slot && get("next_slot").is_empty() {
        return Ok(None);
    }
    let was = get("good_slot");
    set(&mut env, "good_slot", &slot);
    set(&mut env, "next_slot", "");
    set(&mut env, "tries", "");
    with_medium_writable(|| write_env(env_path, &env))?;
    Ok(Some(format!("slot {slot} started properly and is now the system (was {})", if was.is_empty() { "A".into() } else { was })))
}

/// Where a found update is noted for the desktop (version, serial, url).
pub const AVAILABLE: &str = "/run/transom/updates/available";
/// When the last check was (seconds since 1970), on the data disk.
pub const LAST_CHECK: &str = "/config/updates/last-check";

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn manifests() {
        let m = Manifest {
            name: "live".into(),
            version: "0.1".into(),
            serial: 7,
            edition: String::new(),
            files: vec![
                FileEntry { name: "system.erofs".into(), sha256: "a".repeat(64), size: 9, iso_path: "transom/system.erofs".into() },
                FileEntry { name: "slot.cfg".into(), sha256: "b".repeat(64), size: 3, iso_path: "transom/slot.cfg".into() },
            ],
        };
        let back = Manifest::parse(&m.write()).unwrap();
        assert_eq!(back.serial, 7);
        assert_eq!(back.files, m.files);
        // The ordinary Transom's manifest is as it was before editions.
        assert!(!m.write().contains("edition") && back.edition.is_empty());
        let server = Manifest::parse(&Manifest { edition: "server".into(), ..m.clone() }.write()).unwrap();
        assert_eq!(server.edition, "server");
        assert!(server.is_for(&server).is_ok() && back.is_for(&m).is_ok());
        assert!(server.is_for(&m).unwrap_err().contains("'server' edition; this computer runs the ordinary Transom"));
        assert!(m.is_for(&server).is_err());
        assert!(Manifest::parse(&m.write().replace("serial = 7", "serial = 7\nedition = A b")).is_err());
        assert!(Manifest::parse("[update]\nname=x\nversion=1\nserial=1\n[files]\n../x = aa 1 y\n").is_err());
    }

    #[test]
    fn signatures() {
        let dir = std::env::temp_dir().join(format!("transom-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = SigningKey::from_bytes(&[7u8; 32]);
        std::fs::write(dir.join("dev.pub"), hex(key.verifying_key().as_bytes())).unwrap();
        let text = b"[update]\nserial = 1\n";
        let sig = hex(&key.sign(text).to_bytes());
        assert_eq!(verify(text, &sig, &dir).unwrap(), "dev");
        assert!(verify(b"[update]\nserial = 2\n", &sig, &dir).is_err());
        let other = SigningKey::from_bytes(&[8u8; 32]);
        assert!(verify(text, &hex(&other.sign(text).to_bytes()), &dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn slot_with_the_same_root_hash_as_the_other() {
        assert_eq!(pick_slot(&["B"], "good_slot=A\n").as_deref(), Some("B"));
        assert_eq!(pick_slot(&["A", "B"], "# GRUB\ngood_slot=A\nnext_slot=B\ntries=2\n").as_deref(), Some("B"));
        assert_eq!(pick_slot(&["A", "B"], "good_slot=B\n").as_deref(), Some("B"));
        assert_eq!(pick_slot(&["A", "B"], "").as_deref(), Some("A"));
    }

    #[test]
    fn grubenv() {
        let mut v = grubenv_parse("# GRUB Environment Block\ngood_slot=A\nnext_slot=B\ntries=3\n####");
        assert_eq!(v.len(), 3);
        set(&mut v, "next_slot", "");
        set(&mut v, "good_slot", "B");
        let b = grubenv_write(&v).unwrap();
        assert_eq!(b.len(), 1024);
        let t = String::from_utf8(b).unwrap();
        assert!(t.contains("good_slot=B\n") && !t.contains("next_slot") && t.contains("tries=3\n"));
    }
}

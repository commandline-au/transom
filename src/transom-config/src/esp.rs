//! Refreshing the EFI system partition after an update (R12; docs/updates.md).
//!
//! An installed Transom starts on UEFI PCs through files on the disk's EFI
//! partition: shim (`BOOTX64.EFI`, or `shimx64.efi` in `EFI/transom` beside
//! another system), Transom's GRUB (`grubx64.efi`), MokManager
//! (`mmx64.efi`) and the Secure Boot certificate (`transom.cer`). The
//! installer copies them from slot A; every update brings its own copies in
//! its slot. They are shared by both slots, so they are replaced only once
//! a slot holding newer ones has started properly (it was started by the
//! old ones, which therefore start it), and carefully:
//!
//! 1. Nothing happens while an update is on trial; a slot that fails
//!    GRUB's three tries never touches the partition.
//! 2. Once the slot is marked good, each Transom folder on the partition
//!    whose files differ from the slot's gets the slot's: first the current
//!    ones are copied to `previous/` in that folder, then each new file is
//!    written beside the old as `NAME.new`, flushed, read back and checked
//!    against the slot's signed manifest, and renamed over the old one;
//!    shim, which the firmware starts, last. A partition without room for
//!    both sets is left as it is (and says so in the log).
//! 3. `previous/` is kept until a later start has got as far as marking the
//!    slot good again: then the new files have started the computer, and
//!    the old copies go. Until then, choosing `previous\shimx64.efi` (or
//!    `previous\BOOTX64.EFI`) in the firmware's boot menu starts the
//!    computer the old way.
//!
//! BIOS starts use the GRUB in the disk's BIOS boot partition, which isn't
//! refreshed (no Secure Boot, no SBAT revocations there).

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::updates::{self, MEDIUM};

pub const ESP_TYPE: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
/// What is left to do, on the system partition: `cleanup <boot id>` while
/// `previous/` waits for a start through the new files.
pub const STATE: &str = "/run/medium/transom/esp-state";
/// Where the partition is mounted while it is changed.
const MOUNT: &str = "/run/transom/esp";

/// The slot's files that go on the partition: (name in the slot).
const FILES: [&str; 4] = ["transom.cer", "mmx64.efi", "grubx64.efi", "shimx64.efi"];

fn sha256(data: &[u8]) -> String {
    updates::hex(&Sha256::digest(data))
}

fn read(p: &Path) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    fs::File::open(p).ok()?.read_to_end(&mut v).ok()?;
    Some(v)
}

/// A Transom folder on the partition: its path and the name its shim has
/// there (the firmware's fallback name, or shimx64.efi).
#[derive(Debug, Clone, PartialEq)]
pub struct LoaderDir {
    pub dir: PathBuf,
    pub shim: String,
}

impl LoaderDir {
    /// The name each slot file has in this folder.
    pub fn target(&self, slot_name: &str) -> String {
        if slot_name == "shimx64.efi" { self.shim.clone() } else { slot_name.to_string() }
    }
}

/// The folders on a mounted partition that hold Transom's loader (its
/// certificate and GRUB beside a shim); another system's are left alone.
pub fn loader_dirs(esp: &Path) -> Vec<LoaderDir> {
    let mut v = Vec::new();
    let Ok(efi) = fs::read_dir(esp.join("EFI")) else { return v };
    let mut dirs: Vec<PathBuf> = efi.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    for d in dirs {
        let has = |n: &str| d.join(n).is_file();
        if !has("transom.cer") || !has("grubx64.efi") {
            continue;
        }
        let shim = if has("shimx64.efi") {
            "shimx64.efi"
        } else if has("BOOTX64.EFI") {
            "BOOTX64.EFI"
        } else {
            continue;
        };
        v.push(LoaderDir { dir: d, shim: shim.into() });
    }
    v
}

/// The slot's loader files, each checked against its signed manifest:
/// (slot name, contents). None if the slot has no signed set (an image
/// without shim).
fn slot_files(slot: &Path) -> Result<Option<Vec<(String, Vec<u8>)>>, String> {
    let text = fs::read_to_string(slot.join("manifest.ini")).map_err(|e| format!("{}/manifest.ini: {e}", slot.display()))?;
    let sig = fs::read_to_string(slot.join("manifest.sig")).map_err(|e| format!("{}/manifest.sig: {e}", slot.display()))?;
    updates::verify(text.as_bytes(), sig.trim(), Path::new(updates::KEYS))?;
    let m = updates::Manifest::parse(&text)?;
    let mut out = Vec::new();
    for name in FILES {
        let Some(entry) = m.files.iter().find(|f| f.name == name) else { return Ok(None) };
        let data = read(&slot.join(name)).ok_or_else(|| format!("slot file {name} can't be read"))?;
        if sha256(&data) != entry.sha256 {
            return Err(format!("slot file {name} doesn't match the slot's manifest"));
        }
        out.push((name.to_string(), data));
    }
    Ok(Some(out))
}

fn write_synced(p: &Path, data: &[u8]) -> Result<(), String> {
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    f.write_all(data).map_err(|e| format!("{}: {e}", p.display()))?;
    f.sync_all().map_err(|e| format!("{}: {e}", p.display()))
}

fn sync_fs(p: &Path) {
    if let Ok(f) = fs::File::open(p) {
        use std::os::fd::AsRawFd;
        unsafe { libc::syncfs(f.as_raw_fd()) };
    }
}

/// Brings one loader folder up to the slot's files. Returns whether
/// anything changed.
pub fn refresh_dir(d: &LoaderDir, files: &[(String, Vec<u8>)], free: u64) -> Result<bool, String> {
    let differs: Vec<&(String, Vec<u8>)> = files.iter().filter(|(n, data)| read(&d.dir.join(d.target(n))).map(|cur| sha256(&cur)) != Some(sha256(data))).collect();
    if differs.is_empty() {
        return Ok(false);
    }
    // Room for the old copies and the new files side by side, and a margin.
    let old: u64 = files.iter().map(|(n, _)| fs::metadata(d.dir.join(d.target(n))).map(|m| m.len()).unwrap_or(0)).sum();
    let new: u64 = files.iter().map(|(_, data)| data.len() as u64).sum();
    let need = old + new + (1 << 20);
    if free < need {
        return Err(format!("{}: not enough room on the EFI partition ({} KB free, {} KB needed); the old files are kept", d.dir.display(), free / 1024, need / 1024));
    }
    // 1. The files that start the computer now, kept in previous/.
    let prev = d.dir.join("previous");
    let _ = fs::remove_dir_all(&prev);
    fs::create_dir_all(&prev).map_err(|e| format!("{}: {e}", prev.display()))?;
    for (n, _) in files {
        let t = d.target(n);
        if let Some(cur) = read(&d.dir.join(&t)) {
            write_synced(&prev.join(&t), &cur)?;
        }
    }
    sync_fs(&d.dir);
    // 2. Each new file beside the old, checked, then renamed over it; shim last.
    for (n, data) in files {
        let t = d.target(n);
        let fresh = d.dir.join(format!("{t}.new"));
        write_synced(&fresh, data)?;
        if read(&fresh).map(|b| sha256(&b)) != Some(sha256(data)) {
            let _ = fs::remove_file(&fresh);
            return Err(format!("{}: {t} didn't read back as written; the old one is kept", d.dir.display()));
        }
        fs::rename(&fresh, d.dir.join(&t)).map_err(|e| format!("{}: {t}: {e}", d.dir.display()))?;
        sync_fs(&d.dir);
    }
    Ok(true)
}

/// The EFI partition on the disk holding the system partition.
fn find_esp() -> Option<String> {
    let mounts = fs::read_to_string("/proc/self/mounts").ok()?;
    let dev = mounts.lines().find_map(|l| {
        let mut f = l.split_whitespace();
        let (src, at) = (f.next()?, f.next()?);
        (at == MEDIUM).then(|| src.to_string())
    })?;
    let part = Path::new(&dev).file_name()?.to_string_lossy().into_owned();
    // /sys/class/block/<part> is a link into its disk's folder.
    let real = fs::canonicalize(format!("/sys/class/block/{part}")).ok()?;
    let disk_dir = real.parent()?;
    let mut parts: Vec<String> = fs::read_dir(disk_dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| Path::new(&format!("{}/{n}/partition", disk_dir.display())).exists()).collect();
    parts.sort();
    parts.into_iter().map(|p| format!("/dev/{p}")).find(|node| {
        std::process::Command::new("/usr/bin/blkid")
            .args(["-c", "/dev/null", "-p", "-o", "value", "-s", "PART_ENTRY_TYPE", node])
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case(ESP_TYPE))
    })
}

fn with_esp<T>(f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let dev = find_esp().ok_or("no EFI partition on the system's disk")?;
    fs::create_dir_all(MOUNT).map_err(|e| format!("{MOUNT}: {e}"))?;
    let c = |s: &str| std::ffi::CString::new(s).unwrap();
    let (src, at, fstype, opts) = (c(&dev), c(MOUNT), c("vfat"), c("utf8,umask=077"));
    let r = unsafe { libc::mount(src.as_ptr(), at.as_ptr(), fstype.as_ptr(), libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, opts.as_ptr() as *const libc::c_void) };
    if r != 0 {
        return Err(format!("mounting the EFI partition ({dev}): {}", std::io::Error::last_os_error()));
    }
    let out = f(Path::new(MOUNT));
    sync_fs(Path::new(MOUNT));
    unsafe { libc::umount2(at.as_ptr(), 0) };
    out
}

fn free_space(p: &Path) -> u64 {
    let c = std::ffi::CString::new(p.as_os_str().to_string_lossy().as_bytes()).unwrap();
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return 0;
    }
    s.f_bavail as u64 * s.f_frsize as u64
}

fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_string()
}

/// After the running slot is (or has just been) marked good: on a UEFI
/// start of an installed system, brings the partition's loader up to the
/// slot's when `slot_changed` (it has just become the system) or a refresh
/// is still pending, and drops `previous/` once a later start got this far.
/// Returns lines for the log.
pub fn after_good_start(slot_changed: bool) -> Vec<String> {
    let mut log = Vec::new();
    if !Path::new("/sys/firmware/efi").exists() {
        return log;
    }
    let Some(slot) = updates::running_slot() else { return log };
    let state = fs::read_to_string(STATE).unwrap_or_default();
    let state = state.trim();
    let cleanup_due = state.strip_prefix("cleanup ").is_some_and(|id| id != boot_id());
    let retry = state == "retry";
    if !slot_changed && !cleanup_due && !retry {
        return log;
    }
    let slot_dir = PathBuf::from(format!("{MEDIUM}/transom/{slot}"));
    let r = with_esp(|esp| {
        let dirs = loader_dirs(esp);
        if cleanup_due {
            for d in &dirs {
                if fs::remove_dir_all(d.dir.join("previous")).is_ok() {
                    log.push(format!("EFI partition: the loader started the computer; the old copies in {} are gone", d.dir.strip_prefix(esp).unwrap_or(&d.dir).display()));
                }
            }
        }
        if !slot_changed && !retry {
            return Ok(String::new());
        }
        let Some(files) = slot_files(&slot_dir)? else { return Ok(String::new()) };
        if dirs.is_empty() {
            return Err("no Transom loader folder on the EFI partition".into());
        }
        let mut changed = false;
        for d in &dirs {
            if refresh_dir(d, &files, free_space(esp))? {
                changed = true;
                log.push(format!("EFI partition: {} now has slot {slot}'s shim, GRUB, MokManager and certificate (the old ones in previous/ until the next start)", d.dir.strip_prefix(esp).unwrap_or(&d.dir).display()));
            }
        }
        Ok(if changed { format!("cleanup {}", boot_id()) } else { String::new() })
    });
    let new_state = match r {
        Ok(s) => s,
        Err(e) => {
            log.push(format!("EFI partition: not refreshed: {e}"));
            // Tried again at the next start (a disk full now may not be later).
            if slot_changed || retry { "retry".to_string() } else { String::new() }
        }
    };
    if new_state != state {
        let w = updates::with_medium_writable(|| if new_state.is_empty() { fs::remove_file(STATE).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| e.to_string()) } else { fs::write(STATE, format!("{new_state}\n")).map_err(|e| e.to_string()) });
        if let Err(e) = w {
            log.push(format!("EFI partition: couldn't note its state: {e}"));
        }
    }
    log
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("transom-esp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn files(tag: &str) -> Vec<(String, Vec<u8>)> {
        FILES.iter().map(|n| (n.to_string(), format!("{n} {tag}").into_bytes())).collect()
    }

    #[test]
    fn finds_transoms_folders_only() {
        let esp = tmp("find");
        for (d, f) in [("EFI/BOOT", "BOOTX64.EFI"), ("EFI/transom", "shimx64.efi"), ("EFI/fedora", "shimx64.efi"), ("EFI/Microsoft/Boot", "bootmgfw.efi")] {
            fs::create_dir_all(esp.join(d)).unwrap();
            fs::write(esp.join(d).join(f), b"x").unwrap();
        }
        for d in ["EFI/BOOT", "EFI/transom"] {
            fs::write(esp.join(d).join("transom.cer"), b"c").unwrap();
            fs::write(esp.join(d).join("grubx64.efi"), b"g").unwrap();
        }
        fs::write(esp.join("EFI/fedora/grubx64.efi"), b"g").unwrap();
        let v = loader_dirs(&esp);
        assert_eq!(v, vec![LoaderDir { dir: esp.join("EFI/BOOT"), shim: "BOOTX64.EFI".into() }, LoaderDir { dir: esp.join("EFI/transom"), shim: "shimx64.efi".into() }]);
        fs::remove_dir_all(&esp).unwrap();
    }

    #[test]
    fn refreshes_keeping_the_old_ones() {
        let esp = tmp("refresh");
        let d = LoaderDir { dir: esp.join("EFI/BOOT"), shim: "BOOTX64.EFI".into() };
        fs::create_dir_all(&d.dir).unwrap();
        for (n, data) in files("old") {
            fs::write(d.dir.join(d.target(&n)), data).unwrap();
        }
        // The same files: nothing to do.
        assert!(!refresh_dir(&d, &files("old"), 1 << 30).unwrap());
        assert!(!d.dir.join("previous").exists());
        // Too little room: nothing touched.
        assert!(refresh_dir(&d, &files("new"), 1000).is_err());
        assert_eq!(fs::read(d.dir.join("BOOTX64.EFI")).unwrap(), b"shimx64.efi old");
        assert!(!d.dir.join("previous").exists());
        // Refreshed: new files in place, old ones in previous/, no .new left.
        assert!(refresh_dir(&d, &files("new"), 1 << 30).unwrap());
        assert_eq!(fs::read(d.dir.join("BOOTX64.EFI")).unwrap(), b"shimx64.efi new");
        assert_eq!(fs::read(d.dir.join("grubx64.efi")).unwrap(), b"grubx64.efi new");
        assert_eq!(fs::read(d.dir.join("previous/BOOTX64.EFI")).unwrap(), b"shimx64.efi old");
        assert_eq!(fs::read(d.dir.join("previous/transom.cer")).unwrap(), b"transom.cer old");
        assert!(fs::read_dir(&d.dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".new")));
        assert!(!d.dir.join("shimx64.efi").exists());
        fs::remove_dir_all(&esp).unwrap();
    }
}

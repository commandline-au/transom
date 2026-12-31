//! transom-volumes: drive letters (design 2.4).
//!
//! Every volume that isn't Transom's own (the system image, the live
//! medium, the data disk, swap, EFI partitions) is mounted at
//! /volumes/<letter> as soon as it appears: USB sticks, other partitions,
//! discs. But a removable drive with a Linux file system (ext4, btrfs, xfs)
//! waits until someone opens it (File Explorer, `transom mount E`), the
//! first time it is plugged in (later, by its UUID, it opens by itself): a
//! crafted Linux file system is a known way to attack the kernel, and
//! Windows doesn't mount these at all (the maintainer, 2026-11-24). Internal
//! disks are mounted whatever their file system. The letter is kept by the volume's UUID in /config/drives.ini, so
//! a stick gets the same letter every time. What is mounted is listed in
//! /run/transom/drives.ini, which File Explorer and the file dialogs read.
//!
//! FAT, exFAT and NTFS volumes (which have no Linux owners) are writable by
//! every account (group 'users'). Linux file systems keep the owners and
//! permissions stored on them. Discs are read-only, and so is the PC's own
//! disk when Transom runs from the live disc: trying Transom out mustn't
//! change it (mounting alone marks a FAT or NTFS volume as in use). USB
//! sticks and other removable drives stay writable there. An NTFS volume
//! that wasn't closed properly is mounted read-only (needs_check in
//! drives.ini) until Windows checks it.
//!
//! Partitions Windows gives no letter get none here either (recovery,
//! *System Reserved*, makers' tool partitions: `hidden_partition`). A
//! BitLocker volume gets a letter and is listed as locked (drives.ini
//! `locked = yes`) until it is unlocked with its password or recovery key
//! (`unlock`, from authd: cryptsetup's BitLocker support), and is then
//! mounted read-only (`unlocked = yes`) until it is ejected or goes away.
//!
//! Runs as a service (system.ini [services.volumes]); listens to the
//! kernel's device events, so it needs no polling.

use std::collections::BTreeMap;
use std::ffi::CString;
use std::path::Path;
use transom_config::drives::{LETTERS, MOUNTED, VOLUMES};

#[derive(Debug, Clone)]
struct Vol {
    dev: String,
    uuid: String,
    label: String,
    fs: String,
    removable: bool,
    /// Mounted read-only: a disc, or the PC's own disk under the live disc.
    readonly: bool,
    /// An NTFS volume that wasn't closed properly (pulled out while in use,
    /// a crash, Windows' fast start-up): the kernel's driver won't write to
    /// it, so it is mounted read-only until Windows checks it.
    needs_check: bool,
    /// Encrypted with BitLocker: listed with its letter, never mounted.
    locked: bool,
    /// The physical disk it is on, as approvals know it (`disk_identity`).
    disk_id: String,
    /// The disk for people: its model and size ("QEMU HARDDISK, 2 GB").
    disk_text: String,
    /// On an internal disk no administrator has approved yet: listed,
    /// never mounted, until one does (R13, docs/desktop.md, Drives).
    needs_approval: bool,
    /// A removable drive as the allow-list for limited accounts names it:
    /// a USB one by maker, model and serial number (`0781:5583:4c53...`),
    /// another by its disk's identity (R13).
    drive_id: String,
}

fn log(msg: &str) {
    println!("{msg}");
}

/// What blkid says about a device (TYPE, UUID, LABEL, PART_ENTRY_TYPE ...).
fn probe(dev: &str) -> BTreeMap<String, String> {
    let out = std::process::Command::new("blkid").args(["-o", "export", "-p", dev]).output();
    let mut m = BTreeMap::new();
    if let Ok(o) = out {
        for l in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((k, v)) = l.split_once('=') {
                m.insert(k.to_string(), unescape(v));
            }
        }
    }
    m
}

/// blkid's export format puts a backslash before spaces and other
/// characters a shell would take apart (`System\ Reserved`); the name
/// itself has none (until 2026-11-29 labels with spaces kept them).
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A volume or partition name that is Transom's own.
fn is_transoms(name: &str) -> bool {
    name.starts_with("TRANSOM-") || name.starts_with("TRANSOM_")
}

const EFI_PARTITION: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";

/// GPT partition types Windows gives no letter: its recovery partition
/// (also makers' recovery images), the Microsoft reserved partition and
/// dynamic disks' metadata.
const NO_LETTER_TYPES: &[&str] = &["de94bba4-06d1-4d40-a16a-bfd50179d6ac", "e3c9e316-0b5c-4db8-817d-f92df00215ae", "5808c8aa-7e8f-42e0-85d2-e1e90434cfb3"];

/// MBR partition types Windows gives no letter: its recovery partition
/// (0x27), makers' diagnostics and recovery (0x12, Dell's utility 0xde),
/// hibernation (0x84) and the hidden FAT and NTFS types.
const NO_LETTER_MBR: &[&str] = &["0x27", "0x12", "0xde", "0x84", "0x11", "0x14", "0x16", "0x17", "0x1b", "0x1c", "0x1e"];

/// A partition Windows doesn't give a drive letter (the maintainer's
/// laptops, 2026-11-28: recovery, System Reserved and Dell's partitions
/// became D:, E:, F:). By blkid's fields: the partition's type, GPT's
/// attributes (bit 63 *no drive letter*, bit 62 *hidden*, bit 0 *required
/// by the platform*), and the *System Reserved* volume Windows' installer
/// makes on MBR disks (it never has a letter).
fn hidden_partition(p: &BTreeMap<String, String>) -> bool {
    let t = p.get("PART_ENTRY_TYPE").map(|t| t.to_ascii_lowercase()).unwrap_or_default();
    if NO_LETTER_TYPES.contains(&t.as_str()) || NO_LETTER_MBR.contains(&t.as_str()) {
        return true;
    }
    let gpt = p.get("PART_ENTRY_SCHEME").is_some_and(|s| s == "gpt");
    if gpt {
        let flags = p.get("PART_ENTRY_FLAGS").and_then(|f| u64::from_str_radix(f.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
        if flags & (1 << 63 | 1 << 62 | 1) != 0 {
            return true;
        }
    }
    p.get("LABEL").is_some_and(|l| l == "System Reserved") && p.get("PART_ENTRY_SCHEME").is_some()
}
const MOUNTABLE: &[&str] = &["vfat", "exfat", "ntfs", "ntfs3", "ext4", "ext3", "ext2", "btrfs", "xfs", "iso9660", "udf"];

/// Devices already in use: mounted, or holding the system or the data disk.
fn in_use() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(" - ").nth(1)?.split(' ').nth(1).map(String::from))
        .filter(|s| s.starts_with("/dev/"))
        .collect();
    // Devices under device-mapper (the verified system image) count too.
    if let Ok(rd) = std::fs::read_dir("/sys/block") {
        for e in rd.flatten() {
            if let Ok(slaves) = std::fs::read_dir(e.path().join("slaves")) {
                v.extend(slaves.flatten().map(|s| format!("/dev/{}", s.file_name().to_string_lossy())));
            }
        }
    }
    v
}

/// The block devices that are volumes to mount.
fn scan() -> Vec<Vol> {
    let busy = in_use();
    let live_label = std::fs::read_to_string("/proc/cmdline").unwrap_or_default().split_whitespace().find_map(|w| w.strip_prefix("transom.label=").map(String::from));
    // The live disc (an installed system starts from TRANSOM-SYSTEM).
    let live = live_label.as_deref().is_some_and(|l| l != transom_config::updates::SYSTEM_LABEL);
    let mut found = Vec::new();
    let backup = transom_config::security().backup_drive;
    let Ok(rd) = std::fs::read_dir("/sys/class/block") else { return found };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("dm-") || name.starts_with("zram") {
            continue;
        }
        let dev = format!("/dev/{name}");
        if busy.contains(&dev) {
            continue;
        }
        let sys = e.path();
        // A whole disk that has partitions is skipped; its partitions count.
        let has_parts = std::fs::read_dir(&sys).map(|d| d.flatten().any(|c| c.file_name().to_string_lossy().starts_with(&name) && c.path().join("partition").exists())).unwrap_or(false);
        if has_parts {
            continue;
        }
        let p = probe(&dev);
        let fs = p.get("TYPE").cloned().unwrap_or_default();
        let locked = fs == "BitLocker";
        if !MOUNTABLE.contains(&fs.as_str()) && !locked {
            continue;
        }
        if hidden_partition(&p) {
            continue;
        }
        let label = p.get("LABEL").cloned().unwrap_or_default();
        // Transom's own volumes: the live medium (TRANSOM_LIVE, TRANSOM_EFI)
        // and an installed system's partitions (TRANSOM-SYSTEM, -DATA,
        // -SWAP), by file system label or GPT partition name. Never mounted
        // as drives: the installer formats and fills them while the live
        // disc runs (until 2026-11-20 the system partition became a drive
        // there, read-only on the live disc, and the install failed).
        if live_label.as_deref() == Some(label.as_str()) || is_transoms(&label) || p.get("PART_ENTRY_NAME").is_some_and(|n| is_transoms(n)) {
            continue;
        }
        if p.get("PART_ENTRY_TYPE").is_some_and(|t| t.eq_ignore_ascii_case(EFI_PARTITION)) {
            continue;
        }
        // File history's backup drive (docs/security.md): never a drive
        // letter, so no program in a bottle (and no person) reaches it;
        // transom-guard mounts it only while it uses it. Known by its label
        // and by [security] backup_drive.
        if label == transom_config::guard::LABEL || p.get("UUID").is_some_and(|u| Some(u.as_str()) == backup.as_deref()) {
            continue;
        }
        // The disk the partition is on says whether it is removable.
        let disk = if sys.join("partition").exists() { std::fs::canonicalize(&sys).ok().and_then(|p| p.parent().map(|q| q.to_path_buf())) } else { std::fs::canonicalize(&sys).ok() };
        let removable = disk.as_ref().is_some_and(|d| std::fs::read_to_string(d.join("removable")).is_ok_and(|r| r.trim() == "1"))
            || std::fs::read_link(&sys).is_ok_and(|l| l.to_string_lossy().contains("/usb"));
        // A BitLocker volume has no UUID of its own to blkid: its GPT
        // partition's keeps its letter.
        let uuid = p.get("UUID").or_else(|| p.get("PART_ENTRY_UUID")).cloned().unwrap_or_else(|| name.clone());
        let readonly = matches!(fs.as_str(), "iso9660" | "udf") || (live && !removable);
        let (disk_id, disk_text) = match &disk {
            Some(d) => disk_identity(d),
            None => (String::new(), String::new()),
        };
        // A disk that tells nothing about itself is known by the volume.
        let disk_id = if disk_id.is_empty() { format!("volume-{}", key_safe(&uuid)) } else { disk_id };
        let drive_id = if removable { disk.as_deref().and_then(usb_identity).unwrap_or_else(|| disk_id.clone()) } else { String::new() };
        found.push(Vol { dev, uuid, label, fs, removable, readonly, needs_check: false, locked, disk_id, disk_text, needs_approval: false, drive_id });
    }
    found.extend(phones());
    found.sort_by(|a, b| a.dev.cmp(&b.dev));
    found
}

/// Phones (and cameras and players) that share their storage over MTP
/// (R14): the USB devices libmtp's udev rules marked (ID_MTP_DEVICE), each
/// a removable drive (`mtp:BUS:DEVICE`) opened only when asked: the phone
/// must be unlocked and set to file transfer first. Known to allow-lists
/// by maker, model and serial number, as USB sticks are.
fn phones() -> Vec<Vol> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir("/run/udev/data") else { return v };
    for e in rd.flatten() {
        // USB devices' character devices (major 189); the minor number is
        // (bus - 1) * 128 + (device - 1), as udev's database doesn't keep
        // the bus and device numbers.
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(minor) = name.strip_prefix("c189:").and_then(|m| m.parse::<u32>().ok()) else { continue };
        let (bus, num) = (minor / 128 + 1, minor % 128 + 1);
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let prop = |k: &str| text.lines().find_map(|l| l.strip_prefix("E:").and_then(|kv| kv.strip_prefix(k)).and_then(|r| r.strip_prefix('='))).map(str::to_string);
        if prop("ID_MTP_DEVICE").as_deref() != Some("1") {
            continue;
        }
        let vid = prop("ID_VENDOR_ID").unwrap_or_default();
        let pid = prop("ID_MODEL_ID").unwrap_or_default();
        let serial = prop("ID_SERIAL_SHORT").unwrap_or_default();
        let model = prop("ID_MODEL_FROM_DATABASE").or_else(|| prop("ID_MODEL").map(|m| m.replace('_', " "))).unwrap_or_else(|| "Phone".into());
        let id = if serial.is_empty() { format!("{vid}:{pid}") } else { format!("{vid}:{pid}:{}", key_safe(&serial)) };
        v.push(Vol { dev: format!("mtp:{bus:03}:{num:03}"), uuid: format!("phone-{}", key_safe(&id)), label: model.clone(), fs: "mtp".into(), removable: true, readonly: false, needs_check: false, locked: false, disk_id: id.clone(), disk_text: model, needs_approval: false, drive_id: id });
    }
    v
}

/// A phone's storage as a drive (R14), through android-file-transfer's
/// FUSE file system, run here as root for everyone allowed removable
/// drives (the users group, as FAT USB sticks are); it goes to the
/// background once the phone answers.
fn mount_phone(v: &Vol, target: &str) -> Result<String, String> {
    // The phone by its USB maker and model numbers (drive_id begins
    // "VVVV:PPPP"), which aft-mtp-mount matches exactly; its serial number
    // here is udev's, made safe for a key, and MTP's own may differ.
    let usb: Vec<&str> = v.drive_id.splitn(3, ':').take(2).collect();
    let mut c = std::process::Command::new("aft-mtp-mount");
    if usb.len() == 2 {
        c.args(["-D", &usb.join(":")]);
    }
    // libfuse 3's low-level interface (aft-mtp-mount's) knows no gid= or
    // umask=; without default_permissions the kernel leaves access to
    // aft-mtp-mount, which allows it, so with allow_other every user may
    // read and write (as on a FAT stick, mounted gid=users, umask=0002).
    c.args(["-o", "allow_other,nosuid,nodev", target]);
    let o = c.stdin(std::process::Stdio::null()).output().map_err(|e| format!("aft-mtp-mount: {e}"))?;
    if o.status.success() {
        return Ok(target.to_string());
    }
    let _ = std::fs::remove_dir(target);
    let err = String::from_utf8_lossy(&o.stderr).to_lowercase();
    Err(if err.contains("no mtp device") || err.contains("access") || err.contains("busy") {
        "unlock the phone and choose File transfer on it (and close any program on this computer using it), then open it again".into()
    } else {
        format!("the phone didn't answer: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or("").trim())
    })
}

/// What a disk is, for approvals: the identity its own firmware reports
/// (the World Wide Name, else the model and serial number, as udev read
/// them; a file system's ID can be copied onto another drive, these
/// can't without changing the drive), else its partition table's ID; and
/// its model and size for people.
fn disk_identity(disk: &Path) -> (String, String) {
    let num = std::fs::read_to_string(disk.join("dev")).unwrap_or_default();
    let udev = std::fs::read_to_string(format!("/run/udev/data/b{}", num.trim())).unwrap_or_default();
    let prop = |k: &str| udev.lines().find_map(|l| l.strip_prefix("E:").and_then(|p| p.strip_prefix(k)).and_then(|p| p.strip_prefix('='))).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let sysfs = |f: &str| std::fs::read_to_string(disk.join(f)).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let id = prop("ID_WWN_WITH_EXTENSION")
        .or_else(|| prop("ID_WWN"))
        .map(|w| format!("wwn-{w}"))
        .or_else(|| prop("ID_SERIAL").map(|s| format!("serial-{s}")))
        .or_else(|| sysfs("wwid").map(|w| format!("wwid-{w}")))
        .or_else(|| sysfs("device/wwid").map(|w| format!("wwid-{w}")))
        .or_else(|| sysfs("serial").map(|s| format!("serial-{s}")))
        .or_else(|| sysfs("device/serial").map(|s| format!("serial-{}-{s}", sysfs("device/model").unwrap_or_default())))
        .or_else(|| {
            let name = disk.file_name()?.to_string_lossy().into_owned();
            probe(&format!("/dev/{name}")).get("PTUUID").map(|p| format!("table-{p}"))
        })
        .map(|s| key_safe(&s))
        .unwrap_or_default();
    let model = prop("ID_MODEL").map(|m| m.replace('_', " ")).or_else(|| sysfs("device/model")).unwrap_or_else(|| "Disk".into());
    let bytes = sysfs("size").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) * 512;
    (id, format!("{model}, {}", size_words(bytes)))
}

/// A USB drive's maker, model and serial number as udev read them
/// (`vvvv:pppp:serial`, lower case), for the allow-list.
fn usb_identity(disk: &Path) -> Option<String> {
    let num = std::fs::read_to_string(disk.join("dev")).ok()?;
    let udev = std::fs::read_to_string(format!("/run/udev/data/b{}", num.trim())).ok()?;
    let prop = |k: &str| udev.lines().find_map(|l| l.strip_prefix("E:").and_then(|p| p.strip_prefix(k)).and_then(|p| p.strip_prefix('='))).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if prop("ID_BUS").as_deref() != Some("usb") {
        return None;
    }
    let serial = prop("ID_SERIAL_SHORT").unwrap_or_default();
    Some(transom_config::drives::usb_id(&prop("ID_VENDOR_ID")?, &prop("ID_MODEL_ID")?, &serial))
}

/// A name usable as an INI key: lower-case letters, digits, '.', '-' and
/// '_' (INI names ignore case, so two identities mustn't differ only by it).
fn key_safe(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// A disk's size as its maker states it (decimal: "500 GB", "2 TB").
fn size_words(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0).replace(".0 ", " ")
    } else if gb >= 1.0 {
        format!("{} GB", gb.round() as u64)
    } else {
        format!("{} MB", (bytes as f64 / 1e6).round() as u64)
    }
}

/// The internal disks an administrator approved ([approved] in
/// /config/drives.ini: identity = model and size), and whether the
/// first-run approval of the disks already there has been made
/// ([approval] started).
fn approvals() -> (BTreeMap<String, String>, bool) {
    let mut m = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(LETTERS) else { return (m, false) };
    let Ok(doc) = transom_ini::Document::parse(&text, LETTERS) else { return (m, false) };
    if let Some(s) = doc.section("approved") {
        for e in s.entries() {
            m.insert(e.key.clone(), e.value.trim().to_string());
        }
    }
    (m, doc.section("approval").is_some_and(|s| s.value("started").is_some()))
}

/// Saves the approvals (with the first-run mark) to /config/drives.ini.
fn save_approvals(approved: &BTreeMap<String, String>) {
    if !Path::new("/config").is_dir() {
        return;
    }
    let mut text = std::fs::read_to_string(LETTERS).unwrap_or_else(|_| LETTERS_HEADER.into());
    if let Ok(t) = transom_ini::edit::set(&text, "approval", "started", "yes") {
        text = t;
    }
    if let Ok(t) = transom_ini::edit::remove_section(&text, "approved") {
        text = t;
    }
    for (id, what) in approved {
        if let Ok(t) = transom_ini::edit::set(&text, "approved", id, what) {
            text = t;
        }
    }
    let tmp = format!("{LETTERS}.new");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, LETTERS);
    }
}

const LETTERS_HEADER: &str = "; Drive letters for other volumes, by UUID. Kept by transom-volumes;\n; 'transom admin drive letter D F' changes one.\n";

/// Letters kept for volumes, by UUID (D = 1234-ABCD).
fn kept() -> BTreeMap<char, String> {
    let mut m = BTreeMap::new();
    let Ok(text) = std::fs::read_to_string(LETTERS) else { return m };
    let Ok(doc) = transom_ini::Document::parse(&text, LETTERS) else { return m };
    if let Some(s) = doc.section("letters") {
        for e in s.entries() {
            if let Some(c) = e.key.chars().next().filter(|c| e.key.len() == 1 && c.is_ascii_alphabetic()) {
                m.insert(c.to_ascii_uppercase(), e.value.trim().to_string());
            }
        }
    }
    m
}

fn keep(letter: char, uuid: &str) {
    if !Path::new("/config").is_dir() {
        return;
    }
    let text = std::fs::read_to_string(LETTERS).unwrap_or_else(|_| LETTERS_HEADER.into());
    if let Ok(new) = transom_ini::edit::set(&text, "letters", &letter.to_string(), uuid) {
        let _ = std::fs::write(LETTERS, new);
    }
}

/// drives.ini's text without the letters kept for a volume.
fn without_letters_of(text: &str, uuid: &str) -> String {
    let Ok(doc) = transom_ini::Document::parse(text, LETTERS) else { return text.to_string() };
    let keys: Vec<String> = doc.section("letters").map(|s| s.entries().iter().filter(|e| e.value.trim() == uuid).map(|e| e.key.clone()).collect()).unwrap_or_default();
    keys.iter().fold(text.to_string(), |t, k| transom_ini::edit::unset(&t, "letters", k).unwrap_or(t))
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

fn mount(v: &mut Vol, letter: char) -> Result<String, String> {
    match mount_as(v, letter) {
        // ntfs3 refuses to write to a volume marked dirty ("volume is dirty
        // and force flag is not set") or hibernated, with EINVAL. Forcing it
        // could damage what is on it; read-only keeps the files reachable.
        // Found on the Dell M4700: a USB drive left dirty by a crash during
        // a copy simply never appeared.
        Err(e) if matches!(v.fs.as_str(), "ntfs" | "ntfs3") && !v.readonly => {
            v.readonly = true;
            match mount_as(v, letter) {
                Ok(t) => {
                    v.needs_check = true;
                    Ok(t)
                }
                Err(_) => {
                    v.readonly = false;
                    Err(e)
                }
            }
        }
        r => r,
    }
}

fn mount_as(v: &Vol, letter: char) -> Result<String, String> {
    let target = format!("{VOLUMES}/{letter}");
    let _ = std::fs::create_dir_all(&target);
    if v.fs == "mtp" {
        return mount_phone(v, &target);
    }
    let users = 100;
    let (fs, data): (&str, String) = match v.fs.as_str() {
        "vfat" => ("vfat", format!("gid={users},umask=0002,utf8,shortname=mixed,errors=remount-ro")),
        "exfat" => ("exfat", format!("gid={users},umask=0002")),
        "ntfs" | "ntfs3" => ("ntfs3", format!("gid={users},umask=0002,iocharset=utf8")),
        other => (other, String::new()),
    };
    let mut flags = libc::MS_NOSUID | libc::MS_NODEV;
    if v.readonly {
        flags |= libc::MS_RDONLY;
    }
    // Bound first: a CString made inside the `if` would be freed before
    // mount() reads it.
    let (dev, dir, fs, data) = (c(&v.dev), c(&target), c(fs), c(&data));
    let data_ptr = if data.is_empty() { std::ptr::null() } else { data.as_ptr().cast() };
    let r = unsafe { libc::mount(dev.as_ptr(), dir.as_ptr(), fs.as_ptr(), flags, data_ptr) };
    if r != 0 {
        let e = std::io::Error::last_os_error();
        let _ = std::fs::remove_dir(&target);
        return Err(format!("{}: {e}", v.dev));
    }
    Ok(target)
}

fn unmount(letter: char) {
    let target = format!("{VOLUMES}/{letter}");
    unsafe { libc::umount2(c(&target).as_ptr(), libc::MNT_DETACH) };
    let _ = std::fs::remove_dir(&target);
}

/// Where authd sends eject requests (root only).
pub const SOCKET: &str = "/run/transom/volumes.sock";

struct State {
    /// Letter -> (volume, mount point).
    mounted: BTreeMap<char, Vol>,
    /// Devices ejected by the user: left alone until they go away.
    ejected: Vec<String>,
    /// Removable Linux volumes waiting to be opened, by the letter they
    /// will get.
    waiting: BTreeMap<char, Vol>,
    /// Devices opened on request: mounted like any other until they go.
    opened: Vec<String>,
    /// BitLocker volumes, by their letter: listed, not mounted.
    locked: BTreeMap<char, Vol>,
    /// BitLocker volumes unlocked (mounted read-only from their
    /// device-mapper device): letter -> (mapper name, the volume itself).
    unlocked: BTreeMap<char, (String, String)>,
    /// Internal disks an administrator approved: identity -> description.
    approved: BTreeMap<String, String>,
    /// The first start with approvals (no [approval] mark yet): the
    /// internal disks found while start-up settles are approved by
    /// themselves, as they were there before approvals began.
    approving_present: bool,
    /// Removable drives allowed for limited accounts until unplugged
    /// (their devices).
    allowed_once: Vec<String>,
    /// Network shares (R13), each mounted for one person: letter ->
    /// (\\server\share, their user number).
    network: BTreeMap<char, (String, u32)>,
}

impl State {
    fn write(&self) {
        let mut s = String::from("; Volumes mounted now (written by transom-volumes).\n");
        let limits = transom_config::limited();
        for (l, v) in &self.mounted {
            s += &format!("\n[{l}]\nuuid = {}\nlabel = {}\nfs = {}\npath = {VOLUMES}/{l}\ndevice = {}\nremovable = {}\nreadonly = {}\n", v.uuid, v.label, v.fs, v.dev, if v.removable { "yes" } else { "no" }, if v.readonly { "yes" } else { "no" });
            if v.needs_check {
                s += "needs_check = yes\n";
            }
            if self.unlocked.contains_key(l) {
                s += "unlocked = yes\n";
            }
            if v.removable {
                s += &format!("drive_id = {}\n", v.drive_id);
                if !self.for_limited(v, &limits) {
                    s += "blocked = yes\n";
                }
            }
        }
        for (l, (unc, owner)) in &self.network {
            let (server, share) = transom_config::drives::parse_unc(unc).map(|(a, b, _)| (a, b)).unwrap_or_default();
            s += &format!("\n[{l}]\nuuid = \nlabel = {share} ({server})\nfs = cifs\npath = {VOLUMES}/{l}\ndevice = {unc}\nremovable = no\nreadonly = no\nunc = {unc}\nowner = {owner}\n");
        }
        for (l, v) in &self.waiting {
            if v.needs_approval {
                // Nothing of what is on it until approved: only its letter
                // and what the disk itself is (for the administrator).
                s += &format!("\n[{l}]\nuuid = \nlabel = \nfs = \npath = {VOLUMES}/{l}\ndevice = {}\nremovable = no\nreadonly = yes\nwaiting = yes\napproval = yes\ndisk = {}\n", v.dev, v.disk_text);
                continue;
            }
            s += &format!("\n[{l}]\nuuid = {}\nlabel = {}\nfs = {}\npath = {VOLUMES}/{l}\ndevice = {}\nremovable = yes\nreadonly = no\nwaiting = yes\n", v.uuid, v.label, v.fs, v.dev);
        }
        // Not mounted, as the waiting ones (`waiting` keeps them out of
        // programs that only know that word), and `locked`.
        for (l, v) in &self.locked {
            s += &format!("\n[{l}]\nuuid = {}\nlabel = {}\nfs = {}\npath = {VOLUMES}/{l}\ndevice = {}\nremovable = {}\nreadonly = yes\nwaiting = yes\nlocked = yes\n", v.uuid, v.label, v.fs, v.dev, if v.removable { "yes" } else { "no" });
        }
        let tmp = format!("{MOUNTED}.new");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, MOUNTED);
        }
        self.sync_limited(None);
    }

    /// Whether limited accounts may use a mounted drive: an internal one
    /// always; a removable one when the USB block is off, or it is on the
    /// allow-list, or allowed until unplugged.
    fn for_limited(&self, v: &Vol, limits: &transom_config::Limited) -> bool {
        !v.removable || !limits.usb_blocked || limits.allows(&v.drive_id) || self.allowed_once.contains(&v.dev)
    }

    /// Brings each limited session's view of /volumes (its own mount
    /// namespace, transom-login's limited_view) up to date: the drives it
    /// may use are there, others not; `leaving`, a drive about to be
    /// ejected, is taken out of every view first.
    fn sync_limited(&self, leaving: Option<char>) {
        let sessions = limited_sessions();
        if sessions.is_empty() {
            return;
        }
        let limits = transom_config::limited();
        let noexec = limits.installed_only;
        // Each by its device number, as mountinfo shows it ("8:17").
        let want: Vec<(char, String)> = self
            .mounted
            .iter()
            .filter(|(l, v)| Some(**l) != leaving && self.for_limited(v, &limits))
            .filter_map(|(l, v)| {
                use std::os::unix::fs::MetadataExt;
                let r = std::fs::metadata(&v.dev).ok()?.rdev();
                Some((*l, format!("{}:{}", libc::major(r), libc::minor(r))))
            })
            .collect();
        for pid in sessions {
            // The session's own network drives too (theirs alone).
            let owner: Option<u32> = std::fs::read_to_string(format!("{}/{pid}", transom_config::drives::LIMITED_SESSIONS)).ok().and_then(|t| t.trim().parse().ok());
            let mut want = want.clone();
            for (l, (_, o)) in &self.network {
                if Some(*o) == owner && Some(*l) != leaving {
                    use std::os::unix::fs::MetadataExt;
                    if let Ok(m) = std::fs::metadata(format!("{VOLUMES}/{l}")) {
                        want.push((*l, format!("{}:{}", libc::major(m.dev()), libc::minor(m.dev()))));
                    }
                }
            }
            match into_view(pid, &want, noexec) {
                Ok(changes) if !changes.is_empty() => log(&format!("limited session {pid}: {}", changes.join(", "))),
                Ok(_) => {}
                Err(e) => log(&format!("limited session {pid}: its drives couldn't be brought up to date: {e}")),
            }
        }
    }

    /// Mounts what is new and lets go of what has gone.
    fn sync(&mut self) {
        // An unlocked BitLocker drive whose disk went away: closed.
        let lost: Vec<char> = self.unlocked.iter().filter(|(_, (_, raw))| !Path::new(raw).exists()).map(|(l, _)| *l).collect();
        for l in lost {
            unmount(l);
            self.mounted.remove(&l);
            if let Some((name, raw)) = self.unlocked.remove(&l) {
                close_mapper(&name);
                log(&format!("{l}: {raw} (unlocked BitLocker) went away"));
            }
        }
        let now = scan();
        // (A phone is gone when unplugged: it has no device file.)
        let gone: Vec<char> = self.mounted.iter().filter(|(_, v)| if v.fs == "mtp" { !now.iter().any(|n| n.dev == v.dev) } else { !Path::new(&v.dev).exists() || !now.iter().any(|n| n.dev == v.dev) && !still_mounted(&v.dev) }).map(|(l, _)| *l).collect();
        for l in gone {
            if let Some(v) = self.mounted.remove(&l) {
                unmount(l);
                log(&format!("{l}: {} ({}) went away", v.dev, if v.label.is_empty() { &v.fs } else { &v.label }));
            }
        }
        let kept = kept();
        self.ejected.retain(|d| Path::new(d).exists());
        // A phone's device ("mtp:BUS:NUM") is no path: kept while it is plugged in.
        self.opened.retain(|d| if d.starts_with("mtp:") { now.iter().any(|n| n.dev == *d) } else { Path::new(d).exists() });
        let mounted_devs: Vec<String> = self.mounted.values().map(|v| v.dev.clone()).collect();
        self.allowed_once.retain(|d| mounted_devs.contains(d));
        self.waiting.retain(|_, v| now.iter().any(|n| n.dev == v.dev));
        // A volume unlocked meanwhile (by another tool) is no longer BitLocker to blkid.
        self.locked.retain(|_, v| now.iter().any(|n| n.dev == v.dev && n.locked));
        for mut v in now {
            if self.mounted.values().any(|m| m.dev == v.dev) || self.ejected.contains(&v.dev) || self.waiting.values().any(|w| w.dev == v.dev) || self.locked.values().any(|w| w.dev == v.dev) {
                continue;
            }
            let taken: Vec<char> = self.mounted.keys().chain(self.waiting.keys()).chain(self.locked.keys()).chain(self.network.keys()).copied().collect();
            let mine = kept.iter().find(|(_, u)| **u == v.uuid).map(|(l, _)| *l).filter(|l| !taken.contains(l));
            let letter = mine.or_else(|| ('D'..='Z').find(|l| !taken.contains(l) && !kept.contains_key(l))).or_else(|| ('D'..='Z').find(|l| !taken.contains(l)));
            let Some(letter) = letter else {
                log(&format!("{}: no drive letter left", v.dev));
                continue;
            };
            // An internal disk opens only once an administrator approved it
            // (R13): one put in the computer is listed by its letter, and
            // nothing on it is read until then.
            if !v.removable && !self.approved.contains_key(&v.disk_id) {
                if self.approving_present {
                    log(&format!("{} ({}) approved: it was in the computer when drive approval began", v.disk_id, v.disk_text));
                    self.approved.insert(v.disk_id.clone(), v.disk_text.clone());
                    save_approvals(&self.approved);
                } else {
                    log(&format!("{letter}: {} on {} ({}) waits for an administrator's approval: a disk not approved before", v.dev, v.disk_id, v.disk_text));
                    if mine.is_none() {
                        keep(letter, &v.uuid);
                    }
                    v.needs_approval = true;
                    self.waiting.insert(letter, v);
                    continue;
                }
            }
            if v.locked {
                log(&format!("{letter}: {} ({}) is locked with BitLocker: listed, not opened", v.dev, if v.label.is_empty() { "no label" } else { &v.label }));
                if mine.is_none() {
                    keep(letter, &v.uuid);
                }
                self.locked.insert(letter, v);
                continue;
            }
            // One opened before (its letter kept by its UUID) opens by itself.
            // A phone always waits (it must be unlocked and set to file
            // transfer first), each time it is plugged in.
            if v.fs == "mtp" && !self.opened.contains(&v.dev) {
                log(&format!("{letter}: {} ({}) waits to be opened: a phone", v.dev, v.label));
                self.waiting.insert(letter, v);
                continue;
            }
            if v.removable && is_linux_fs(&v.fs) && !self.opened.contains(&v.dev) && mine.is_none() && !kept.values().any(|u| *u == v.uuid) {
                log(&format!("{letter}: {} ({}, {}) waits to be opened: a removable drive with a Linux file system, not opened before", v.dev, if v.label.is_empty() { "no label" } else { &v.label }, v.fs));
                self.waiting.insert(letter, v);
                continue;
            }
            match mount(&mut v, letter) {
                Ok(t) => {
                    let how = if v.needs_check {
                        ", read-only: it wasn't closed properly (pulled out while in use, or a crash); 'transom admin drive repair' (or Check and repair in File Explorer) makes it writable"
                    } else if v.readonly {
                        ", read-only"
                    } else {
                        ""
                    };
                    log(&format!("{letter}: {} ({}, {}) mounted at {t}{how}", v.dev, if v.label.is_empty() { "no label" } else { &v.label }, v.fs));
                    if mine.is_none() {
                        keep(letter, &v.uuid);
                    }
                    self.mounted.insert(letter, v);
                }
                Err(e) => log(&format!("can't mount {e}")),
            }
        }
        self.write();
    }
}

impl State {
    /// Lets go of a drive for checking (authd's "Check and repair"): it is
    /// unmounted (refused while files are open) and left alone, powered,
    /// until `restore`. Answers its device and file system.
    fn release(&mut self, letter: char) -> Result<String, String> {
        let Some(v) = self.mounted.get(&letter).cloned() else { return Err(format!("there is no drive {letter}:")) };
        if self.unlocked.contains_key(&letter) {
            return Err(format!("{letter}: is a BitLocker drive, open read-only: check it in Windows"));
        }
        self.sync_limited(Some(letter));
        let target = format!("{VOLUMES}/{letter}");
        unsafe { libc::sync() };
        if unsafe { libc::umount2(c(&target).as_ptr(), 0) } != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(libc::EBUSY) { format!("{letter}: is in use; close the files and programs using it, then try again") } else { format!("{letter}: {e}") });
        }
        let _ = std::fs::remove_dir(&target);
        self.mounted.remove(&letter);
        self.ejected.push(v.dev.clone());
        self.write();
        log(&format!("{letter}: {} let go of for checking", v.dev));
        Ok(format!("{}\t{}", v.dev, v.fs))
    }

    /// Gives a drive another letter, kept from then on. Another drive that
    /// isn't here now and kept that letter gets the next free one when it
    /// comes back.
    fn reletter(&mut self, from: char, to: char) -> Result<String, String> {
        let Some(v) = self.mounted.get(&from).cloned() else { return Err(format!("there is no drive {from}: that can be given another letter")) };
        if !('D'..='Z').contains(&to) {
            return Err("a drive's letter is D to Z".into());
        }
        if self.mounted.contains_key(&to) || self.waiting.contains_key(&to) || self.locked.contains_key(&to) || self.network.contains_key(&to) {
            return Err(format!("{to}: is taken"));
        }
        if v.uuid.is_empty() || v.fs == "mtp" || self.unlocked.contains_key(&from) {
            return Err(format!("{from}: can't keep another letter (a phone, an unlocked BitLocker drive, or one that doesn't say which it is)"));
        }
        self.sync_limited(Some(from));
        let target = format!("{VOLUMES}/{from}");
        unsafe { libc::sync() };
        if unsafe { libc::umount2(c(&target).as_ptr(), 0) } != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(libc::EBUSY) { format!("{from}: is in use; close the files and programs using it, then try again") } else { format!("{from}: {e}") });
        }
        let _ = std::fs::remove_dir(&target);
        self.mounted.remove(&from);
        if let Ok(text) = std::fs::read_to_string(LETTERS) {
            let _ = std::fs::write(LETTERS, without_letters_of(&text, &v.uuid));
        }
        keep(to, &v.uuid);
        self.sync();
        if self.mounted.contains_key(&to) { Ok(format!("{from}: is {to}: now")) } else { Err(format!("{from}: was closed, but didn't open as {to}: (transom log volumes says why)")) }
    }

    /// Unlocks a BitLocker drive with its password or recovery key (the
    /// 48 digits, with or without dashes) and mounts it read-only.
    fn unlock(&mut self, letter: char, secret: &str) -> Result<String, String> {
        if self.unlocked.contains_key(&letter) {
            return Ok(format!("{letter}: is unlocked"));
        }
        let Some(v) = self.locked.get(&letter).cloned() else { return Err(format!("{letter}: isn't a locked BitLocker drive")) };
        let name = format!("transom-bitlocker-{}", letter.to_ascii_lowercase());
        let secret = recovery_key_dashes(secret);
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("/usr/bin/cryptsetup")
            .args(["bitlkOpen", "--readonly", "--key-file=-", &v.dev, &name])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cryptsetup: {e}"))?;
        if let Some(mut i) = child.stdin.take() {
            let _ = i.write_all(secret.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| format!("cryptsetup: {e}"))?;
        if !out.status.success() {
            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
            log(&format!("{letter}: {} not unlocked: {msg}", v.dev));
            // cryptsetup's exit status 2: no key matched.
            return Err(if out.status.code() == Some(2) { "that password or recovery key isn't right for this drive".into() } else { format!("couldn't unlock it: {msg}") });
        }
        let mapper = format!("/dev/mapper/{name}");
        for _ in 0..30 {
            if Path::new(&mapper).exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let p = probe(&mapper);
        let fs = p.get("TYPE").cloned().unwrap_or_default();
        let label = p.get("LABEL").cloned().filter(|l| !l.is_empty()).unwrap_or_else(|| v.label.clone());
        let mut nv = Vol { dev: mapper, uuid: v.uuid.clone(), label, fs: fs.clone(), removable: v.removable, readonly: true, needs_check: false, locked: false, disk_id: v.disk_id.clone(), disk_text: v.disk_text.clone(), needs_approval: false, drive_id: v.drive_id.clone() };
        if !MOUNTABLE.contains(&fs.as_str()) {
            close_mapper(&name);
            return Err(format!("unlocked, but its file system ({}) can't be read", if fs.is_empty() { "unknown" } else { &fs }));
        }
        if let Err(e) = mount(&mut nv, letter) {
            close_mapper(&name);
            return Err(format!("unlocked, but it couldn't be mounted: {e}"));
        }
        log(&format!("{letter}: {} unlocked (BitLocker), {} mounted read-only", v.dev, nv.fs));
        self.locked.remove(&letter);
        self.unlocked.insert(letter, (name, v.dev.clone()));
        self.mounted.insert(letter, nv);
        self.write();
        Ok(format!("{letter}: is unlocked (read-only)"))
    }

    /// Opens a drive that waits (a removable Linux one): mounted now, and
    /// whenever the service looks again, until it is unplugged.
    fn open(&mut self, letter: char) -> Result<String, String> {
        if self.mounted.contains_key(&letter) {
            return Ok(format!("{letter}: is open"));
        }
        if self.locked.contains_key(&letter) {
            return Err(locked_text(letter));
        }
        if self.waiting.get(&letter).is_some_and(|v| v.needs_approval) {
            return Err(approval_text(letter));
        }
        let Some(v) = self.waiting.remove(&letter) else { return Err(format!("there is no drive {letter}: waiting to be opened")) };
        self.opened.push(v.dev.clone());
        self.sync();
        if self.mounted.contains_key(&letter) {
            Ok(format!("{letter}: opened"))
        } else {
            Err(format!("{letter}: couldn't be opened (transom log volumes says why)"))
        }
    }

    /// An administrator approves the disk drive `letter` is on (authd has
    /// asked): every volume on it opens, now and from then on.
    fn approve(&mut self, letter: char) -> Result<String, String> {
        let Some(v) = self.waiting.get(&letter).filter(|v| v.needs_approval).cloned() else {
            return Err(format!("drive {letter}: doesn't need approving"));
        };
        self.approved.insert(v.disk_id.clone(), v.disk_text.clone());
        save_approvals(&self.approved);
        self.waiting.retain(|_, w| w.disk_id != v.disk_id);
        log(&format!("{letter}: {} ({}) approved for everyone", v.disk_id, v.disk_text));
        self.sync();
        Ok(format!("{letter}: is approved for everyone on this computer ({})", v.disk_text))
    }

    /// Withdraws a disk's approval (by its identity, as `transom drives
    /// approved` lists it): its volumes close (files still open on them stay
    /// usable until closed) and wait for approval again.
    fn forget(&mut self, id: &str) -> Result<String, String> {
        let Some(what) = self.approved.remove(id) else { return Err(format!("no approved disk is called {id}")) };
        save_approvals(&self.approved);
        let on: Vec<char> = self.mounted.iter().filter(|(_, v)| v.disk_id == id).map(|(l, _)| *l).collect();
        for l in &on {
            unmount(*l);
            self.mounted.remove(l);
            if let Some((name, _)) = self.unlocked.remove(l) {
                close_mapper(&name);
            }
        }
        self.locked.retain(|_, v| v.disk_id != id);
        log(&format!("{id} ({what}): approval withdrawn; {} drive(s) closed", on.len()));
        self.sync();
        Ok(format!("{what}: approval withdrawn"))
    }

    /// An administrator allows a removable drive for limited accounts (authd
    /// asked): until it's unplugged (`once`), or always (authd has put it
    /// on the allow-list in system.ini; this looks again).
    fn allow(&mut self, letter: char, once: bool) -> Result<String, String> {
        let Some(v) = self.mounted.get(&letter).filter(|v| v.removable).cloned() else { return Err(format!("drive {letter}: isn't a removable drive in use")) };
        if once && !self.allowed_once.contains(&v.dev) {
            self.allowed_once.push(v.dev.clone());
        }
        log(&format!("{letter}: {} ({}) allowed for limited accounts{}", v.drive_id, if v.label.is_empty() { &v.fs } else { &v.label }, if once { " until it's unplugged" } else { ": on the allow-list" }));
        self.write();
        Ok(format!("{letter}: is allowed{}", if once { " until it's unplugged" } else { " from now on" }))
    }

    /// Mounts a network share for one person (R13; authd checked who asks):
    /// with their Kerberos ticket (`creds` None: cifs.upcall finds it by
    /// their number) or a name and password; their own (uid, gid, 0700),
    /// noexec for a limited account with installed programs only. `letter`
    /// None: the first free letter from Z backwards, as Windows maps.
    fn net_mount(&mut self, uid: u32, gid: u32, letter: Option<char>, unc: &str, creds: Option<(String, String, String)>) -> Result<String, String> {
        let (server, share, _) = transom_config::drives::parse_unc(unc).ok_or_else(|| format!("'{unc}' isn't a share's path, like \\\\server\\share"))?;
        let unc = format!("\\\\{server}\\{share}");
        if let Some((l, _)) = self.network.iter().find(|(_, (u, o))| u.eq_ignore_ascii_case(&unc) && *o == uid) {
            return Ok(format!("{l}"));
        }
        let kept = kept();
        let taken: Vec<char> = self.mounted.keys().chain(self.waiting.keys()).chain(self.locked.keys()).chain(self.network.keys()).copied().collect();
        let letter = match letter {
            Some(l) if taken.contains(&l) => return Err(format!("{l}: is in use")),
            Some(l) => l,
            None => ('D'..='Z').rev().find(|l| !taken.contains(l) && !kept.contains_key(l)).or_else(|| ('D'..='Z').rev().find(|l| !taken.contains(l))).ok_or("no drive letter is free")?,
        };
        use std::net::ToSocketAddrs;
        let ip = (server.as_str(), 445u16).to_socket_addrs().map_err(|e| format!("{server}: {e}"))?.next().ok_or_else(|| format!("{server}: not found"))?.ip();
        // Commas in a value are doubled, as the kernel's SMB client reads them.
        let esc = |v: &str| v.replace(',', ",,");
        let mut data = format!("unc=\\\\{server}\\{share},ip={ip},uid={uid},forceuid,gid={gid},forcegid,file_mode=0600,dir_mode=0700,soft,echo_interval=10");
        match &creds {
            None => data += &format!(",sec=krb5,cruid={uid}"),
            Some((user, domain, pw)) => {
                data += &format!(",username={},password={}", esc(user), esc(pw));
                if !domain.is_empty() {
                    data += &format!(",domain={}", esc(domain));
                }
            }
        }
        let target = format!("{VOLUMES}/{letter}");
        let _ = std::fs::create_dir_all(&target);
        let mut flags = libc::MS_NOSUID | libc::MS_NODEV;
        if transom_config::accounts::installed_only(uid) {
            flags |= libc::MS_NOEXEC;
        }
        let (src, dir, fs, d) = (c(&format!("//{server}/{share}")), c(&target), c("cifs"), c(&data));
        if unsafe { libc::mount(src.as_ptr(), dir.as_ptr(), fs.as_ptr(), flags, d.as_ptr().cast()) } != 0 {
            let e = std::io::Error::last_os_error();
            let _ = std::fs::remove_dir(&target);
            log(&format!("{unc} for uid {uid}: not mounted: {e}"));
            return Err(match e.raw_os_error() {
                Some(libc::EACCES) | Some(libc::EPERM) | Some(libc::ENOKEY) => format!("{unc}: access denied (the name and password, or your domain sign-in, aren't accepted there)"),
                Some(libc::ENOENT) | Some(libc::ENXIO) => format!("{unc}: there is no such share"),
                Some(libc::EHOSTUNREACH) | Some(libc::ETIMEDOUT) | Some(libc::ECONNREFUSED) => format!("{unc}: {server} doesn't answer"),
                _ => format!("{unc}: {e}"),
            });
        }
        log(&format!("{letter}: {unc} mounted for uid {uid}{}", if creds.is_none() { " (Kerberos)" } else { "" }));
        self.network.insert(letter, (unc, uid));
        self.write();
        Ok(format!("{letter}"))
    }

    /// Takes a network drive away (its owner, or root).
    fn net_unmount(&mut self, uid: u32, letter: char) -> Result<String, String> {
        match self.network.get(&letter) {
            Some((_, o)) if *o == uid || uid == 0 => {}
            _ => return Err(format!("{letter}: isn't one of your network drives")),
        }
        self.sync_limited(Some(letter));
        unmount(letter);
        let (unc, _) = self.network.remove(&letter).unwrap();
        log(&format!("{letter}: {unc} disconnected"));
        self.write();
        Ok(format!("{letter}: disconnected"))
    }

    /// A person's network drives, all taken away (they signed out).
    fn net_forget(&mut self, uid: u32) -> Result<String, String> {
        let mine: Vec<char> = self.network.iter().filter(|(_, (_, o))| *o == uid).map(|(l, _)| *l).collect();
        for l in &mine {
            let _ = self.net_unmount(0, *l);
        }
        Ok(format!("{} network drive(s) disconnected", mine.len()))
    }

    /// Mounts a drive let go of for checking again.
    fn restore(&mut self, dev: &str) -> Result<String, String> {
        self.ejected.retain(|d| d != dev);
        self.sync();
        Ok(format!("{dev} mounted again"))
    }

    /// "Safely remove": unmount (refused while files are open) and, for a
    /// USB drive, switch it off so it can be pulled out.
    fn eject(&mut self, letter: char) -> Result<String, String> {
        let Some(v) = self.mounted.get(&letter).cloned() else { return Err(format!("there is no drive {letter}:")) };
        self.sync_limited(Some(letter));
        let target = format!("{VOLUMES}/{letter}");
        unsafe { libc::sync() };
        if unsafe { libc::umount2(c(&target).as_ptr(), 0) } != 0 {
            let e = std::io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(libc::EBUSY) { format!("{letter}: is in use; close the files and programs using it, then try again") } else { format!("{letter}: {e}") });
        }
        let _ = std::fs::remove_dir(&target);
        self.mounted.remove(&letter);
        // An unlocked BitLocker drive is locked again; its own device is
        // the one switched off.
        let v = match self.unlocked.remove(&letter) {
            Some((name, raw)) => {
                close_mapper(&name);
                // An internal one: locked again (listed as locked), not
                // switched off.
                if !v.removable {
                    log(&format!("{letter}: {raw} locked again (BitLocker)"));
                    self.sync();
                    return Ok(format!("{letter}: is locked again"));
                }
                Vol { dev: raw, ..v }
            }
            None => v,
        };
        self.ejected.push(v.dev.clone());
        // A USB disk is switched off at its USB connection (its light
        // usually goes out), as Windows' safe removal does: it stays off
        // until it is unplugged and plugged in again. Deleting only the disk
        // left the USB device alive, and when the bus was disturbed (another
        // drive switched off) it was found again and mounted again (the
        // Dell M4700: a stick came back as F: after both were ejected).
        if v.removable {
            let name = v.dev.trim_start_matches("/dev/");
            if let Ok(real) = std::fs::canonicalize(format!("/sys/class/block/{name}")) {
                let disk = if real.join("partition").exists() { real.parent().map(|p| p.to_path_buf()) } else { Some(real) };
                if let Some(d) = disk {
                    match usb_device(&d) {
                        Some(usb) if std::fs::write(usb.join("remove"), "1").is_ok() => {}
                        _ => {
                            let _ = std::fs::write(d.join("device/delete"), "1");
                        }
                    }
                }
            }
        }
        self.write();
        log(&format!("{letter}: {} ejected", v.dev));
        Ok(format!("{letter}: can be removed now"))
    }
}

/// The USB device a disk is on: the nearest folder above it in sysfs with
/// a `remove` switch and a vendor ID (a port's device, not its interface).
fn usb_device(disk: &Path) -> Option<std::path::PathBuf> {
    let mut p = disk.to_path_buf();
    while p.pop() {
        if p.join("idVendor").is_file() && p.join("remove").exists() {
            return Some(p);
        }
        if p == Path::new("/sys/devices") {
            break;
        }
    }
    None
}

fn still_mounted(dev: &str) -> bool {
    std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default().lines().any(|l| l.split(" - ").nth(1).and_then(|r| r.split(' ').nth(1)) == Some(dev))
}

/// The kernel's device events (a netlink socket): wakes when a disk or
/// partition comes, goes or changes (a disc put in).
fn uevents() -> Option<i32> {
    unsafe {
        let fd = libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, libc::NETLINK_KOBJECT_UEVENT);
        if fd < 0 {
            return None;
        }
        let mut addr: libc::sockaddr_nl = std::mem::zeroed();
        addr.nl_family = libc::AF_NETLINK as u16;
        addr.nl_groups = 1;
        if libc::bind(fd, (&addr as *const libc::sockaddr_nl).cast(), std::mem::size_of::<libc::sockaddr_nl>() as u32) != 0 {
            return None;
        }
        Some(fd)
    }
}

fn main() {
    // A restart of this service finds its last run's mounts: let go of them
    // (deepest first; files open on them stay usable), so the drives are
    // mounted again below the new /volumes. Mounting over them hid every
    // drive (found on the Dell M4700, restarting the service by hand).
    let mut old: Vec<String> = std::fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split(' ').nth(4).map(String::from))
        .filter(|t| t == VOLUMES || t.starts_with(&format!("{VOLUMES}/")))
        .collect();
    old.sort_by_key(|t| std::cmp::Reverse(t.len()));
    for t in old {
        unsafe { libc::umount2(c(&t).as_ptr(), libc::MNT_DETACH) };
    }
    // /volumes is a small in-memory folder holding the mount points (the
    // system image itself is read-only).
    let _ = unsafe { libc::mount(c("volumes").as_ptr(), c(VOLUMES).as_ptr(), c("tmpfs").as_ptr(), libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC, c("mode=755,size=64k").as_ptr().cast()) };
    // BitLocker drives a last run unlocked are locked again.
    if let Ok(rd) = std::fs::read_dir("/dev/mapper") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with("transom-bitlocker-") {
                close_mapper(&n);
            }
        }
    }
    let (approved, started) = approvals();
    let mut st = State { mounted: BTreeMap::new(), ejected: Vec::new(), waiting: BTreeMap::new(), opened: Vec::new(), locked: BTreeMap::new(), unlocked: BTreeMap::new(), approved, approving_present: !started, allowed_once: Vec::new(), network: BTreeMap::new() };
    if !started {
        log("drive approval begins: the internal disks found while starting are approved");
    }
    // Listening first, then looking: a drive appearing between the two was
    // missed (found in the tests under load: a USB stick plugged in at
    // start-up sometimes never got its letter).
    let events = uevents();
    if events.is_none() {
        log("can't listen for device events; drives plugged in later won't get letters");
    }
    st.sync();
    // And looked at again a few times while start-up settles: a USB disk
    // still spinning up has no file system to see yet, and sends no event
    // when it has.
    let started = std::time::Instant::now();
    let mut rescans: Vec<u64> = vec![2, 5, 15];
    let _ = std::fs::remove_file(SOCKET);
    let listener = std::os::unix::net::UnixListener::bind(SOCKET).ok();
    use std::os::fd::AsRawFd;
    let mut fds = vec![libc::pollfd { fd: events.unwrap_or(-1), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: listener.as_ref().map_or(-1, |l| l.as_raw_fd()), events: libc::POLLIN, revents: 0 }];
    let mut buf = vec![0u8; 8192];
    loop {
        let timeout = match rescans.first() {
            Some(&at) => (std::time::Duration::from_secs(at).saturating_sub(started.elapsed()).as_millis() as i32).max(0),
            None => -1,
        };
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if rescans.first().is_some_and(|&at| started.elapsed().as_secs() >= at) {
            rescans.remove(0);
            st.sync();
            // Start-up has settled: disks found from now on need approving.
            if rescans.is_empty() && st.approving_present {
                st.approving_present = false;
                save_approvals(&st.approved);
            }
        }
        if n == 0 {
            continue;
        }
        if n < 0 {
            continue;
        }
        if fds[0].revents & libc::POLLIN != 0 {
            let n = unsafe { libc::recv(fds[0].fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
            let ev = if n > 0 { String::from_utf8_lossy(&buf[..n as usize]).into_owned() } else { String::new() };
            if ev.contains("SUBSYSTEM=block") {
                // Let the device settle (partition tables are read after the disk appears).
                std::thread::sleep(std::time::Duration::from_millis(500));
                st.sync();
            } else if ev.contains("SUBSYSTEM=usb") && ev.contains("DEVTYPE=usb_device") {
                // A phone (R14): udev's rules mark it (libmtp's, probing the
                // device if it isn't on their list) after the kernel's event.
                std::thread::sleep(std::time::Duration::from_millis(1500));
                st.sync();
            }
        }
        if fds[1].revents & libc::POLLIN != 0 {
            if let Some(Ok((conn, _))) = listener.as_ref().map(|l| l.accept()) {
                answer(&mut st, conn);
            }
        }
    }
}

/// The limited sessions running: their processes' numbers, from
/// drives::LIMITED_SESSIONS, each still alive and in a mount namespace other
/// than this service's (never the system's own view: changing that would
/// close drives for everyone).
fn limited_sessions() -> Vec<i32> {
    let mine = std::fs::read_link("/proc/self/ns/mnt").ok();
    let Ok(rd) = std::fs::read_dir(transom_config::drives::LIMITED_SESSIONS) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()))
        .filter(|pid| {
            let ns = std::fs::read_link(format!("/proc/{pid}/ns/mnt")).ok();
            let alive = ns.is_some();
            if !alive {
                let _ = std::fs::remove_file(format!("{}/{pid}", transom_config::drives::LIMITED_SESSIONS));
            }
            alive && ns != mine
        })
        .collect()
}

/// Makes one limited session's /volumes hold exactly `want` (letter,
/// device number): in a child process (entering a mount namespace needs a
/// process of one thread), each drive wanted is cloned from the system's
/// view first (open_tree), then the child enters the session's namespace,
/// takes out what isn't wanted (or is another device now) and puts in what
/// is missing (move_mount). Answers what changed.
fn into_view(pid: i32, want: &[(char, String)], noexec: bool) -> Result<Vec<String>, String> {
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    let ns = std::fs::File::open(format!("/proc/{pid}/ns/mnt")).map_err(|e| format!("its namespace: {e}"))?;
    let mut pipe = [0i32; 2];
    if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let child = unsafe { libc::fork() };
    if child < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    if child == 0 {
        unsafe { libc::close(pipe[0]) };
        let out = unsafe { std::fs::File::from_raw_fd(pipe[1]) };
        let code = view_child(&ns, want, noexec, out);
        unsafe { libc::_exit(code) };
    }
    unsafe { libc::close(pipe[1]) };
    let mut text = String::new();
    let _ = unsafe { std::fs::File::from(OwnedFd::from_raw_fd(pipe[0])) }.read_to_string(&mut text);
    let mut status = 0;
    unsafe { libc::waitpid(child, &mut status, 0) };
    let changes: Vec<String> = text.lines().map(String::from).collect();
    if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 {
        Ok(changes)
    } else {
        Err(changes.last().cloned().unwrap_or_else(|| "failed".into()))
    }
}

fn view_child(ns: &std::fs::File, want: &[(char, String)], noexec: bool, mut out: std::fs::File) -> i32 {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    const OPEN_TREE_CLONE: libc::c_uint = 1;
    const MOVE_MOUNT_F_EMPTY_PATH: libc::c_uint = 0x4;
    let mut trees = Vec::new();
    for (l, dev) in want {
        let p = c(&format!("{VOLUMES}/{l}"));
        let fd = unsafe { libc::syscall(libc::SYS_open_tree, libc::AT_FDCWD, p.as_ptr(), OPEN_TREE_CLONE | libc::O_CLOEXEC as libc::c_uint) };
        if fd < 0 {
            let _ = writeln!(out, "cloning {l}: {}", std::io::Error::last_os_error());
            return 1;
        }
        trees.push((*l, dev.clone(), fd as i32));
    }
    if unsafe { libc::setns(ns.as_raw_fd(), libc::CLONE_NEWNS) } != 0 {
        let _ = writeln!(out, "entering it: {}", std::io::Error::last_os_error());
        return 1;
    }
    // What is mounted under /volumes in the session's view now: letter -> device.
    let mut have: BTreeMap<char, String> = BTreeMap::new();
    for line in std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default().lines() {
        let target = line.split(' ').nth(4).unwrap_or("");
        let Some(l) = target.strip_prefix(&format!("{VOLUMES}/")).filter(|r| r.len() == 1).and_then(|r| r.chars().next()) else { continue };
        have.insert(l, line.split(' ').nth(2).unwrap_or("").to_string());
    }
    for (l, dev) in &have {
        if !want.iter().any(|(w, d)| w == l && d == dev) {
            let t = c(&format!("{VOLUMES}/{l}"));
            unsafe { libc::umount2(t.as_ptr(), libc::MNT_DETACH) };
            let _ = writeln!(out, "{l}: taken out");
        }
    }
    for (l, dev, fd) in trees {
        if have.get(&l) == Some(&dev) {
            continue;
        }
        let t = c(&format!("{VOLUMES}/{l}"));
        let r = unsafe { libc::syscall(libc::SYS_move_mount, fd, c"".as_ptr(), libc::AT_FDCWD, t.as_ptr(), MOVE_MOUNT_F_EMPTY_PATH) };
        if r != 0 {
            let _ = writeln!(out, "putting in {l}: {}", std::io::Error::last_os_error());
            return 1;
        }
        // Installed programs only: nothing runs from a drive in this view.
        if noexec {
            let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
            let ro = unsafe { libc::statvfs(t.as_ptr(), &mut vfs) } == 0 && vfs.f_flag & libc::ST_RDONLY != 0;
            let flags = libc::MS_BIND | libc::MS_REMOUNT | libc::MS_NOEXEC | libc::MS_NOSUID | libc::MS_NODEV | if ro { libc::MS_RDONLY } else { 0 };
            if unsafe { libc::mount(std::ptr::null(), t.as_ptr(), std::ptr::null(), flags, std::ptr::null()) } != 0 {
                let e = std::io::Error::last_os_error();
                unsafe { libc::umount2(t.as_ptr(), libc::MNT_DETACH) };
                let _ = writeln!(out, "making {l} noexec: {e}");
                return 1;
            }
        }
        let _ = writeln!(out, "{l}: put in");
    }
    0
}

/// What opening a drive on a disk not approved answers.
fn approval_text(letter: char) -> String {
    format!("drive {letter}: is a disk not approved on this computer yet: an administrator approves it (open it in File Explorer, or transom mount {letter})")
}

/// What opening a BitLocker drive answers.
fn locked_text(letter: char) -> String {
    format!("{letter}: is locked with BitLocker: unlock it with its password or recovery key (in File Explorer, or transom unlock {letter})")
}

fn close_mapper(name: &str) {
    let _ = std::process::Command::new("/usr/bin/cryptsetup").args(["close", name]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

/// A recovery key typed as 48 digits without dashes gets them (cryptsetup
/// takes it in Windows' form, eight groups of six); anything else (a
/// password) is left as it is.
fn recovery_key_dashes(s: &str) -> String {
    let t = s.trim();
    let digits: String = t.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if digits.len() == 48 && digits.chars().all(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '-' || c.is_whitespace()) {
        digits.as_bytes().chunks(6).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-")
    } else {
        s.to_string()
    }
}

/// The Linux file systems a removable drive isn't mounted with until asked.
fn is_linux_fs(fs: &str) -> bool {
    matches!(fs, "ext2" | "ext3" | "ext4" | "btrfs" | "xfs")
}

/// One request from authd: `eject D`, `open E`, `release D`, `restore DEV`,
/// `unlock D` (the password or recovery key on the next line), `approve E`,
/// `letter D F`, `forget IDENTITY`, `allow E once|always`, `reload -` (the allow-list
/// changed).
fn answer(st: &mut State, conn: std::os::unix::net::UnixStream) {
    use std::io::{BufRead, Write};
    let mut line = String::new();
    let mut r = std::io::BufReader::new(&conn);
    let _ = r.read_line(&mut line);
    let reply = match line.trim().split_once(' ') {
        Some(("unlock", l)) if l.len() == 1 => {
            let mut secret = String::new();
            let _ = r.read_line(&mut secret);
            st.unlock(l.chars().next().unwrap().to_ascii_uppercase(), secret.trim_end_matches(['\n', '\r']))
        }
        Some(("eject", l)) if l.len() == 1 => st.eject(l.chars().next().unwrap().to_ascii_uppercase()),
        Some(("release", l)) if l.len() == 1 => st.release(l.chars().next().unwrap().to_ascii_uppercase()),
        Some(("letter", ls)) if ls.len() == 3 && ls.is_ascii() => st.reletter(ls.as_bytes()[0].to_ascii_uppercase() as char, ls.as_bytes()[2].to_ascii_uppercase() as char),
        Some(("restore", dev)) if dev.starts_with("/dev/") => st.restore(dev),
        Some(("open", l)) if l.len() == 1 => st.open(l.chars().next().unwrap().to_ascii_uppercase()),
        Some(("approve", l)) if l.len() == 1 => st.approve(l.chars().next().unwrap().to_ascii_uppercase()),
        Some(("allow", rest)) => match rest.split_once(' ') {
            Some((l, how @ ("once" | "always"))) if l.len() == 1 => st.allow(l.chars().next().unwrap().to_ascii_uppercase(), how == "once"),
            _ => Err("allow takes a letter and once or always".into()),
        },
        // net-mount UID GID LETTER|* \\server\share, then (for a name and
        // password) three lines: name, domain, password.
        Some(("net-mount", rest)) => {
            let f: Vec<&str> = rest.splitn(4, ' ').collect();
            match (f.first().and_then(|u| u.parse::<u32>().ok()), f.get(1).and_then(|g| g.parse::<u32>().ok()), f.get(2), f.get(3)) {
                (Some(uid), Some(gid), Some(l), Some(unc)) => {
                    let letter = (l.len() == 1 && *l != "*").then(|| l.chars().next().unwrap().to_ascii_uppercase());
                    let mut lines = Vec::new();
                    for _ in 0..3 {
                        let mut x = String::new();
                        let _ = r.read_line(&mut x);
                        lines.push(x.trim_end_matches(['\n', '\r']).to_string());
                    }
                    let creds = (!lines[0].is_empty()).then(|| (lines[0].clone(), lines[1].clone(), lines[2].clone()));
                    st.net_mount(uid, gid, letter, unc.trim(), creds)
                }
                _ => Err("net-mount takes UID GID LETTER SHARE".into()),
            }
        }
        Some(("net-unmount", rest)) => match rest.split_once(' ') {
            Some((u, l)) if l.trim().len() == 1 => st.net_unmount(u.parse().unwrap_or(u32::MAX), l.trim().chars().next().unwrap().to_ascii_uppercase()),
            _ => Err("net-unmount takes UID LETTER".into()),
        },
        Some(("net-forget", u)) => st.net_forget(u.trim().parse().unwrap_or(u32::MAX)),
        Some(("reload", _)) => {
            st.write();
            Ok("looked again".into())
        }
        Some(("forget", id)) if !id.is_empty() => st.forget(id.trim()),
        _ => Err("unknown request".into()),
    };
    let mut w = &conn;
    let _ = match reply {
        Ok(t) => writeln!(w, "ok\t{t}"),
        Err(e) => writeln!(w, "error\t{e}"),
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn recovery_keys_get_their_dashes() {
        let k = "235818357951253979013365241120245575342914591910";
        assert_eq!(super::recovery_key_dashes(k), "235818-357951-253979-013365-241120-245575-342914-591910");
        assert_eq!(super::recovery_key_dashes("235818-357951-253979-013365-241120-245575-342914-591910"), "235818-357951-253979-013365-241120-245575-342914-591910");
        assert_eq!(super::recovery_key_dashes(" anaconda "), " anaconda ");
        assert_eq!(super::recovery_key_dashes("12345"), "12345");
    }

    #[test]
    fn a_volumes_old_letter_goes() {
        let text = "; mine\n[letters]\nD = 1234-ABCD\nE = other\n[approval]\nstarted = yes\n";
        assert_eq!(super::without_letters_of(text, "1234-ABCD"), text.replace("D = 1234-ABCD\n", ""));
        assert_eq!(super::without_letters_of(text, "none"), text);
    }

    #[test]
    fn linux_file_systems_wait() {
        for f in ["ext4", "ext2", "btrfs", "xfs"] {
            assert!(super::is_linux_fs(f), "{f}");
        }
        for f in ["vfat", "exfat", "ntfs", "ntfs3", "iso9660", "udf"] {
            assert!(!super::is_linux_fs(f), "{f}");
        }
    }

    #[test]
    fn blkid_escapes_are_undone() {
        assert_eq!(super::unescape("System\\ Reserved"), "System Reserved");
        assert_eq!(super::unescape("My\\ \\\"Disk\\\""), "My \"Disk\"");
        assert_eq!(super::unescape("a\\\\b"), "a\\b");
        assert_eq!(super::unescape("PLAIN"), "PLAIN");
    }

    #[test]
    fn partitions_windows_gives_no_letter() {
        let p = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<std::collections::BTreeMap<_, _>>();
        let hidden = super::hidden_partition;
        // GPT: the recovery partition, by type; makers' tool partitions by attribute.
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "gpt"), ("PART_ENTRY_TYPE", "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC"), ("TYPE", "ntfs")])));
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "gpt"), ("PART_ENTRY_TYPE", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"), ("PART_ENTRY_FLAGS", "0x8000000000000001")])));
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "gpt"), ("PART_ENTRY_TYPE", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"), ("PART_ENTRY_FLAGS", "0x4000000000000000")])));
        // A plain data partition (Windows' own volume, a data drive) gets one.
        assert!(!hidden(&p(&[("PART_ENTRY_SCHEME", "gpt"), ("PART_ENTRY_TYPE", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7"), ("PART_ENTRY_FLAGS", "0x0")])));
        assert!(!hidden(&p(&[("PART_ENTRY_SCHEME", "gpt"), ("PART_ENTRY_TYPE", "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7")])));
        // MBR: recovery and Dell's utility types; System Reserved by its name.
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "dos"), ("PART_ENTRY_TYPE", "0x27")])));
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "dos"), ("PART_ENTRY_TYPE", "0xde")])));
        assert!(hidden(&p(&[("PART_ENTRY_SCHEME", "dos"), ("PART_ENTRY_TYPE", "0x7"), ("LABEL", "System Reserved")])));
        assert!(!hidden(&p(&[("PART_ENTRY_SCHEME", "dos"), ("PART_ENTRY_TYPE", "0x7"), ("LABEL", "Windows")])));
        // MBR has no attribute bits: flags there (0x80, active) mean nothing here.
        assert!(!hidden(&p(&[("PART_ENTRY_SCHEME", "dos"), ("PART_ENTRY_TYPE", "0xc"), ("PART_ENTRY_FLAGS", "0x80")])));
        // A stick with no partition table, labelled so, still gets a letter.
        assert!(!hidden(&p(&[("TYPE", "vfat"), ("LABEL", "System Reserved")])));
    }

    #[test]
    fn disk_words() {
        assert_eq!(super::size_words(500_107_862_016), "500 GB");
        assert_eq!(super::size_words(3_000_592_982_016), "3 TB");
        assert_eq!(super::size_words(2_147_483_648), "2 GB");
        assert_eq!(super::size_words(1_500_000_000_000), "1.5 TB");
        assert_eq!(super::key_safe("serial-Samsung SSD 860:X/1"), "serial-samsung_ssd_860_x_1");
    }

    #[test]
    fn transoms_own() {
        for n in ["TRANSOM-SYSTEM", "TRANSOM-DATA", "TRANSOM-SWAP", "TRANSOM_LIVE", "TRANSOM_EFI"] {
            assert!(super::is_transoms(n), "{n}");
        }
        for n in ["", "STICK", "TRANSOMX", "Windows", "transom-data"] {
            assert!(!super::is_transoms(n), "{n}");
        }
    }
}

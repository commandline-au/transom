//! Installing Transom from the live disc onto a disk, and updates (roadmap
//! steps 13 and 14; docs/updates.md).
//!
//! The disk gets a GPT layout: a BIOS boot partition and an EFI system
//! partition (GRUB for both kinds of PC), the system partition
//! (TRANSOM-SYSTEM: the two system slots, /transom/A and /transom/B, and
//! GRUB's settings) and the data partition (TRANSOM-DATA: /config, /users,
//! /apps). Beside another system, the system, swap and data partitions go
//! in the disk's free space and GRUB in its EFI system partition, with a
//! boot entry of its own in the firmware and menu entries for the systems
//! found there. The live disc's files go to slot A, each checked against the
//! signed manifest. An update goes to the slot not in use; GRUB tries it
//! three times at most, and Transom marks it good once it has started.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use transom_config::updates::{self, Manifest, GRUBENV, KEYS, MEDIUM, SYSTEM_LABEL, with_medium_writable, write_env};

const WORK: &str = "/run/transom/install";
/// The system partition holds two slots of about 1.5 GB each, with room to grow.
const SYSTEM_SIZE: &str = "8GiB";
const MIN_DISK: u64 = 16_000_000_000;

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{cmd} {}: {}", args.join(" "), err.trim().lines().last().unwrap_or("failed")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn mount(dev: &str, at: &str, fstype: &str) -> Result<(), String> {
    fs::create_dir_all(at).map_err(|e| format!("{at}: {e}"))?;
    run("/usr/bin/mount", &["-t", fstype, dev, at]).map(|_| ())
}

/// Swap in GiB for a disk of `disk` bytes: the memory's size rounded up,
/// at most 16, leaving 6 GB for data after the system partition; 0 if
/// that leaves less than 1.
fn swap_size(disk: u64) -> u64 {
    let mem_kb: u64 = fs::read_to_string("/proc/meminfo").ok().and_then(|m| m.lines().find_map(|l| l.strip_prefix("MemTotal:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())).unwrap_or(0);
    let mem_gib = mem_kb.div_ceil(1024 * 1024).min(16);
    let room = (disk / (1 << 30)).saturating_sub(8 + 1 + 6);
    let s = mem_gib.min(room);
    if s >= 1 { s } else { 0 }
}

/// cryptsetup with the passphrase on its standard input (never on its
/// command line).
fn luks(args: &[&str], passphrase: &str) -> Result<(), String> {
    let mut child = Command::new("/usr/bin/cryptsetup").args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| format!("cryptsetup: {e}"))?;
    child.stdin.take().unwrap().write_all(passphrase.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("cryptsetup {}: {}", args[0], String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("failed")));
    }
    Ok(())
}

/// A disk's partition device: vda + 3 = vda3, nvme0n1 + 3 = nvme0n1p3.
/// A partition, as `sfdisk --dump` lists it (sectors).
#[derive(Debug, Clone, Default)]
struct Part {
    node: String,
    start: u64,
    size: u64,
    kind: String,
    name: String,
    uuid: String,
}

/// A disk's partition table, as `sfdisk --dump` lists it.
#[derive(Debug, Default)]
struct Table {
    label: String,
    first: u64,
    last: u64,
    sector: u64,
    parts: Vec<Part>,
}

fn parse_dump(text: &str) -> Table {
    let mut t = Table { sector: 512, ..Default::default() };
    for line in text.lines() {
        if let Some((node, rest)) = line.split_once(" : ") {
            let mut p = Part { node: node.trim().to_string(), ..Default::default() };
            // key=value, comma separated; a name is quoted (and may hold commas).
            let mut rest = rest.trim();
            while !rest.is_empty() {
                let Some((k, v)) = rest.split_once('=') else { break };
                let (value, next) = if let Some(q) = v.trim_start().strip_prefix('"') {
                    let end = q.find('"').unwrap_or(q.len());
                    (q[..end].to_string(), q.get(end + 1..).unwrap_or(""))
                } else {
                    let end = v.find(',').unwrap_or(v.len());
                    (v[..end].trim().to_string(), &v[end..])
                };
                match k.trim() {
                    "start" => p.start = value.parse().unwrap_or(0),
                    "size" => p.size = value.parse().unwrap_or(0),
                    "type" => p.kind = value.to_ascii_uppercase(),
                    "name" => p.name = value,
                    "uuid" => p.uuid = value.to_ascii_uppercase(),
                    _ => {}
                }
                rest = next.trim_start_matches([',', ' ']);
            }
            t.parts.push(p);
        } else if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            match k.trim() {
                "label" => t.label = v.to_string(),
                "first-lba" => t.first = v.parse().unwrap_or(0),
                "last-lba" => t.last = v.parse().unwrap_or(0),
                "sector-size" => t.sector = v.parse().unwrap_or(512),
                _ => {}
            }
        }
    }
    t
}

fn table(dev: &str) -> Result<Table, String> {
    let out = Command::new("/usr/bin/sfdisk").args(["--dump", dev]).output().map_err(|e| format!("sfdisk: {e}"))?;
    Ok(parse_dump(&String::from_utf8_lossy(&out.stdout)))
}

const ESP_TYPE: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const LINUX_TYPE: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
const SWAP_TYPE: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";

/// The largest free stretch of a partition table, 1 MiB aligned:
/// (first sector, sectors).
fn largest_gap(t: &Table) -> (u64, u64) {
    let align = (1 << 20) / t.sector.max(1);
    let up = |s: u64| s.div_ceil(align) * align;
    let mut parts: Vec<&Part> = t.parts.iter().collect();
    parts.sort_by_key(|p| p.start);
    let mut best = (0, 0);
    let mut cursor = up(t.first.max(align));
    for p in parts.iter().map(|p| (p.start, p.start + p.size)).chain(std::iter::once((t.last + 1, t.last + 1))) {
        if p.0 > cursor {
            let len = (p.0 - cursor) / align * align;
            if len > best.1 {
                best = (cursor, len);
            }
        }
        cursor = cursor.max(up(p.1));
    }
    best
}

/// Whether, and how, Transom can go beside what is on a disk: the free
/// stretch it would use, in bytes, or why not.
pub fn beside_room(disk: &str) -> Result<u64, String> {
    let t = table(&format!("/dev/{disk}"))?;
    if t.label != "gpt" {
        return Err(format!("{disk} has {} partition table; Transom goes beside another system only on a GPT disk (a UEFI PC's)", if t.label.is_empty() { "no".to_string() } else { format!("an {} (MBR)", t.label) }));
    }
    if !t.parts.iter().any(|p| p.kind == ESP_TYPE) {
        return Err(format!("{disk} has no EFI system partition to start from"));
    }
    if t.parts.iter().any(|p| p.name == SYSTEM_LABEL || p.name == "TRANSOM-DATA") {
        return Err(format!("{disk} has Transom on it already"));
    }
    let (_, len) = largest_gap(&t);
    let bytes = len * t.sector;
    if bytes < MIN_DISK {
        return Err(format!("{disk} has {} GB free in one stretch; Transom needs 16 GB (shrink a partition in its own system first)", bytes / 1_000_000_000));
    }
    Ok(bytes)
}

/// The whole disk a mounted folder is on (sr0, sda ...).
fn disk_of_mount(at: &str) -> Option<String> {
    let info = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let dev = info.lines().find(|l| l.split(' ').nth(4) == Some(at))?.split(" - ").nth(1)?.split(' ').nth(1)?.trim_start_matches("/dev/").to_string();
    // A partition's sysfs entry sits inside its disk's.
    let real = fs::canonicalize(format!("/sys/class/block/{dev}")).ok()?;
    if real.join("partition").exists() { real.parent()?.file_name().map(|n| n.to_string_lossy().into_owned()) } else { Some(dev) }
}

pub fn valid_disk(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) && Path::new(&format!("/sys/block/{name}")).exists()
}

/// Copies a file while hashing it; the result must match the manifest.
fn copy_checked(mut from: impl Read, to: &Path, want: &updates::FileEntry) -> Result<(), String> {
    let mut out = fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n_total = 0u64;
    loop {
        let n = from.read(&mut buf).map_err(|e| format!("reading {}: {e}", want.name))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", to.display()))?;
        n_total += n as u64;
    }
    out.sync_all().map_err(|e| format!("{}: {e}", to.display()))?;
    let got = updates::hex(&h.finalize());
    if got != want.sha256 || n_total != want.size {
        return Err(format!("{} is damaged (its checksum doesn't match the signed list)", want.name));
    }
    Ok(())
}

fn grub_cfg(others: &[(String, String)], esp_uuid: &str) -> String {
    grub_cfg_with(&other_entries(others, esp_uuid))
}

/// The boot menu's entries for the other systems found at install (Windows).
fn other_entries(others: &[(String, String)], esp_uuid: &str) -> String {
    let mut entries = String::new();
    for (name, path) in others {
        let hotkey = if name == "Windows" { " --hotkey=w" } else { "" };
        entries.push_str(&format!(
            "if [ \"$grub_platform\" = efi ]; then\n\
             \x20   menuentry \"{name}\"{hotkey} {{\n\
             \x20       search --no-floppy --fs-uuid --set=root {esp_uuid}\n\
             \x20       chainloader {path}\n\
             \x20   }}\n\
             fi\n"
        ));
    }
    entries
}

/// Marks a boot menu that takes the slot's own entries (menu.cfg).
const MENU_CFG_LINE: &str = "if [ -f /transom/$slot/menu.cfg ]; then source /transom/$slot/menu.cfg; fi\n";

/// The installed system's boot menu, with the other systems' entries.
fn grub_cfg_with(entries: &str) -> String {
    let timeout = if entries.trim().is_empty() { 3 } else { 5 };
    // UEFI: the slot's signed kernel image (Secure Boot covers it whole);
    // BIOS, or an older slot without one: its parts, from slot.cfg.
    let body = "\x20   if [ \"$grub_platform\" = efi ]; then\n\
                \x20       if [ \"$transom_extra\" = nomodeset -a -f /transom/$slot/transom-basic.efi ]; then chainloader /transom/$slot/transom-basic.efi\n\
                \x20       elif [ \"$nonfree\" = no -a -f /transom/$slot/transom-nofree.efi ]; then chainloader /transom/$slot/transom-nofree.efi\n\
                \x20       elif [ -f /transom/$slot/transom.efi ]; then chainloader /transom/$slot/transom.efi\n\
                \x20       else source /transom/$slot/slot.cfg; fi\n\
                \x20   else\n\
                \x20       source /transom/$slot/slot.cfg\n\
                \x20   fi\n";
    format!(
        "# Written by the Transom installer (docs/updates.md). It starts the system slot\n\
         # that worked (good_slot); after an update, the new slot (next_slot) for up to\n\
         # three tries. Transom marks a slot good once it has started properly.\n\
         serial --unit=0 --speed=115200\n\
         terminal_input serial console\n\
         terminal_output serial console\n\
         set timeout={timeout}\n\
         search --no-floppy --set=root --label {SYSTEM_LABEL}\n\
         load_env\n\
         if [ -z \"$good_slot\" ]; then set good_slot=A; fi\n\
         set slot=\"$good_slot\"\n\
         if [ -n \"$next_slot\" ]; then\n\
         \x20   if [ \"$tries\" = \"3\" ]; then set tries=2; set slot=\"$next_slot\"\n\
         \x20   elif [ \"$tries\" = \"2\" ]; then set tries=1; set slot=\"$next_slot\"\n\
         \x20   elif [ \"$tries\" = \"1\" ]; then set tries=0; set slot=\"$next_slot\"\n\
         \x20   else set next_slot=; set tries=; fi\n\
         \x20   save_env next_slot tries\n\
         fi\n\
         menuentry \"Transom\" {{\n\
         {body}\
         }}\n\
         menuentry \"Transom: the system that worked before (slot $good_slot)\" {{\n\
         \x20   set slot=\"$good_slot\"\n\
         {body}\
         }}\n\
         menuentry \"Transom (basic graphics)\" {{\n\
         \x20   set transom_extra=nomodeset\n\
         \x20   insmod all_video\n\
         \x20   set gfxpayload=1024x768x32,1024x768,auto\n\
         {body}\
         }}\n\
         menuentry \"Transom without manufacturer drivers\" {{\n\
         \x20   set nonfree=no\n\
         {body}\
         }}\n\
         # Entries the slot brings (the memory test ...), from the eighth update.\n\
         {MENU_CFG_LINE}\
         {entries}"
    )
}

/// A boot menu written before slots brought their own entries, written
/// again with the line that takes them: once, at an update. The other
/// systems' entries (after Transom's) are kept as they are. Checked with
/// grub-script-check first; the old file is kept as grub.cfg.old.
fn refresh_grub_cfg(path: &Path) -> Result<bool, String> {
    let old = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !old.starts_with("# Written by the Transom installer") {
        return Ok(false);
    }
    // The last Transom entry's title before R16 ("non-free" read as "costs
    // money"): a menu that already takes the slots' entries only has it
    // renamed.
    const OLD_LAST: &str = "menuentry \"Transom without non-free firmware\" {";
    const LAST: &str = "menuentry \"Transom without manufacturer drivers\" {";
    let new = if old.contains("menu.cfg") {
        if !old.contains(OLD_LAST) {
            return Ok(false);
        }
        old.replacen(OLD_LAST, LAST, 1)
    } else {
        let at = old.find(OLD_LAST).or_else(|| old.find(LAST)).ok_or("the boot menu isn't one the installer wrote")?;
        let end = old[at..].find("\n}\n").ok_or("the boot menu's last Transom entry has no end")? + at + 3;
        grub_cfg_with(&old[end..])
    };
    let tmp = path.with_extension("cfg.new");
    fs::write(&tmp, &new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    if Path::new("/usr/bin/grub-script-check").exists() {
        let ok = Command::new("/usr/bin/grub-script-check").arg(&tmp).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = fs::remove_file(&tmp);
            return Err("the new boot menu didn't pass grub-script-check; the old one stays".into());
        }
    }
    fs::copy(path, path.with_extension("cfg.old")).map_err(|e| format!("keeping the old boot menu: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// The new system's first settings, from the installer's screens.
#[derive(Debug, Clone)]
pub struct Setup {
    pub hostname: String,
    /// desktop, server or both (design 8: the profile just sets the roles).
    pub profile: String,
    pub name: String,
    pub full_name: String,
    password: String,
    /// The data partition's encryption passphrase (LUKS); empty: none.
    passphrase: String,
    pub timezone: String,
    pub keyboard: String,
    /// Start with the non-free firmware pack (docs/hardware.md).
    pub nonfree: bool,
}

impl Setup {
    pub fn new(hostname: &str, profile: &str, name: &str, full_name: &str, password: &str, passphrase: &str) -> Result<Setup, String> {
        let h = hostname.trim();
        if h.is_empty() || h.len() > 63 || !h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || h.starts_with('-') || h.ends_with('-') {
            return Err(format!("'{h}' can't be a computer name (letters, digits and '-', at most 63)"));
        }
        if !["desktop", "server", "both"].contains(&profile) {
            return Err(format!("'{profile}' isn't a profile (desktop, server or both)"));
        }
        Ok(Setup { hostname: h.to_ascii_lowercase(), profile: profile.into(), name: name.into(), full_name: full_name.replace([':', '\n'], " ").trim().into(), password: password.into(), passphrase: passphrase.into(), timezone: "UTC".into(), keyboard: "us".into(), nonfree: true })
    }

    /// The time zone and keyboard layout, checked as system.ini takes them.
    pub fn region(mut self, timezone: &str, keyboard: &str) -> Result<Setup, String> {
        let test = format!("[system]\ntimezone = {timezone}\nkeyboard = {keyboard}\n");
        let mut doc = transom_config::transom_ini::Document::parse(&fs::read_to_string(transom_config::DEFAULTS).unwrap_or_default(), "system.ini").map_err(|e| e.to_string())?;
        doc.layer(transom_config::transom_ini::Document::parse(&test, "installer").map_err(|e| e.to_string())?);
        transom_config::Config::from_doc(doc).map_err(|e| e.message.clone())?;
        self.timezone = timezone.into();
        self.keyboard = keyboard.into();
        Ok(self)
    }

    /// system.ini for the new system: its name, and for a server the
    /// Server profile (docs/roles.md).
    pub(crate) fn system_ini(&self) -> String {
        let mut s = format!("; Written by the Transom installer. Change it with Settings or transom admin config.\n[system]\nhostname = {}\ntimezone = {}\nkeyboard = {}\n", self.hostname, self.timezone, self.keyboard);
        if self.profile == "server" {
            s.push_str("\n; The Server profile: no desktop, nor its services.\n[roles.desktop]\nenabled = no\n\n[startup]\nseatd = no\nbluetooth = no\nprinting = no\ndiscovery = no\n");
        }
        s
    }

    /// The first administrator's account and password files.
    pub(crate) fn accounts(&self) -> Result<(String, String), String> {
        use transom_config::transom_ini::edit;
        let sec = format!("accounts.{}", self.name);
        let mut a = String::from("; Accounts (docs/accounts.md). The installer made the first one.\n");
        if !self.full_name.is_empty() {
            a = edit::set(&a, &sec, "full_name", &self.full_name)?;
        }
        a = edit::set(&a, &sec, "role", "administrator")?;
        a = edit::set(&a, &sec, "uid", "1000")?;
        let p = edit::set("", &self.name, "hash", &transom_config::password::hash(&self.password)?)?;
        let p = edit::set(&p, &self.name, "changed", &transom_config::accounts::today().to_string())?;
        Ok((a, p))
    }
}

pub fn describe_install(disk: &str, setup: Option<&Setup>, beside: bool) -> String {
    let base = if beside { describe_beside(disk) } else { describe_disk(disk) };
    match setup {
        Some(s) => format!("{base}; the new computer is called {} ({}), with the administrator {}{}{}", s.hostname, s.profile, s.name, if s.passphrase.is_empty() { "" } else { ", its data encrypted" }, if s.nonfree { "" } else { ", without manufacturer drivers" }),
        None => base,
    }
}

fn describe_disk(disk: &str) -> String {
    let size = fs::read_to_string(format!("/sys/block/{disk}/size")).ok().and_then(|s| s.trim().parse::<u64>().ok()).map_or(String::new(), |s| format!(", {} GB", s * 512 / 1_000_000_000));
    let model = fs::read_to_string(format!("/sys/block/{disk}/device/model")).map(|m| format!(" {}", m.trim())).unwrap_or_default();
    format!("install Transom on {disk}{model}{size}, ERASING EVERYTHING ON IT")
}

fn describe_beside(disk: &str) -> String {
    let model = fs::read_to_string(format!("/sys/block/{disk}/device/model")).map(|m| format!(" {}", m.trim())).unwrap_or_default();
    let free = beside_room(disk).map(|b| format!(", in its {} GB of free space", b / 1_000_000_000)).unwrap_or_default();
    format!("install Transom on {disk}{model}{free}, beside what is on it (its partitions are kept)")
}

/// The systems on an EFI system partition, for GRUB's menu: (name, path).
fn other_systems(esp: &Path) -> Vec<(String, String)> {
    let mut v = Vec::new();
    let Ok(dirs) = fs::read_dir(esp.join("EFI")) else { return v };
    let mut dirs: Vec<_> = dirs.flatten().filter(|d| d.path().is_dir()).collect();
    dirs.sort_by_key(|d| d.file_name());
    for d in dirs {
        let name = d.file_name().to_string_lossy().into_owned();
        if ["boot", "transom"].contains(&name.to_ascii_lowercase().as_str()) {
            continue;
        }
        let file = |rel: &str| d.path().join(rel).is_file().then(|| format!("/EFI/{name}/{rel}"));
        let found = if name.eq_ignore_ascii_case("microsoft") {
            file("Boot/bootmgfw.efi").map(|p| ("Windows".to_string(), p))
        } else {
            let any = fs::read_dir(d.path()).ok().and_then(|f| {
                let mut f: Vec<String> = f.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_ascii_lowercase().ends_with(".efi")).collect();
                f.sort();
                f.into_iter().next()
            });
            file("shimx64.efi").or_else(|| file("grubx64.efi")).or_else(|| any.and_then(|a| file(&a))).map(|p| (name.clone(), p))
        };
        v.extend(found);
    }
    v
}

/// GUID text to its bytes as UEFI stores them (first three fields little-endian).
fn guid_bytes(g: &str) -> Option<[u8; 16]> {
    let hex: String = g.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let b: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)).collect::<Result<_, _>>().ok()?;
    let mut o = [0u8; 16];
    o[..4].copy_from_slice(&[b[3], b[2], b[1], b[0]]);
    o[4..6].copy_from_slice(&[b[5], b[4]]);
    o[6..8].copy_from_slice(&[b[7], b[6]]);
    o[8..].copy_from_slice(&b[8..]);
    Some(o)
}

const EFI_GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const EFIVARS: &str = "/sys/firmware/efi/efivars";

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(std::iter::once(0)).flat_map(|u| u.to_le_bytes()).collect()
}

/// A firmware boot entry (EFI_LOAD_OPTION) for a file on a GPT partition.
fn load_option(label: &str, part_no: u32, p: &Part, path: &str) -> Option<Vec<u8>> {
    let mut dp = vec![4u8, 1, 42, 0];
    dp.extend_from_slice(&part_no.to_le_bytes());
    dp.extend_from_slice(&p.start.to_le_bytes());
    dp.extend_from_slice(&p.size.to_le_bytes());
    dp.extend_from_slice(&guid_bytes(&p.uuid)?);
    dp.extend_from_slice(&[2, 2]);
    let file = utf16z(path);
    dp.extend_from_slice(&[4, 4]);
    dp.extend_from_slice(&((4 + file.len()) as u16).to_le_bytes());
    dp.extend_from_slice(&file);
    dp.extend_from_slice(&[0x7f, 0xff, 4, 0]);
    let mut o = 1u32.to_le_bytes().to_vec();
    o.extend_from_slice(&(dp.len() as u16).to_le_bytes());
    o.extend_from_slice(&utf16z(label));
    o.extend_from_slice(&dp);
    Some(o)
}

/// efivarfs files are immutable until told otherwise.
fn efivar_writable(path: &Path) {
    use std::os::fd::AsRawFd;
    const FS_IOC_GETFLAGS: libc::c_ulong = 0x80086601;
    const FS_IOC_SETFLAGS: libc::c_ulong = 0x40086602;
    if let Ok(f) = fs::File::open(path) {
        let mut flags: libc::c_int = 0;
        unsafe {
            if libc::ioctl(f.as_raw_fd(), FS_IOC_GETFLAGS, &mut flags) == 0 {
                flags &= !0x10;
                libc::ioctl(f.as_raw_fd(), FS_IOC_SETFLAGS, &flags);
            }
        }
    }
}

fn efivar_write(name: &str, data: &[u8]) -> Result<(), String> {
    let path = PathBuf::from(format!("{EFIVARS}/{name}-{EFI_GLOBAL}"));
    if path.exists() {
        efivar_writable(&path);
    }
    let mut b = 7u32.to_le_bytes().to_vec();
    b.extend_from_slice(data);
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(&b).map_err(|e| format!("writing the firmware's {name}: {e}"))
}

/// Adds (or replaces) the firmware's "Transom" boot entry and puts it first.
fn firmware_entry(part_no: u32, esp: &Part, loader: &str) -> Result<(), String> {
    let option = load_option("Transom", part_no, esp, loader).ok_or("the EFI system partition has no GUID")?;
    let read = |name: &str| fs::read(format!("{EFIVARS}/{name}-{EFI_GLOBAL}")).ok().map(|b| b.get(4..).unwrap_or(&[]).to_vec());
    let label_of = |b: &[u8]| -> String {
        let units: Vec<u16> = b.get(6..).unwrap_or(&[]).chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|u| *u != 0).collect();
        String::from_utf16_lossy(&units)
    };
    let mut ours = None;
    let mut used = Vec::new();
    for n in 0..=0xFFFFu32 {
        let Some(b) = read(&format!("Boot{n:04X}")) else {
            if n > 64 && ours.is_some() {
                break;
            }
            continue;
        };
        used.push(n);
        if label_of(&b) == "Transom" && ours.is_none() {
            ours = Some(n);
        }
        if n > 64 && ours.is_some() {
            break;
        }
    }
    let n = ours.unwrap_or_else(|| (0..=0xFFFF).find(|i| !used.contains(i)).unwrap_or(0x7A7A));
    efivar_write(&format!("Boot{n:04X}"), &option)?;
    let mut order: Vec<u16> = read("BootOrder").unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).filter(|o| u32::from(*o) != n).collect();
    order.insert(0, n as u16);
    efivar_write("BootOrder", &order.iter().flat_map(|o| o.to_le_bytes()).collect::<Vec<u8>>())
}

/// Waits for a partition's device node.
/// Sets the boot flag of the protective MBR's one partition (byte 446).
fn mark_pmbr_active(dev: &str) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    let mut f = fs::OpenOptions::new().read(true).write(true).open(dev).map_err(|e| format!("{dev}: {e}"))?;
    let mut mbr = [0u8; 512];
    f.read_exact(&mut mbr).map_err(|e| format!("{dev}: {e}"))?;
    if mbr[510..512] != [0x55, 0xaa] || mbr[446 + 4] != 0xee {
        return Err(format!("{dev}: no protective MBR after partitioning"));
    }
    mbr[446] = 0x80;
    f.seek(SeekFrom::Start(0)).and_then(|_| f.write_all(&mbr)).and_then(|_| f.sync_all()).map_err(|e| format!("{dev}: {e}"))
}

fn wait_node(node: &str) {
    for _ in 0..50 {
        if Path::new(node).exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Ejects the drives transom-volumes has mounted from `disk` (its letters in
/// /run/transom/drives.ini). Anything else mounted from it (a data disk in
/// use) stays, and the install is then refused.
fn release_drives(disk: &str) {
    let Ok(text) = fs::read_to_string(transom_config::drives::MOUNTED) else { return };
    let Ok(doc) = transom_config::transom_ini::Document::parse(&text, transom_config::drives::MOUNTED) else { return };
    for s in doc.sections() {
        let on_disk = s.value("device").is_some_and(|d| part_of(d, disk));
        if on_disk && s.name.len() == 1 {
            let _ = crate::actions::eject(&s.name);
        }
    }
}

/// Whether a device node is the disk or one of its partitions (sda1 of
/// sda, nvme0n1p2 of nvme0n1; not sdaa of sda).
fn part_of(dev: &str, disk: &str) -> bool {
    let Some(rest) = dev.strip_prefix("/dev/").and_then(|d| d.strip_prefix(disk)) else { return false };
    if rest.is_empty() {
        return true;
    }
    // A disk whose name ends in a digit numbers its partitions after a p.
    let rest = if disk.ends_with(|c: char| c.is_ascii_digit()) {
        match rest.strip_prefix('p') {
            Some(r) => r,
            None => return false,
        }
    } else {
        rest
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

pub fn install(disk: &str, setup: Option<&Setup>, beside: bool) -> Result<String, String> {
    if updates::running_slot().is_some() {
        return Err("this is an installed Transom; install from the live disc or USB stick".into());
    }
    let text = fs::read_to_string(format!("{MEDIUM}/transom/manifest.ini")).map_err(|_| "the live medium has no transom/manifest.ini (an older image)".to_string())?;
    let sig = fs::read_to_string(format!("{MEDIUM}/transom/manifest.sig")).map_err(|_| "the live medium's manifest isn't signed".to_string())?;
    let key = updates::verify(text.as_bytes(), &sig, Path::new(KEYS))?;
    let m = Manifest::parse(&text)?;
    if disk_of_mount(MEDIUM).as_deref() == Some(disk) {
        return Err(format!("{disk} is the disc or stick Transom is running from"));
    }
    // The live session's drives on that disk (the PC's own disks, mounted
    // read-only as D:, E: ...) are let go first: installing over Windows
    // failed on the Dell M4700 with "sda is in use" until they were ejected
    // by hand. Beside another system they stay (its partitions are kept).
    if !beside {
        release_drives(disk);
    }
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    // Beside another system its partitions may be in use (the live
    // session's drives); they are left alone.
    if !beside && mounts.lines().any(|l| l.split(" - ").nth(1).and_then(|r| r.split(' ').nth(1)).is_some_and(|d| d.starts_with(&format!("/dev/{disk}")))) {
        return Err(format!("{disk} is in use (a partition on it is mounted, such as a data disk)"));
    }
    let size = if beside { beside_room(disk)? } else { fs::read_to_string(format!("/sys/block/{disk}/size")).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0) * 512 };
    if beside && !Path::new("/sys/firmware/efi").exists() {
        return Err("installing beside another system needs the live disc started the UEFI way (its firmware boot entry is written then)".into());
    }
    if size < MIN_DISK {
        return Err(format!("{disk} is too small ({} GB; Transom needs 16 GB)", size / 1_000_000_000));
    }
    let dev = format!("/dev/{disk}");
    let passphrase = setup.map(|s| s.passphrase.as_str()).unwrap_or("");
    // Swap for hibernation (and memory pressure), the size of the memory up
    // to 16 GiB, leaving the data partition 6 GB at least; encrypted with
    // the same passphrase when the data is (transom-boot opens both).
    let swap_gib = swap_size(size);
    let swap_line = if swap_gib > 0 { format!("size={swap_gib}GiB, type={SWAP_TYPE}, name=\"TRANSOM-SWAP\"\n") } else { String::new() };
    let (layout, args): (String, Vec<&str>) = if beside {
        // In the largest free stretch, after what is there; nothing wiped.
        let t = table(&dev)?;
        let (start, len) = largest_gap(&t);
        let sectors = |gib: u64| gib * (1 << 30) / t.sector;
        let system = sectors(8);
        let swap = sectors(swap_gib);
        let mut l = format!("start={start}, size={system}, type={LINUX_TYPE}, name=\"{SYSTEM_LABEL}\"\n");
        if swap > 0 {
            l.push_str(&format!("start={}, size={swap}, type={SWAP_TYPE}, name=\"TRANSOM-SWAP\"\n", start + system));
        }
        l.push_str(&format!("start={}, size={}, type={LINUX_TYPE}, name=\"TRANSOM-DATA\"\n", start + system + swap, len - system - swap));
        (l, vec!["--quiet", "--append", "--force", "--no-reread", "--wipe-partitions", "always"])
    } else {
        (
            format!(
                "label: gpt\nsize=1MiB, type=21686148-6449-6E6F-744E-656564454649, name=\"BIOS-BOOT\"\n\
                 size=300MiB, type={ESP_TYPE}, name=\"EFI\"\n\
                 size={SYSTEM_SIZE}, type={LINUX_TYPE}, name=\"{SYSTEM_LABEL}\"\n\
                 {swap_line}type={LINUX_TYPE}, name=\"TRANSOM-DATA\"\n"
            ),
            vec!["--quiet", "--wipe", "always", "--wipe-partitions", "always"],
        )
    };
    let mut sf = Command::new("/usr/bin/sfdisk").args(&args).arg(&dev).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| format!("sfdisk: {e}"))?;
    sf.stdin.take().unwrap().write_all(layout.as_bytes()).map_err(|e| e.to_string())?;
    let out = sf.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("partitioning {disk}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if beside {
        // The kernel learns of the new partitions alone (the others may be in use).
        let _ = run("/usr/bin/partx", &["--add", &dev]);
    } else if !Path::new("/sys/firmware/efi").exists() {
        // Installing from a BIOS start: the protective MBR's partition is
        // marked active, as some BIOSes of about 2010 (HP's) start a disk
        // only then (GParted's pmbr_boot). Not on UEFI PCs, where a few
        // firmwares take an active protective MBR for an old MBR disk.
        mark_pmbr_active(&dev)?;
    }
    let _ = run("/usr/bin/udevadm", &["settle", "--timeout=10"]);
    let t = table(&dev)?;
    let named = |n: &str| t.parts.iter().find(|p| p.name == n).cloned();
    let esp = if beside { t.parts.iter().find(|p| p.kind == ESP_TYPE).cloned() } else { named("EFI") }.ok_or("the new partitions aren't there")?;
    let system_part = named(SYSTEM_LABEL).ok_or("the new partitions aren't there")?;
    let swap_part = if swap_gib > 0 { Some(named("TRANSOM-SWAP").ok_or("the new partitions aren't there")?) } else { None };
    let data_part = named("TRANSOM-DATA").ok_or("the new partitions aren't there")?;
    for p in [&esp, &system_part, &data_part].into_iter().chain(swap_part.iter()) {
        wait_node(&p.node);
    }
    if !beside {
        run("/usr/bin/mkfs.fat", &["-F", "32", "-n", "EFI", &esp.node])?;
    }
    // GRUB reads the system partition: no ext4 features newer than it knows.
    run("/usr/bin/mkfs.ext4", &["-q", "-F", "-L", SYSTEM_LABEL, "-O", "^orphan_file,^metadata_csum_seed", &system_part.node])?;
    if let (Some(sp), true) = (&swap_part, passphrase.is_empty()) {
        run("/usr/bin/mkswap", &["-L", "TRANSOM-SWAP", &sp.node])?;
    } else if let Some(sp) = &swap_part {
        luks(&["luksFormat", "--type", "luks2", "--batch-mode", "--label", "TRANSOM-SWAP-LOCKED", "--key-file=-", &sp.node], passphrase)?;
        luks(&["open", "--key-file=-", &sp.node, "transom-install-swap"], passphrase)?;
        let made = run("/usr/bin/mkswap", &["-L", "TRANSOM-SWAP", "/dev/mapper/transom-install-swap"]);
        let _ = run("/usr/bin/cryptsetup", &["close", "transom-install-swap"]);
        made?;
    }
    // The data partition, encrypted when asked (LUKS2, labelled so Transom
    // finds it; transom-init asks for the passphrase at start).
    let data_dev = if passphrase.is_empty() {
        data_part.node.clone()
    } else {
        luks(&["luksFormat", "--type", "luks2", "--batch-mode", "--label", "TRANSOM-DATA", "--key-file=-", &data_part.node], passphrase)?;
        luks(&["open", "--key-file=-", &data_part.node, "transom-install-data"], passphrase)?;
        "/dev/mapper/transom-install-data".to_string()
    };
    // 1% kept for the system, not ext4's 5% (init's reserve_less).
    let made = run("/usr/bin/mkfs.ext4", &["-q", "-F", "-m", "1", "-L", "TRANSOM-DATA", &data_dev]);
    if let Err(e) = made {
        if !passphrase.is_empty() {
            let _ = run("/usr/bin/cryptsetup", &["close", "transom-install-data"]);
        }
        return Err(e);
    }
    let sys = format!("{WORK}/system");
    let efi = format!("{WORK}/efi");
    mount(&system_part.node, &sys, "ext4")?;
    let result = (|| -> Result<(), String> {
        let slot = PathBuf::from(&sys).join("transom/A");
        fs::create_dir_all(&slot).map_err(|e| e.to_string())?;
        for f in &m.files {
            let src = fs::File::open(format!("{MEDIUM}/{}", f.iso_path)).map_err(|e| format!("{}: {e}", f.iso_path))?;
            copy_checked(src, &slot.join(&f.name), f)?;
        }
        fs::write(slot.join("manifest.ini"), &text).map_err(|e| e.to_string())?;
        fs::write(slot.join("manifest.sig"), &sig).map_err(|e| e.to_string())?;
        fs::create_dir_all(format!("{sys}/boot/grub")).map_err(|e| e.to_string())?;
        mount(&esp.node, &efi, "vfat")?;
        let others = if beside { other_systems(Path::new(&efi)) } else { Vec::new() };
        let esp_uuid = run("/usr/bin/blkid", &["-c", "/dev/null", "-o", "value", "-s", "UUID", &esp.node]).unwrap_or_default().trim().to_string();
        if let Err(e) = fs::write(format!("{sys}/boot/grub/grub.cfg"), grub_cfg(&others, &esp_uuid)) {
            let _ = run("/usr/bin/umount", &[&efi]);
            return Err(e.to_string());
        }
        let mut env = vec![("good_slot".to_string(), "A".to_string())];
        if setup.is_some_and(|s| !s.nonfree) {
            env.push(("nonfree".into(), "no".into()));
        }
        write_env(Path::new(&format!("{sys}/boot/grub/grubenv")), &env)?;
        let boot_dir = format!("--boot-directory={sys}/boot");
        let efi_dir = format!("--efi-directory={efi}");
        // UEFI: shim (Microsoft-signed), then the image's signed GRUB and
        // MokManager, from slot A (checked against the manifest as copied).
        let slot_a = PathBuf::from(&sys).join("transom/A");
        let signed = ["shimx64.efi", "grubx64.efi", "mmx64.efi"].iter().all(|f| slot_a.join(f).exists());
        let put = |dir: &str, loader: &str| -> Result<(), String> {
            let d = Path::new(&efi).join(dir);
            fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
            for (from, to) in [("shimx64.efi", loader), ("grubx64.efi", "grubx64.efi"), ("mmx64.efi", "mmx64.efi"), ("transom.cer", "transom.cer")] {
                if slot_a.join(from).exists() {
                    fs::copy(slot_a.join(from), d.join(to)).map_err(|e| format!("{to}: {e}"))?;
                }
            }
            Ok(())
        };
        let r = (|| -> Result<(), String> {
            if beside {
                // Its own folder (EFI/transom) and firmware entry; the
                // fallback path too when nothing else uses it.
                let fallback_free = !Path::new(&efi).join("EFI/BOOT/BOOTX64.EFI").exists() && !Path::new(&efi).join("EFI/Boot/bootx64.efi").exists();
                if signed {
                    put("EFI/transom", "shimx64.efi")?;
                    if fallback_free {
                        put("EFI/BOOT", "BOOTX64.EFI")?;
                    }
                } else {
                    run("/usr/bin/grub-install", &["--target=x86_64-efi", &efi_dir, &boot_dir, "--modules=part_gpt ext2", "--bootloader-id=transom", "--no-nvram"])?;
                    if fallback_free {
                        run("/usr/bin/grub-install", &["--target=x86_64-efi", &efi_dir, &boot_dir, "--modules=part_gpt ext2", "--removable", "--no-nvram"])?;
                    }
                }
                let n: u32 = esp.node.rsplit(|c: char| !c.is_ascii_digit()).next().and_then(|d| d.parse().ok()).unwrap_or(1);
                firmware_entry(n, &esp, if signed { "\\EFI\\transom\\shimx64.efi" } else { "\\EFI\\transom\\grubx64.efi" })
            } else {
                run("/usr/bin/grub-install", &["--target=i386-pc", &boot_dir, "--modules=part_gpt ext2", &dev])?;
                if signed {
                    put("EFI/BOOT", "BOOTX64.EFI")
                } else {
                    run("/usr/bin/grub-install", &["--target=x86_64-efi", &efi_dir, &boot_dir, "--modules=part_gpt ext2", "--removable", "--no-nvram"]).map(|_| ())
                }
            }
        })();
        let _ = run("/usr/bin/umount", &[&efi]);
        r
    })();
    let _ = Command::new("/usr/bin/sync").status();
    let _ = run("/usr/bin/umount", &[&sys]);
    let close = || {
        if !passphrase.is_empty() {
            let _ = run("/usr/bin/cryptsetup", &["close", "transom-install-data"]);
        }
    };
    if let Err(e) = result {
        close();
        return Err(e);
    }
    // The new system's first settings and its first administrator, on its
    // data partition (its /config).
    let mut recovery = None;
    if let Some(s) = setup {
        let data = format!("{WORK}/data");
        if let Err(e) = mount(&data_dev, &data, "ext4") {
            close();
            return Err(e);
        }
        let r = (|| -> Result<String, String> {
            use std::os::unix::fs::PermissionsExt;
            let config = PathBuf::from(&data).join("config");
            fs::create_dir_all(&config).map_err(|e| e.to_string())?;
            let _ = fs::set_permissions(&config, fs::Permissions::from_mode(0o755));
            fs::write(config.join("system.ini"), s.system_ini()).map_err(|e| e.to_string())?;
            let (acc, pw) = s.accounts()?;
            fs::write(config.join("accounts.ini"), acc).map_err(|e| e.to_string())?;
            fs::write(config.join("passwords.ini"), pw).map_err(|e| e.to_string())?;
            fs::set_permissions(config.join("passwords.ini"), fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            // The recovery key (R15): its hash kept, the key shown once.
            let key = crate::recovery::generate()?;
            let text = crate::recovery::file_text(&key)?;
            fs::write(config.join("recovery.ini"), text).map_err(|e| e.to_string())?;
            fs::set_permissions(config.join("recovery.ini"), fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
            Ok(key)
        })();
        let _ = Command::new("/usr/bin/sync").status();
        let _ = run("/usr/bin/umount", &[&data]);
        close();
        recovery = Some(r?);
    }
    close();
    Ok(format!(
        "Installed Transom {} on {disk} (signed by {key}). Remove the disc or stick and restart: transom reboot{}",
        m.version,
        recovery.map(|k| format!("\nRecovery key: {k}\nWrite it down or save it, and keep it apart from the computer: with it, a forgotten password can be reset at the sign-in screen (Forgot password)."))
            .unwrap_or_default()
    ))
}

fn is_web(source: &str) -> bool {
    source.starts_with("https://") || source.starts_with("http://")
}

/// Whether a file is what the manifest lists.
fn is_file(at: &Path, want: &updates::FileEntry) -> bool {
    if fs::metadata(at).map_or(true, |m| !m.is_file() || m.len() != want.size) {
        return false;
    }
    let Ok(mut f) = fs::File::open(at) else { return false };
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return updates::hex(&h.finalize()) == want.sha256,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
}

/// A file partly downloaded, by the hash it is to have: gone on with only
/// for the same file.
fn part_name(want: &updates::FileEntry) -> String {
    format!("{}.{}.part", want.name, &want.sha256[..16])
}

/// How long to wait after a download broke off, and how often it may break
/// off without a byte more.
const AGAIN_AFTER: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 0 } else { 10 });
const TRIES: u32 = 6;

/// Downloads one of an update's files into `dir`, going on from where an
/// earlier download stopped (a dropped connection now, or the computer
/// switched off last time). What has come stays when it fails.
fn download(url: &str, dir: &Path, want: &updates::FileEntry) -> Result<(), String> {
    let part = dir.join(part_name(want));
    let have = || fs::metadata(&part).map_or(0, |m| m.len());
    let mut idle = 0;
    loop {
        let before = have();
        if before > want.size {
            fs::remove_file(&part).map_err(|e| e.to_string())?;
            continue;
        }
        if before == want.size {
            break;
        }
        let out = Command::new("/usr/bin/curl")
            // Given up on when nothing comes for a minute, not after a time:
            // a slow line may take hours.
            .args(["-fsSL", "--proto", "=https,http", "--connect-timeout", "30", "--speed-limit", "1", "--speed-time", "60"])
            .args(["--max-filesize", &(want.size - before).to_string(), "-C", &before.to_string(), "-o"])
            .arg(&part)
            .arg(url)
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        let now = have();
        if out.status.success() && now < want.size {
            return Err(format!("{} is shorter on the server than the signed list says", want.name));
        }
        if !out.status.success() {
            // 33: the server can't send part of a file.
            if out.status.code() == Some(33) {
                let _ = fs::remove_file(&part);
            }
            idle = if now > before { 0 } else { idle + 1 };
            // 22: the server answered with an error (not there, say).
            if idle >= TRIES || (out.status.code() == Some(22) && idle >= 2) {
                return Err(format!("{url} couldn't be downloaded: {} ({} of {} MB are kept for the next try)", String::from_utf8_lossy(&out.stderr).trim(), now >> 20, want.size >> 20));
            }
            std::thread::sleep(AGAIN_AFTER);
        }
    }
    if !is_file(&part, want) {
        let _ = fs::remove_file(&part);
        return Err(format!("{} is damaged (its checksum doesn't match the signed list)", want.name));
    }
    fs::File::open(&part).and_then(|f| f.sync_all()).map_err(|e| format!("{}: {e}", part.display()))?;
    fs::rename(&part, dir.join(&want.name)).map_err(|e| format!("{}: {e}", want.name))
}

/// Where a web address has the update's files: in a folder named by its
/// serial, so a new one is put beside the one being downloaded, or with the
/// manifest itself.
fn files_at(source: &str, m: &Manifest) -> String {
    let source = source.trim_end_matches('/');
    let own = format!("{source}/{}", m.serial);
    let there = Command::new("/usr/bin/curl").args(["-fsSL", "--proto", "=https,http", "--retry", "5", "--max-time", "120", "-o", "/dev/null", &format!("{own}/slot.cfg")]).status();
    if there.is_ok_and(|s| s.success()) { own } else { source.to_string() }
}

/// An update's files in `dir`, all checked against the manifest: those there
/// already (an earlier download that stopped), then those the running system
/// has too (`running`: its folder), then from the source. Anything else in
/// the folder goes. Says how many bytes the source had to give.
fn gather(source: &str, m: &Manifest, dir: &Path, running: Option<(&Path, &Manifest)>) -> Result<u64, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !m.files.iter().any(|f| f.name == name || part_name(f) == name) {
            let _ = if e.path().is_dir() { fs::remove_dir_all(e.path()) } else { fs::remove_file(e.path()) };
        }
    }
    let web = is_web(source).then(|| files_at(source, m));
    let mut given = 0;
    for f in &m.files {
        let to = dir.join(&f.name);
        if is_file(&to, f) {
            continue;
        }
        let _ = fs::remove_file(&to);
        if let Some((at, _)) = running.filter(|(_, r)| r.files.iter().any(|c| c.name == f.name && c.sha256 == f.sha256)) {
            if fs::File::open(at.join(&f.name)).map_err(|e| e.to_string()).and_then(|src| copy_checked(src, &to, f)).is_ok() {
                continue;
            }
            let _ = fs::remove_file(&to);
        }
        match &web {
            Some(base) => download(&format!("{base}/{}", f.name), dir, f)?,
            None => copy_checked(open_source(source, &f.name)?, &to, f)?,
        }
        given += f.size;
    }
    Ok(given)
}

/// Reads one of an update's files: from a folder, or over HTTPS.
fn open_source(source: &str, name: &str) -> Result<Box<dyn Read>, String> {
    if is_web(source) {
        let url = format!("{}/{name}", source.trim_end_matches('/'));
        let child = Command::new("/usr/bin/curl").args(["-fsSL", "--proto", "=https,http", &url]).stdout(std::process::Stdio::piped()).spawn().map_err(|e| format!("curl: {e}"))?;
        Ok(Box::new(child.stdout.unwrap()))
    } else {
        Ok(Box::new(fs::File::open(Path::new(source).join(name)).map_err(|e| format!("{source}/{name}: {e}"))?))
    }
}

fn read_text(source: &str, name: &str) -> Result<String, String> {
    let mut s = String::new();
    open_source(source, name)?.read_to_string(&mut s).map_err(|e| format!("{name}: {e}"))?;
    if s.is_empty() {
        return Err(format!("{source}/{name} couldn't be read"));
    }
    Ok(s)
}

/// The running system's manifest.
pub fn running() -> Result<(String, Manifest), String> {
    let slot = updates::running_slot().ok_or("this isn't an installed Transom (updates are for installed systems)")?;
    let m = Manifest::parse(&fs::read_to_string(format!("{MEDIUM}/transom/{slot}/manifest.ini")).map_err(|e| format!("the running slot's manifest: {e}"))?)?;
    Ok((slot, m))
}

pub fn describe_update(source: &str) -> String {
    format!("install the Transom update from {source} (it starts at the next restart)")
}

pub fn update(source: &str) -> Result<String, String> {
    // One at a time: the automatic one, or one asked for.
    static BUSY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _busy = match BUSY.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return Err("an update is being downloaded or installed already".into()),
    };
    let (slot, current) = running()?;
    let text = read_text(source, "manifest.ini")?;
    let sig = read_text(source, "manifest.sig").map_err(|_| "the update has no signature (manifest.sig)".to_string())?;
    let key = updates::verify(text.as_bytes(), &sig, Path::new(KEYS))?;
    let m = Manifest::parse(&text)?;
    m.is_for(&current)?;
    if m.serial <= current.serial {
        return Err(format!("the update ({} serial {}) isn't newer than the running system (serial {})", m.version, m.serial, current.serial));
    }
    let spare = updates::other(&slot);
    with_medium_writable(|| {
        let dir = PathBuf::from(format!("{MEDIUM}/transom/{spare}"));
        let env_path = Path::new(GRUBENV);
        let mut env = updates::grubenv_parse(&fs::read_to_string(env_path).unwrap_or_default());
        // The spare slot is about to change: don't let GRUB try it meanwhile.
        updates::set(&mut env, "next_slot", "");
        updates::set(&mut env, "tries", "");
        write_env(env_path, &env)?;
        // (Without its manifest the folder is no system, only files for one:
        // a download that fails keeps them for the next try.)
        let from = PathBuf::from(format!("{MEDIUM}/transom/{slot}"));
        match gather(source, &m, &dir, Some((&from, &current))) {
            Ok(given) => {
                let all: u64 = m.files.iter().map(|f| f.size).sum();
                eprintln!("transom-authd: the update {} (serial {}) took {} MB of {} from {source}", m.version, m.serial, given >> 20, all >> 20);
            }
            Err(e) => {
                if !is_web(source) {
                    let _ = fs::remove_dir_all(&dir);
                }
                return Err(e);
            }
        }
        fs::write(dir.join("manifest.ini"), &text).map_err(|e| e.to_string())?;
        fs::write(dir.join("manifest.sig"), &sig).map_err(|e| e.to_string())?;
        updates::set(&mut env, "good_slot", &slot);
        updates::set(&mut env, "next_slot", spare);
        updates::set(&mut env, "tries", "3");
        write_env(env_path, &env)?;
        // An older boot menu takes the slots' own entries from now on.
        let menu = match refresh_grub_cfg(Path::new(&format!("{MEDIUM}/boot/grub/grub.cfg"))) {
            Ok(true) => " The boot menu was brought up to date (the old one is kept as grub.cfg.old).".to_string(),
            Ok(false) => String::new(),
            Err(e) => format!(" The boot menu wasn't changed: {e}."),
        };
        let _ = Command::new("/usr/bin/sync").status();
        Ok(menu)
    })
    .map(|menu| format!(
        "Transom {} (serial {}, signed by {key}) is ready in slot {spare}; it starts at the next restart (transom reboot). If it can't start three times, this system comes back.{menu}",
        m.version, m.serial
    ))
}


pub fn describe_firmware(on: bool) -> String {
    if on { "start this computer with the manufacturer drivers and firmware".into() } else { "start this computer without the manufacturer drivers and firmware (devices needing them stop working)".into() }
}

/// Whether an installed system starts with the non-free firmware pack
/// (`nonfree` in GRUB's environment; docs/hardware.md).
pub fn set_firmware(on: bool) -> Result<String, String> {
    if updates::running_slot().is_none() {
        return Err("the live disc's boot menu chooses this at each start (\"without manufacturer drivers\")".into());
    }
    let env_path = Path::new(GRUBENV);
    let mut env = updates::grubenv_parse(&fs::read_to_string(env_path).map_err(|e| format!("{GRUBENV}: {e}"))?);
    updates::set(&mut env, "nonfree", if on { "" } else { "no" });
    with_medium_writable(|| write_env(env_path, &env))?;
    Ok(if on { "From the next start, Transom uses the manufacturer drivers and firmware.".into() } else { "From the next start, Transom leaves out the manufacturer drivers and firmware, and the microcode.".into() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn partitions_of_a_disk() {
        assert!(super::part_of("/dev/sda1", "sda") && super::part_of("/dev/sda", "sda"));
        assert!(!super::part_of("/dev/sdaa1", "sda") && !super::part_of("/dev/sdb1", "sda"));
        assert!(super::part_of("/dev/nvme0n1p2", "nvme0n1") && !super::part_of("/dev/nvme0n10", "nvme0n1"));
    }

    use super::*;

    /// A web server for one folder that breaks every connection off after
    /// `bytes`, and notes what was asked for.
    fn serve(files: Vec<(String, Vec<u8>)>, bytes: usize) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                    head.push(b[0]);
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let from: usize = head.lines().find_map(|l| l.strip_prefix("Range: bytes=")).and_then(|r| r.trim_end_matches('-').parse().ok()).unwrap_or(0);
                log.lock().unwrap().push(format!("{path} {from}"));
                let Some((_, data)) = files.iter().find(|f| f.0 == path) else {
                    let _ = c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let rest = &data[from..];
                let first = if from > 0 { format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", data.len() - 1, data.len()) } else { "200 OK".into() };
                let _ = c.write_all(format!("HTTP/1.1 {first}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len()).as_bytes());
                let _ = c.write_all(&rest[..rest.len().min(bytes)]);
            }
        });
        (url, asked)
    }

    fn entry(name: &str, data: &[u8]) -> updates::FileEntry {
        updates::FileEntry { name: name.into(), sha256: updates::hex(&Sha256::digest(data)), size: data.len() as u64, iso_path: String::new() }
    }

    #[test]
    fn an_update_over_a_line_that_breaks_off() {
        let root = std::env::temp_dir().join(format!("transom-gather-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (dir, running) = (root.join("B"), root.join("A"));
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&running).unwrap();
        let system: Vec<u8> = (0..1_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let (slot, same) = (b"slot".to_vec(), b"the same firmware".to_vec());
        let m = Manifest { name: "t".into(), version: "2".into(), serial: 20, edition: String::new(), files: vec![entry("slot.cfg", &slot), entry("system.erofs", &system), entry("nonfree.erofs", &same)] };
        let old = Manifest { name: "t".into(), version: "1".into(), serial: 10, edition: String::new(), files: vec![entry("system.erofs", b"old"), entry("nonfree.erofs", &same)] };
        fs::write(running.join("nonfree.erofs"), &same).unwrap();
        // Left over in the spare slot: an older system's files.
        fs::write(dir.join("system.erofs"), b"older").unwrap();
        fs::write(dir.join("gone.img"), b"x").unwrap();
        // In a folder of its own; every connection gives 300 000 bytes.
        let (url, asked) = serve(vec![("/u/20/slot.cfg".into(), slot.clone()), ("/u/20/system.erofs".into(), system.clone())], 300_000);
        let given = gather(&format!("{url}/u/"), &m, &dir, Some((&running, &old))).unwrap();
        assert_eq!(given, (slot.len() + system.len()) as u64);
        assert!(m.files.iter().all(|f| is_file(&dir.join(&f.name), f)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        let asked = asked.lock().unwrap().clone();
        assert_eq!(asked[2..], ["/u/20/system.erofs 0", "/u/20/system.erofs 300000", "/u/20/system.erofs 600000", "/u/20/system.erofs 900000"].map(String::from));
        // All there: nothing more is fetched.
        assert_eq!(gather(&format!("{url}/u"), &m, &dir, None), Ok(0));

        // Beside the manifest (no folder by serial), gone on with what came
        // before the computer was switched off.
        fs::remove_file(dir.join("system.erofs")).unwrap();
        let f = &m.files[1];
        fs::write(dir.join(part_name(f)), &system[..999_000]).unwrap();
        let (url, asked) = serve(vec![("/slot.cfg".into(), slot.clone()), ("/system.erofs".into(), system.clone())], 300_000);
        assert_eq!(gather(&url, &m, &dir, None), Ok(f.size));
        assert_eq!(asked.lock().unwrap().last().unwrap(), "/system.erofs 999000");

        // Other bytes than the signed list's: refused, and not kept.
        fs::remove_file(dir.join("system.erofs")).unwrap();
        let mut bad = system.clone();
        bad[500_000] ^= 1;
        let (url, _) = serve(vec![("/system.erofs".into(), bad)], usize::MAX);
        assert!(gather(&url, &m, &dir, None).unwrap_err().contains("damaged"));
        assert!(!dir.join("system.erofs").exists() && !dir.join(part_name(f)).exists());
        // Not there: what came is kept.
        fs::write(dir.join(part_name(f)), &system[..5000]).unwrap();
        let (url, _) = serve(vec![], 0);
        assert!(gather(&url, &m, &dir, None).unwrap_err().contains("couldn't be downloaded"));
        assert_eq!(fs::metadata(dir.join(part_name(f))).unwrap().len(), 5000);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn boot_menu_refresh_keeps_other_systems() {
        let dir = std::env::temp_dir().join(format!("transom-grub-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("grub.cfg");
        // As the installer wrote it before slots brought their own entries.
        let others = vec![("Windows".to_string(), "/EFI/Microsoft/Boot/bootmgfw.efi".to_string())];
        let old = grub_cfg(&others, "ABCD-1234").replace("# Entries the slot brings (the memory test ...), from the eighth update.\n", "").replace(MENU_CFG_LINE, "");
        assert!(!old.contains("menu.cfg"));
        fs::write(&p, &old).unwrap();
        assert!(refresh_grub_cfg(&p).unwrap());
        let new = fs::read_to_string(&p).unwrap();
        assert!(new.contains(MENU_CFG_LINE) && new.contains("chainloader /EFI/Microsoft/Boot/bootmgfw.efi") && new.contains("set timeout=5"));
        assert_eq!(new, grub_cfg(&others, "ABCD-1234"));
        assert_eq!(fs::read_to_string(dir.join("grub.cfg.old")).unwrap(), old);
        // Once only.
        assert!(!refresh_grub_cfg(&p).unwrap());
        // A menu written before R16: its last entry's title is renamed.
        let before = grub_cfg(&others, "ABCD-1234").replace("Transom without manufacturer drivers", "Transom without non-free firmware");
        fs::write(&p, &before).unwrap();
        assert!(refresh_grub_cfg(&p).unwrap());
        assert_eq!(fs::read_to_string(&p).unwrap(), grub_cfg(&others, "ABCD-1234"));
        assert!(!refresh_grub_cfg(&p).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dump_and_gap() {
        let t = parse_dump("label: gpt\nlabel-id: X\ndevice: /dev/vda\nunit: sectors\nfirst-lba: 34\nlast-lba: 83886046\nsector-size: 512\n\n/dev/vda1 : start=        2048, size=      409600, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B, uuid=0D9C1B0E-1F2A-4B3C-8D4E-5F6A7B8C9D0E, name=\"EFI system partition\"\n/dev/vda2 : start=      411648, size=     4194304, type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, uuid=11111111-2222-3333-4444-555555555555, name=\"Basic data, partition\"\n");
        assert_eq!(t.label, "gpt");
        assert_eq!(t.parts.len(), 2);
        assert_eq!(t.parts[1].name, "Basic data, partition");
        assert_eq!(t.parts[0].kind, ESP_TYPE);
        assert_eq!(t.parts[1].start, 411648);
        let (start, len) = largest_gap(&t);
        assert_eq!(start, 411648 + 4194304);
        assert_eq!((start + len) % 2048, 0);
        assert!(start + len <= 83886047);
        assert_eq!(guid_bytes("C12A7328-F81F-11D2-BA4B-00A0C93EC93B").unwrap()[..4], [0x28, 0x73, 0x2A, 0xC1]);
    }
}

/// Reset a password (R15, the live disc's installer): a new password for an
/// account of the Transom installed on a disk of this computer, found by
/// its data partition (TRANSOM-DATA), opened with the passphrase if it is
/// encrypted. The account's vault key goes, as when an administrator sets
/// a password.
pub fn reset_password(name: &str, pw: &str, passphrase: &str) -> Result<String, String> {
    use transom_config::transom_ini::edit;
    let parts: Vec<String> = fs::read_dir("/sys/class/block")
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|e| fs::read_to_string(e.path().join("uevent")).is_ok_and(|u| u.lines().any(|l| l == "PARTNAME=TRANSOM-DATA")))
        .map(|e| format!("/dev/{}", e.file_name().to_string_lossy()))
        .collect();
    let dev = match parts.as_slice() {
        [] => return Err("no installed Transom was found on this computer's disks".into()),
        [one] => one.clone(),
        _ => return Err(format!("more than one installed Transom was found ({}); take out the disks that aren't this computer's", parts.join(", "))),
    };
    let encrypted = run("/usr/bin/blkid", &["-c", "/dev/null", "-o", "value", "-s", "TYPE", &dev]).unwrap_or_default().trim() == "crypto_LUKS";
    let mapped = "transom-reset-data";
    let data_dev = if encrypted {
        if passphrase.is_empty() {
            return Err("this Transom's files are encrypted: type its passphrase too".into());
        }
        luks(&["open", "--key-file=-", &dev, mapped], passphrase).map_err(|_| "that passphrase doesn't open its files".to_string())?;
        format!("/dev/mapper/{mapped}")
    } else {
        dev.clone()
    };
    let at = format!("{WORK}/reset");
    let result = mount(&data_dev, &at, "ext4").and_then(|()| {
        let r = (|| -> Result<String, String> {
            let config = PathBuf::from(&at).join("config");
            let acc_text = fs::read_to_string(config.join("accounts.ini")).map_err(|e| format!("its accounts: {e}"))?;
            if !acc_text.lines().any(|l| l.trim() == format!("[accounts.{name}]")) {
                return Err(format!("there is no account '{name}' on it"));
            }
            let pw_path = config.join("passwords.ini");
            let text = fs::read_to_string(&pw_path).unwrap_or_default();
            let t = edit::set(&text, name, "hash", &transom_config::password::hash(pw)?)?;
            let t = edit::set(&t, name, "changed", &transom_config::accounts::today().to_string())?;
            let t = edit::unset(&t, name, "vault")?;
            crate::actions::write_file(&pw_path.to_string_lossy(), &t, 0o600)?;
            Ok(format!("{name}'s password is changed. Restart without the USB stick and sign in with it (the saved passwords in the browser can't be read any more)."))
        })();
        let _ = Command::new("/usr/bin/sync").status();
        let _ = run("/usr/bin/umount", &[&at]);
        r
    });
    if encrypted {
        let _ = run("/usr/bin/cryptsetup", &["close", mapped]);
    }
    crate::log(&format!("reset a password on {dev}: {name}: {}", if result.is_ok() { "changed" } else { "not changed" }));
    result
}

/// Where an update installed unattended says it is ready (R15): read by the
/// desktop's tray (Restart to finish updating).
pub const READY: &str = "/run/transom/updates/ready";

/// Whether every connection up now is metered (R15): a phone's USB or
/// Bluetooth tethering, a mobile broadband modem, or a Wi-Fi network named
/// in [updates] metered. The reason, if so.
fn metered(named: &[String]) -> Option<String> {
    let mut any = false;
    let mut reasons = Vec::new();
    for e in fs::read_dir("/sys/class/net").ok()?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let p = e.path();
        if name == "lo" || p.join("bridge").exists() || ["wg", "tun", "tap", "ppp", "veth", "docker"].iter().any(|x| name.starts_with(x)) {
            continue;
        }
        if fs::read_to_string(p.join("operstate")).map_or(true, |s| s.trim() != "up") {
            continue;
        }
        any = true;
        let driver = fs::read_link(p.join("device/driver")).ok().and_then(|d| d.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
        if name.starts_with("bnep") || name.starts_with("wwan") || ["rndis_host", "ipheth", "qmi_wwan", "cdc_mbim"].contains(&driver.as_str()) {
            reasons.push(format!("{name} is a phone's or modem's connection"));
            continue;
        }
        if p.join("wireless").exists() || p.join("phy80211").exists() {
            let ssid = run("/usr/bin/iwctl", &["station", &name, "show"])
                .ok()
                .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix("Connected network").map(|v| v.trim().to_string())));
            match ssid {
                Some(s) if named.iter().any(|m| m.eq_ignore_ascii_case(&s)) => {
                    reasons.push(format!("the Wi-Fi network {s} is metered ([updates] metered)"));
                    continue;
                }
                _ => return None,
            }
        }
        return None;
    }
    (any && !reasons.is_empty()).then(|| reasons.join("; "))
}

/// `update-auto` from the update-check service (R15): installs the update
/// it found, unattended, when [updates] install = auto and the connection
/// isn't metered. Once in the spare slot it isn't fetched again.
pub fn auto_update(uid: u32) -> Result<String, String> {
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if uid != 0 {
        return Err("only the update-check service asks this".into());
    }
    let text = fs::read_to_string(transom_config::updates::AVAILABLE).map_err(|_| "no update was found".to_string())?;
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.trim_start().strip_prefix('=')).map(|v| v.trim().to_string()).unwrap_or_default();
    let (version, serial, url) = (get("version"), get("serial"), get("url"));
    let config = transom_config::Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map_err(|e| e.to_string())?.config;
    if !config.updates.auto {
        return Err("[updates] install isn't auto".into());
    }
    if config.updates.url.as_deref() != Some(url.as_str()) {
        return Err(format!("the update found came from {url}, not [updates] url"));
    }
    let ready = format!("version = {version}\nserial = {serial}\n");
    if fs::read_to_string(READY).is_ok_and(|r| r == ready) {
        return Ok(String::new());
    }
    // Already in the spare slot (an earlier run, before a restart of authd).
    let (slot, _) = running()?;
    let spare = updates::other(&slot);
    let in_spare = fs::read_to_string(format!("{MEDIUM}/transom/{spare}/manifest.ini")).ok().and_then(|t| Manifest::parse(&t).ok()).is_some_and(|m| m.serial.to_string() == serial);
    let env = updates::grubenv_parse(&fs::read_to_string(GRUBENV).unwrap_or_default());
    let next = env.iter().find(|(k, _)| k == "next_slot").map(|(_, v)| v.as_str()) == Some(spare);
    if in_spare && next {
        let _ = fs::write(READY, &ready);
        return Ok(String::new());
    }
    if let Some(why) = metered(&config.updates.metered) {
        crate::log(&format!("update {version}: not downloaded now: {why}"));
        return Ok(format!("waiting: {why}"));
    }
    if BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Ok("an update is being installed already".into());
    }
    crate::log(&format!("update {version} (serial {serial}): installing it automatically from {url}"));
    // A file:/// address is a folder (as `transom admin update install` takes it).
    let source = url.strip_prefix("file://").unwrap_or(&url);
    let r = update(source);
    BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    match r {
        Ok(m) => {
            let _ = fs::create_dir_all("/run/transom/updates");
            let _ = fs::write(READY, &ready);
            crate::log(&format!("update {version}: installed automatically: {m}"));
            Ok(m)
        }
        Err(e) => {
            crate::log(&format!("update {version}: the automatic install failed: {e}"));
            Err(e)
        }
    }
}

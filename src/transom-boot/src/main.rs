//! transom-boot: the whole of Transom's initramfs.
//!
//! The kernel runs this as PID 1. It finds the Transom medium, attaches the
//! system image and its dm-verity hash tree, mounts the verified image as the
//! new root and hands over to the real init. It is a static binary with no
//! other files around it, so there is nothing else in the initramfs to audit.
//!
//! Kernel command line (written by the bootloader config):
//!   transom.label=NAME       ISO volume label or GPT partition name of the medium
//!   transom.image=PATH       system image inside the medium (default /transom/system.erofs)
//!   transom.hashtree=PATH    its hash tree (default /transom/system.verity)
//!   transom.roothash=HEX     dm-verity root hash (sha256)
//!   transom.salt=HEX         dm-verity salt
//!   transom.blocks=N         number of 4 KiB data blocks in the image
//!   transom.slot=DIR         an installed system's slot (/transom/A or /transom/B):
//!                            the image, hash tree and firmware pack are read
//!                            from there (docs/updates.md). A signed kernel
//!                            image (UEFI) can't say which slot it is in: with
//!                            transom.label=TRANSOM-SYSTEM and no slot, the slot
//!                            is the one whose slot.cfg has this root hash
//!   transom.onfail=reboot    restart after 15 seconds if the system can't start
//!                            (installed slots: the bootloader then counts the
//!                            failed try and goes back to the slot that worked);
//!                            otherwise it stops and waits
//!   transom.init=PATH        program to run in the new root (default /sbin/init)
//!   transom.wait=SECONDS     how long to wait for the medium (default 30)
//!   transom.crashtest=boot   crash on purpose (tests that a crash's message
//!                            stays on screen; transom-init has =init)
//!   transom.nonfree.roothash=HEX, .salt=HEX, .blocks=N
//!                            the non-free firmware pack (/transom/nonfree.erofs
//!                            and .verity); without them it is not used

mod dm;
mod sys;

use std::fs;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

struct Args {
    label: String,
    image: String,
    hashtree: String,
    roothash: String,
    salt: String,
    blocks: u64,
    init: String,
    wait: u64,
    /// dm-verity root hash, salt and size of the non-free firmware pack.
    nonfree: Option<(String, String, u64)>,
    /// The folder on the medium holding the image (/transom, or a slot).
    slot: String,
    /// An installed system (a slot of the system partition).
    installed: bool,
    /// Whether transom.image / transom.hashtree were given.
    paths_given: bool,
}

/// Where the firmware pack is mounted in the system, and where the kernel
/// is told to look for firmware in it (before /usr/lib/firmware).
const NONFREE: &str = "/usr/lib/nonfree";

fn main() {
    std::panic::set_hook(Box::new(on_panic));
    if let Err(e) = boot() {
        out("");
        out(&format!("Transom could not start: {e}"));
        out("");
        let reboot = fs::read_to_string("/proc/cmdline").is_ok_and(|c| c.split_whitespace().any(|w| w == "transom.onfail=reboot"));
        if reboot {
            out("Restarting in 15 seconds: the previous system starts if this one fails again.");
            std::thread::sleep(Duration::from_secs(15));
            unsafe {
                libc::sync();
                libc::reboot(libc::RB_AUTOBOOT);
            }
        }
        out("The system is stopped. Check that the Transom disc or USB stick is");
        out("connected and undamaged, then restart the computer.");
        stop();
    }
}

/// Process 1 must never end (the kernel then panics, and its report
/// scrolls our message off the screen).
fn stop() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// A bug: the message goes to the kernel's log at emergency level, which
/// every console shows even with `quiet` (the kernel config has
/// CONSOLE_LOGLEVEL_QUIET=1), and the system stops with it on screen.
fn on_panic(info: &std::panic::PanicHookInfo) {
    use std::io::Write;
    let msg = format!("transom-boot crashed: {info}").replace('\n', " ");
    // The note after it goes the same way: the kernel prints its log from
    // a thread of its own (7.x), so a note written to the console directly
    // came out above the message it points to.
    let stopped = "The system is stopped. Please report the line above (a photo of the screen will do).";
    let logged = fs::OpenOptions::new()
        .write(true)
        .open("/dev/kmsg")
        .and_then(|mut k| k.write_all(format!("<0>{msg}\n").as_bytes()).and_then(|_| k.write_all(format!("<0>{stopped}\n").as_bytes())))
        .is_ok();
    if !logged {
        out(&msg);
        out(stopped);
    }
    stop();
}

/// A line on the console. Writing can fail (a console with nothing behind
/// it); that must not stop the start.
fn out(text: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn say(msg: &str) {
    out(&format!("transom-boot: {msg}"));
}

fn boot() -> Result<(), String> {
    sys::mount_basics()?;
    if let Some(instead) = sys::repair_stdio() {
        say(&format!("writing to {instead}"));
    }
    let cmdline = fs::read_to_string("/proc/cmdline").map_err(|e| format!("reading /proc/cmdline: {e}"))?;
    if cmdline.split_whitespace().any(|w| w == "transom.crashtest=boot") {
        panic!("a deliberate crash (transom.crashtest=boot), to test that a crash's message stays on screen");
    }
    let args = parse_args(&cmdline)?;

    say(&format!("looking for the Transom medium '{}'", args.label));
    let device = find_medium(&args.label, Duration::from_secs(args.wait))?;
    say(&format!("found it on /dev/{device}"));
    if args.installed {
        if let Some(d) = disk_of(&device) {
            let _ = SYSTEM_DISK.set(d);
        }
    }
    // An installed system's swap partition is where hibernation saves
    // memory: telling the kernel now, before anything is mounted for
    // writing, lets it restore a saved system (it doesn't return then). An
    // encrypted one is opened later, with the system image's cryptsetup.
    if args.installed && !swap_encrypted() {
        set_resume();
    }

    fs::create_dir_all("/run/medium").map_err(|e| e.to_string())?;
    // An installed system's partition is ext4 (trying FAT first left "Can't
    // find a valid FAT filesystem" in every installed start's log); the live
    // medium is a disc (iso9660) or a FAT stick.
    let kinds: &[&str] = if args.installed { &["ext4"] } else { &["iso9660", "vfat", "ext4"] };
    sys::mount_readonly(&format!("/dev/{device}"), "/run/medium", kinds)?;
    let mut args = args;
    if args.installed && args.slot == "/transom" {
        let matching: Vec<&str> = ["A", "B"]
            .into_iter()
            .filter(|s| fs::read_to_string(format!("/run/medium/transom/{s}/slot.cfg")).is_ok_and(|c| c.contains(&format!("transom.roothash={}", args.roothash))))
            .collect();
        let env = fs::read_to_string("/run/medium/boot/grub/grubenv").unwrap_or_default();
        let slot = pick_slot(&matching, &env).ok_or("no system slot has this system's root hash (the slot was replaced while starting?)")?;
        say(&format!("this is the system in slot {slot}"));
        args.slot = format!("/transom/{slot}");
        if !args.paths_given {
            args.image = format!("{}/system.erofs", args.slot);
            args.hashtree = format!("{}/system.verity", args.slot);
        }
    }

    let image = format!("/run/medium{}", args.image);
    let hashtree = format!("/run/medium{}", args.hashtree);
    let data = sys::loop_attach(&image)?;
    let hash = sys::loop_attach(&hashtree)?;

    let table = format!(
        "1 {data} {hash} 4096 4096 {blocks} 0 sha256 {root} {salt}",
        blocks = args.blocks,
        root = args.roothash,
        salt = args.salt
    );
    let dev = dm::create_readonly("transom-system", args.blocks * 8, "verity", &table)?;
    say("system image verified by dm-verity: every block is checked against the root hash as it is read");
    sys::mknod_block("/dev/transom-system", dev)?;

    fs::create_dir_all("/sysroot").map_err(|e| e.to_string())?;
    sys::mount_readonly("/dev/transom-system", "/sysroot", &["erofs"])
        .map_err(|e| format!("{e}\nThe system image failed verification or is damaged."))?;
    if !Path::new("/sysroot").join(args.init.trim_start_matches('/')).exists() {
        return Err(format!("the system image has no {}", args.init));
    }
    // An encrypted installed system: one passphrase opens its swap (then a
    // hibernated system comes back) and its data (so transom-init needn't
    // ask). Only read-only mounts so far, as resuming requires.
    if args.installed && swap_encrypted() {
        unlock_encrypted();
    }
    // The firmware pack is optional: if it can't be used, Transom still starts.
    match &args.nonfree {
        Some(pack) => match mount_nonfree(pack, &args.slot) {
            Ok(()) => say("manufacturer drivers and firmware verified and in use"),
            Err(e) => say(&format!("the manufacturer drivers and firmware can't be used, starting without them: {e}")),
        },
        None => say("starting without the manufacturer drivers and firmware"),
    }
    say("starting Transom");
    sys::switch_root("/sysroot", &args.init)
}

/// The slot started, from those holding this system's root hash: both do
/// when the same build went into the other slot as an update (a test, or a
/// build signed again with a higher serial); GRUB started the slot on
/// trial (`next_slot`) if there is one, else the good one.
fn pick_slot(matching: &[&str], grubenv: &str) -> Option<String> {
    if matching.len() > 1 {
        let get = |k: &str| grubenv.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(str::trim).unwrap_or("");
        for want in [get("next_slot"), get("good_slot")] {
            if matching.contains(&want) {
                return Some(want.to_string());
            }
        }
    }
    matching.first().map(|s| s.to_string())
}

fn mount_nonfree((roothash, salt, blocks): &(String, String, u64), slot: &str) -> Result<(), String> {
    let data = sys::loop_attach(&format!("/run/medium{slot}/nonfree.erofs"))?;
    let hash = sys::loop_attach(&format!("/run/medium{slot}/nonfree.verity"))?;
    let table = format!("1 {data} {hash} 4096 4096 {blocks} 0 sha256 {roothash} {salt}");
    let dev = dm::create_readonly("transom-nonfree", blocks * 8, "verity", &table)?;
    sys::mknod_block("/dev/transom-nonfree", dev)?;
    let at = format!("/sysroot{NONFREE}");
    sys::mount_readonly("/dev/transom-nonfree", &at, &["erofs"]).map_err(|e| format!("{e} (the pack failed verification or is damaged)"))?;
    // The kernel looks here first, then in /usr/lib/firmware. The path is
    // read when a driver asks for a file, so it applies inside the new root.
    fs::write("/sys/module/firmware_class/parameters/path", format!("{NONFREE}/firmware")).map_err(|e| format!("setting the firmware path: {e}"))
}

fn parse_args(cmdline: &str) -> Result<Args, String> {
    let get = |key: &str| cmdline.split_whitespace().find_map(|w| w.strip_prefix(key).and_then(|v| v.strip_prefix('='))).map(str::to_string);
    let need = |key: &str| get(key).ok_or_else(|| format!("the boot settings are missing {key}= (the bootloader configuration is incomplete)"));
    let hex = |key: &str| -> Result<String, String> {
        let v = need(key)?;
        if v.is_empty() || !v.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("{key}= must be hexadecimal"));
        }
        Ok(v.to_ascii_lowercase())
    };
    let roothash = hex("transom.roothash")?;
    if roothash.len() != 64 {
        return Err("transom.roothash= must be a 64-digit sha256 hash".into());
    }
    let label = need("transom.label")?;
    if label.len() > 32 || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("transom.label= may only contain letters, digits, '_' and '-' (32 at most)".into());
    }
    let nonfree = match get("transom.nonfree.roothash") {
        None => None,
        Some(_) => {
            let h = hex("transom.nonfree.roothash")?;
            if h.len() != 64 {
                return Err("transom.nonfree.roothash= must be a 64-digit sha256 hash".into());
            }
            let blocks = need("transom.nonfree.blocks")?.parse().map_err(|_| "transom.nonfree.blocks= must be a number".to_string())?;
            Some((h, hex("transom.nonfree.salt")?, blocks))
        }
    };
    let slot = get("transom.slot").unwrap_or_else(|| "/transom".into());
    if !slot.starts_with('/') || slot.contains("..") {
        return Err("transom.slot= must be a folder on the medium, like /transom/A".into());
    }
    let installed = slot != "/transom" || label == "TRANSOM-SYSTEM";
    let paths_given = get("transom.image").is_some() || get("transom.hashtree").is_some();
    Ok(Args {
        installed,
        paths_given,
        nonfree,
        label,
        image: get("transom.image").unwrap_or_else(|| format!("{slot}/system.erofs")),
        hashtree: get("transom.hashtree").unwrap_or_else(|| format!("{slot}/system.verity")),
        slot,
        roothash,
        salt: hex("transom.salt")?,
        blocks: need("transom.blocks")?.parse().map_err(|_| "transom.blocks= must be a number".to_string())?,
        init: get("transom.init").unwrap_or_else(|| "/sbin/init".into()),
        wait: get("transom.wait").and_then(|v| v.parse().ok()).unwrap_or(30),
    })
}

/// The partition with this GPT name, if any.
/// The disk an installed system starts from (its TRANSOM-SYSTEM partition's):
/// its swap and data partitions are looked for there only, so a USB stick
/// with partitions named like them isn't taken for them (the maintainer,
/// 2026-11-24: Transom remembers the disk it was installed to).
static SYSTEM_DISK: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The whole disk a partition is on (sda for sda2, nvme0n1 for nvme0n1p3).
fn disk_of(part: &str) -> Option<String> {
    let real = fs::canonicalize(format!("/sys/class/block/{part}")).ok()?;
    if !real.join("partition").exists() {
        return None;
    }
    real.parent()?.file_name().map(|n| n.to_string_lossy().into_owned())
}

fn partition_named(want: &str) -> Option<String> {
    let entries = fs::read_dir("/sys/class/block").ok()?;
    entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| SYSTEM_DISK.get().is_none_or(|d| disk_of(n).as_deref() == Some(d.as_str())))
        .find(|n| partition_name(n).as_deref() == Some(want))
}

/// Whether a partition holds LUKS (its first bytes).
fn is_luks(dev: &str) -> bool {
    use std::io::Read;
    let mut b = [0u8; 6];
    fs::File::open(format!("/dev/{dev}")).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"LUKS\xba\xbe"
}

fn swap_encrypted() -> bool {
    partition_named("TRANSOM-SWAP").is_some_and(|p| { let _ = sys::ensure_node(&p); is_luks(&p) })
}

/// Runs a program of the system image (cryptsetup, modprobe) in a child
/// with its own mounts, chrooted into /sysroot: the system's own tools,
/// checked by dm-verity like the rest of it; our mounts stay as they are.
fn in_system(args: &[&str], input: &str) -> bool {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(args[0]);
    cmd.args(&args[1..]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            if libc::unshare(libc::CLONE_NEWNS) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            for d in ["/dev", "/proc", "/sys", "/run"] {
                let src = std::ffi::CString::new(d).unwrap();
                let dst = std::ffi::CString::new(format!("/sysroot{d}")).unwrap();
                libc::mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), libc::MS_BIND | libc::MS_REC, std::ptr::null());
            }
            let root = std::ffi::CString::new("/sysroot").unwrap();
            if libc::chroot(root.as_ptr()) != 0 || libc::chdir(c"/".as_ptr()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let Ok(mut child) = cmd.spawn() else { return false };
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(input.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

/// The device numbers of an opened mapping (/dev/mapper/NAME).
fn mapper_dev(name: &str) -> Option<String> {
    for e in fs::read_dir("/sys/block").ok()?.flatten() {
        if fs::read_to_string(e.path().join("dm/name")).is_ok_and(|n| n.trim() == name) {
            return fs::read_to_string(e.path().join("dev")).ok().map(|d| d.trim().to_string());
        }
    }
    None
}

/// Asks for the passphrase on the console (the same words transom-init
/// uses), three tries, and opens the swap (resuming if a system was saved
/// there) and the data partition.
fn unlock_encrypted() {
    use std::io::{BufRead, Write};
    let Some(swap) = partition_named("TRANSOM-SWAP") else { return };
    let data = partition_named("TRANSOM-DATA");
    in_system(&["/usr/bin/modprobe", "dm_crypt"], "");
    let Ok(mut console) = fs::OpenOptions::new().read(true).write(true).open(sys::console_path()) else { return };
    for attempt in 1..=3 {
        let _ = write!(console, "\nThe data disk is encrypted. Passphrase: ");
        let _ = console.flush();
        let fd = std::os::fd::AsRawFd::as_raw_fd(&console);
        let mut tio: libc::termios = unsafe { std::mem::zeroed() };
        let have = unsafe { libc::tcgetattr(fd, &mut tio) } == 0;
        let old = tio;
        if have {
            tio.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &tio) };
        }
        let mut line = String::new();
        let read = std::io::BufReader::new(&console).read_line(&mut line);
        if have {
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &old) };
        }
        let _ = writeln!(console);
        if read.is_err() || read.as_ref().is_ok_and(|n| *n == 0) {
            return;
        }
        let pass = line.trim_end_matches(['\n', '\r']);
        if in_system(&["/usr/bin/cryptsetup", "open", "--key-file=-", &format!("/dev/{swap}"), "transom-swap"], pass) {
            let _ = writeln!(console, "Unlocked.");
            if let Some(d) = &data {
                in_system(&["/usr/bin/cryptsetup", "open", "--key-file=-", &format!("/dev/{d}"), "transom-data"], pass);
            }
            if let Some(dev) = mapper_dev("transom-swap") {
                say("encrypted swap open; restoring a saved system if there is one");
                let _ = fs::write("/sys/power/resume", dev);
            }
            return;
        }
        let _ = writeln!(console, "That passphrase doesn't open it{}.", if attempt < 3 { "; try again" } else { "" });
    }
}

/// Points the kernel at the partition named TRANSOM-SWAP, if there is one.
fn set_resume() {
    let Some(name) = partition_named("TRANSOM-SWAP") else { return };
    if let Ok(dev) = fs::read_to_string(format!("/sys/class/block/{name}/dev")) {
        say(&format!("swap for hibernation on /dev/{name}; restoring a saved system if there is one"));
        let _ = fs::write("/sys/power/resume", dev.trim());
    }
}

/// Waits for a block device whose ISO 9660 volume label or GPT partition name
/// is `label`. USB sticks and CD drives can take several seconds to appear.
fn find_medium(label: &str, wait: Duration) -> Result<String, String> {
    let deadline = Instant::now() + wait;
    let mut announced = false;
    loop {
        if let Ok(entries) = fs::read_dir("/sys/class/block") {
            let mut names: Vec<String> = entries.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            for name in names {
                if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("dm-") {
                    continue;
                }
                if partition_name(&name).as_deref() == Some(label) || iso_label(&name).as_deref() == Some(label) {
                    return Ok(name);
                }
            }
        }
        if Instant::now() > deadline {
            return Err(format!("no disc, USB stick or disk labelled '{label}' appeared within {} seconds", wait.as_secs()));
        }
        if !announced && Instant::now() + wait > deadline + Duration::from_secs(3) {
            say("still waiting for the medium (slow USB or CD drives can take a while)");
            announced = true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn partition_name(dev: &str) -> Option<String> {
    let uevent = fs::read_to_string(format!("/sys/class/block/{dev}/uevent")).ok()?;
    uevent.lines().find_map(|l| l.strip_prefix("PARTNAME=")).map(str::to_string)
}

/// The volume identifier of an ISO 9660 filesystem (primary volume descriptor at 32 KiB).
fn iso_label(dev: &str) -> Option<String> {
    sys::ensure_node(dev).ok()?;
    let f = fs::File::open(format!("/dev/{dev}")).ok()?;
    let mut pvd = [0u8; 72];
    f.read_exact_at(&mut pvd, 32768).ok()?;
    if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return None;
    }
    Some(String::from_utf8_lossy(&pvd[40..72]).trim_end().to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn slot_with_the_same_root_hash_as_the_other() {
        assert_eq!(super::pick_slot(&["A"], "good_slot=B\n").as_deref(), Some("A"));
        assert_eq!(super::pick_slot(&["A", "B"], "good_slot=A\nnext_slot=B\ntries=2\n").as_deref(), Some("B"));
        assert_eq!(super::pick_slot(&["A", "B"], "good_slot=B\n").as_deref(), Some("B"));
        assert_eq!(super::pick_slot(&["A", "B"], "").as_deref(), Some("A"));
        assert_eq!(super::pick_slot(&[], "good_slot=A\n"), None);
    }

    use super::parse_args;

    #[test]
    fn args() {
        let h = "a".repeat(64);
        let a = parse_args(&format!("quiet transom.label=TRANSOM_LIVE transom.roothash={h} transom.salt=00ff transom.blocks=1234")).unwrap();
        assert_eq!((a.label.as_str(), a.blocks, a.init.as_str(), a.wait), ("TRANSOM_LIVE", 1234, "/sbin/init", 30));
        assert!(a.nonfree.is_none());
        let a = parse_args(&format!("transom.label=X transom.roothash={h} transom.salt=00 transom.blocks=1 transom.nonfree.roothash={h} transom.nonfree.salt=ab transom.nonfree.blocks=7")).unwrap();
        assert_eq!(a.nonfree, Some((h.clone(), "ab".to_string(), 7)));
        assert!(parse_args(&format!("transom.label=X transom.roothash={h} transom.salt=00 transom.blocks=1 transom.nonfree.roothash={h}")).is_err());
        assert!(parse_args("transom.label=X transom.roothash=zz transom.salt=00 transom.blocks=1").is_err());
        assert!(parse_args(&format!("transom.label=bad/label transom.roothash={h} transom.salt=00 transom.blocks=1")).is_err());
    }
}

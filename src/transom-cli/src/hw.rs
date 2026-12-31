//! Hardware commands: the non-free firmware pack and the devices that use it.

use crate::Fail;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;
use transom_ini::Document;

/// Where transom-boot mounts the firmware pack.
pub const NONFREE: &str = "/usr/lib/nonfree";
const OPEN_FIRMWARE: &str = "/usr/lib/firmware";

/// `transom firmware`: whether the pack is in use, what it holds, and which
/// drivers in this PC load firmware from it (or would, when it is left out).
pub fn firmware() -> Result<(), Fail> {
    let in_use = mounted(NONFREE);
    if in_use {
        let pack = Document::load(&Path::new(NONFREE).join("pack.ini")).map_err(|e| e.to_string())?;
        println!("Manufacturer drivers and firmware (closed source, free of charge): in use (version {}), at {NONFREE}", pack.section("pack").and_then(|s| s.value("version")).unwrap_or("?"));
        for sec in pack.sections() {
            if let Some(name) = sec.name.strip_prefix("package.") {
                println!("  {:<16} {:<14} {}", name, sec.value("version").unwrap_or("?"), sec.value("licence").unwrap_or(""));
            }
        }
    } else {
        println!("Manufacturer drivers and firmware (closed source, free of charge): not in use (started without them)");
    }
    println!();

    let mut rows = Vec::new();
    for (driver, devices) in bound_drivers() {
        let wanted = module_firmware(&driver);
        if wanted.is_empty() {
            continue;
        }
        let open = wanted.iter().any(|f| exists_in(OPEN_FIRMWARE, f));
        let pack = wanted.iter().any(|f| exists_in(&format!("{NONFREE}/firmware"), f));
        let state = if open {
            "open firmware"
        } else if pack {
            "uses the pack"
        } else if in_use {
            "no firmware found"
        } else {
            "needs the pack"
        };
        rows.push((driver, state, devices.join("; ")));
    }
    if rows.is_empty() {
        println!("No driver in use here loads firmware.");
    } else {
        println!("{:<18} {:<18} DEVICES", "DRIVER", "FIRMWARE");
        for (d, s, devs) in &rows {
            println!("{d:<18} {s:<18} {devs}");
        }
    }

    match missing_this_boot() {
        Some(m) if !m.is_empty() => {
            println!("\nAsked for this boot but not found:");
            for f in m {
                println!("  {f}");
            }
        }
        Some(_) => {}
        None => println!("\n(Only an administrator can see which firmware files were missing this boot: run this in 'transom admin shell'.)"),
    }
    Ok(())
}

const POWER: &str = "/run/transom/power.sock";

fn power_request(line: &str) -> Result<String, Fail> {
    use std::io::{BufRead, BufReader, Write};
    let mut s = std::os::unix::net::UnixStream::connect(POWER).map_err(|_| Fail::Error("the power service isn't running (transom service status power)".into()))?;
    writeln!(s, "{line}").map_err(|e| Fail::Error(e.to_string()))?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| Fail::Error(e.to_string()))?;
    match reply.trim().strip_prefix("error ") {
        Some(e) => Err(Fail::Error(e.to_string())),
        None => Ok(reply.trim().to_string()),
    }
}

/// `transom power`: battery, mains, brightness, power mode, sleep.
pub fn power() -> Result<(), Fail> {
    let line = power_request("status")?;
    let get = |k: &str| line.split(' ').find_map(|w| w.strip_prefix(k).and_then(|v| v.strip_prefix('='))).unwrap_or("none");
    let battery = match (get("battery"), get("state"), get("left")) {
        ("none", ..) => "none".to_string(),
        (b, "discharging", m) if m != "-" => format!("{b}%, discharging, about {m} min left"),
        (b, "charging", m) if m != "-" => format!("{b}%, charging, full in about {m} min"),
        (b, s, _) => format!("{b}%, {}", s.replace('-', " ")),
    };
    let rows = [
        ("Mains power", match get("ac") { "yes" => "plugged in", "no" => "unplugged (on battery)", _ => "no adapter reported" }.to_string()),
        ("Battery", battery),
        ("Screen brightness", match get("brightness") { "none" => "not adjustable here".to_string(), b => format!("{b}%") }),
        ("Power mode", format!("{}{}", get("profile"), if get("control") == "none" { " (changes nothing on this computer)" } else { "" })),
        ("Lid", if get("lid") == "none" { "no lid".to_string() } else { get("lid").to_string() }),
        ("Can sleep", get("sleep").to_string()),
        ("Idle sleep", match get("awake") { "0" | "none" => "when idle".to_string(), "1" => "held off by 1 program (a copy, for example)".to_string(), n => format!("held off by {n} programs (copies, for example)") }),
        ("Can hibernate", if get("hibernate") == "yes" { "yes".into() } else { "no (needs swap space set up for it)".into() }),
    ];
    for (k, v) in rows {
        println!("{k:<18} {v}");
    }
    Ok(())
}

/// `transom sleep`, `transom hibernate`, `transom power-mode NAME`,
/// `transom brightness N`.
pub fn power_change(line: &str) -> Result<(), Fail> {
    power_request(line).map(|_| ())
}

/// `transom displays`: the screens of this session (written by the
/// compositor), and where their settings go.
pub fn displays() -> Result<(), Fail> {
    let dir = std::env::var("XDG_RUNTIME_DIR").map_err(|_| Fail::Error("no desktop session here (XDG_RUNTIME_DIR isn't set)".into()))?;
    let path = Path::new(&dir).join("transom-displays.ini");
    let doc = Document::load(&path).map_err(|_| Fail::Error("no desktop session is running for you, so there are no screens to show".into()))?;
    println!("{:<12} {:<18} {:<7} {:<12} {:<22} MAIN", "SCREEN", "MODE", "SCALE", "POSITION", "SIZE");
    for sec in doc.sections() {
        let v = |k: &str| sec.value(k).unwrap_or("?").to_string();
        println!("{:<12} {:<18} {:<7} {:<12} {:<22} {}", sec.name, v("mode"), v("scale"), v("position"), v("size"), v("main"));
    }
    println!("\nSettings: ~/Settings/displays.ini (see the manual, Screens); a change applies at once.");
    Ok(())
}

/// `transom gpus`: the graphics devices, which one drives the screen, and
/// which one `run-on discrete` uses.
pub fn gpus() -> Result<(), Fail> {
    let gpus = transom_config::gpu::list();
    if gpus.is_empty() {
        println!("No graphics device (the desktop can't start here).");
        return Ok(());
    }
    let ids = Ids::load();
    let discrete = transom_config::gpu::discrete(&gpus).map(|g| g.card.clone());
    for g in &gpus {
        let name = lookup(&ids.pci, &format!("{:04x}", g.vendor), &format!("{:04x}", g.device)).unwrap_or_else(|| g.vendor_name().to_string());
        let role = if g.boot_vga || gpus.len() == 1 { "desktop" } else if Some(&g.card) == discrete.as_ref() { "discrete (run-on discrete)" } else { "" };
        println!("{}  {name}", g.card);
        println!("       driver {}, {}, PCI {}{}", if g.driver.is_empty() { "none" } else { &g.driver }, g.render.as_deref().unwrap_or("no render node"), g.pci, if role.is_empty() { String::new() } else { format!(", {role}") });
        if !g.screens.is_empty() {
            println!("       screens: {}", g.screens.join(", "));
        }
    }
    // The NVIDIA driver from the non-free firmware pack (docs/hardware.md).
    if let Some(st) = transom_config::nvidia::State::load() {
        let cards = |v: &[String]| v.iter().map(|c| c.split_once(' ').map(|(pci, n)| format!("{n} ({pci})")).unwrap_or_else(|| c.clone())).collect::<Vec<_>>().join(", ");
        let test = if st.test.is_empty() { String::new() } else { format!(" [test hook: {}]", st.test) };
        match st.state.as_str() {
            "loaded" => {
                println!("NVIDIA driver {} in use ({} kernel modules) for {}{test}", st.version, st.flavour, cards(&st.cards));
                if !st.rtd3.is_empty() {
                    println!("       switched off when idle (runtime D3): {}", st.rtd3.join(", "));
                }
            }
            "selected" => println!("NVIDIA driver {} chosen for {}, not loaded yet{test}", st.version, cards(&st.cards)),
            "nouveau" => println!("NVIDIA cards use nouveau (the open driver): {}{test}", st.why),
            "failed" => println!("The NVIDIA driver failed: {}{test}", st.why),
            _ => {}
        }
        for l in &st.left {
            println!("       not driven by NVIDIA's driver: {}", l.split_once(' ').map(|(_, w)| w).unwrap_or(l));
        }
    }
    // Written by the compositor at start (one per running desktop; root
    // sees everyone's).
    let mut files: Vec<std::path::PathBuf> = std::env::var("XDG_RUNTIME_DIR").ok().map(|d| Path::new(&d).join("transom-renderer")).into_iter().collect();
    if let Ok(rd) = std::fs::read_dir("/run/user") {
        for e in rd.flatten() {
            for sub in ["", "remote"] {
                files.push(e.path().join(sub).join("transom-renderer"));
            }
        }
    }
    let mut seen = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if seen.contains(&text) {
            continue;
        }
        let mut lines = text.lines();
        let (r, v) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""));
        let soft = r.contains("llvmpipe") || r.contains("softpipe");
        println!("The desktop is drawn by: {r} ({v}){}", if soft { "\n       in software: no graphics driver is drawing it (the manual, Screens)" } else { "" });
        seen.push(text);
    }
    Ok(())
}

/// `transom run-on discrete|integrated PROGRAM ARGS...`: runs a program on
/// the other GPU of a hybrid laptop (PRIME render offload).
pub fn run_on(which: &str, argv: &[&str]) -> Result<(), Fail> {
    use std::os::unix::process::CommandExt;
    let Some(prog) = argv.first() else { return Err(Fail::Usage("run-on needs a program to run".into())) };
    let gpus = transom_config::gpu::list();
    let mut c = Command::new(prog);
    c.args(&argv[1..]);
    match which {
        "discrete" => {
            let g = transom_config::gpu::discrete(&gpus).ok_or_else(|| Fail::Error("this computer has only one GPU; the program runs on it as usual".into()))?;
            for (k, v) in g.offload_env() {
                c.env(k, v);
            }
        }
        "integrated" => {
            for k in ["DRI_PRIME", "MESA_VK_DEVICE_SELECT", "__NV_PRIME_RENDER_OFFLOAD", "__GLX_VENDOR_LIBRARY_NAME", "__VK_LAYER_NV_optimus"] {
                c.env_remove(k);
            }
        }
        other => return Err(Fail::Usage(format!("run-on takes discrete or integrated, not '{other}'"))),
    }
    Err(Fail::Error(format!("couldn't start {prog}: {}", c.exec())))
}

fn mounted(at: &str) -> bool {
    fs::read_to_string("/proc/self/mounts").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(1) == Some(at)))
}

/// A firmware file as the kernel finds it: plain or compressed.
fn exists_in(dir: &str, name: &str) -> bool {
    ["", ".zst", ".xz"].iter().any(|ext| Path::new(dir).join(format!("{name}{ext}")).exists())
}

/// Kernel modules with devices bound to them, and those devices' names.
fn bound_drivers() -> BTreeMap<String, Vec<String>> {
    let ids = Ids::load();
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for bus in ["pci", "usb", "sdio", "platform", "hid", "i2c"] {
        let Ok(entries) = fs::read_dir(format!("/sys/bus/{bus}/devices")) else { continue };
        for e in entries.flatten() {
            let dev = e.path();
            let Ok(module) = fs::read_link(dev.join("driver/module")) else { continue };
            let module = module.file_name().map(|m| m.to_string_lossy().into_owned()).unwrap_or_default();
            let name = ids.describe(bus, &dev).unwrap_or_else(|| e.file_name().to_string_lossy().into_owned());
            let list = out.entry(module).or_default();
            if !list.contains(&name) {
                list.push(name);
            }
        }
    }
    out
}

/// The firmware files a module says it may load (`modinfo -F firmware`).
fn module_firmware(module: &str) -> Vec<String> {
    Command::new("/usr/bin/modinfo")
        .args(["-F", "firmware", module])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default()
}

/// Firmware the kernel reported missing since boot, from its log. None if
/// the log can't be read (only root may).
fn missing_this_boot() -> Option<Vec<String>> {
    let mut f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open("/dev/kmsg").ok()?;
    let mut found = Vec::new();
    let mut buf = vec![0u8; 8192];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let rec = String::from_utf8_lossy(&buf[..n]);
                let msg = rec.split_once(';').map_or("", |(_, m)| m).lines().next().unwrap_or("");
                if let Some(rest) = msg.split_once("Direct firmware load for ").map(|(_, r)| r) {
                    let name = rest.split(" failed").next().unwrap_or(rest).to_string();
                    if !found.contains(&name) {
                        found.push(name);
                    }
                }
            }
            // EPIPE: a record was overwritten while reading; carry on.
            Err(e) if e.raw_os_error() == Some(libc::EPIPE) => continue,
            Err(_) => break,
        }
    }
    Some(found)
}

/// Device names from hwdata's pci.ids and usb.ids.
pub struct Ids {
    pci: String,
    usb: String,
}

impl Ids {
    pub fn load() -> Ids {
        let read = |f: &str| fs::read_to_string(format!("/usr/share/hwdata/{f}")).unwrap_or_default();
        Ids { pci: read("pci.ids"), usb: read("usb.ids") }
    }

    /// "Vendor Device" for a PCI or USB device in sysfs.
    pub fn describe(&self, bus: &str, dev: &Path) -> Option<String> {
        let hex = |f: &str| fs::read_to_string(dev.join(f)).ok().map(|v| v.trim().trim_start_matches("0x").to_ascii_lowercase());
        match bus {
            "pci" => lookup(&self.pci, &hex("vendor")?, &hex("device")?),
            "usb" => lookup(&self.usb, &hex("idVendor")?, &hex("idProduct")?),
            _ => None,
        }
    }
}

/// Looks a vendor and device up in the ids file format: "vvvv  Vendor" at
/// the start of a line, then "\tdddd  Device" lines under it.
fn lookup(ids: &str, vendor: &str, device: &str) -> Option<String> {
    let mut lines = ids.lines().skip_while(|l| !(l.starts_with(vendor) && l.as_bytes().get(4) == Some(&b' ')));
    let vname = lines.next()?[4..].trim().to_string();
    for l in lines {
        if !l.starts_with('\t') {
            break;
        }
        if let Some(rest) = l.strip_prefix('\t').and_then(|r| r.strip_prefix(device)) {
            if rest.starts_with(' ') {
                return Some(format!("{vname} {}", rest.trim()));
            }
        }
    }
    Some(format!("{vname} device {device}"))
}

#[cfg(test)]
mod tests {
    use super::lookup;

    #[test]
    fn ids() {
        let ids = "# comment\n1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\t68c1  Redwood LE [Radeon HD 5650]\n\t\t103c 1436  sub\n168c  Qualcomm Atheros\n\t002b  AR9285\n";
        assert_eq!(lookup(ids, "1002", "68c1").as_deref(), Some("Advanced Micro Devices, Inc. [AMD/ATI] Redwood LE [Radeon HD 5650]"));
        assert_eq!(lookup(ids, "168c", "002b").as_deref(), Some("Qualcomm Atheros AR9285"));
        assert_eq!(lookup(ids, "168c", "ffff").as_deref(), Some("Qualcomm Atheros device ffff"));
        assert_eq!(lookup(ids, "abcd", "0001"), None);
    }
}

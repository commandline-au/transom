//! The NVIDIA driver from the non-free firmware pack (docs/hardware.md, "The
//! NVIDIA driver"). At every start Transom chooses a driver for each NVIDIA
//! card by its PCI device ID, against the list the driver itself ships
//! (`gpus.txt`, made from NVIDIA's supported-gpus.json): a card the driver
//! supports gets it (the open kernel modules for Turing and newer, the
//! proprietary ones for Maxwell, Pascal and Volta), anything else keeps
//! nouveau. If the driver doesn't load, or the desktop can't start on it,
//! Transom goes back to nouveau by itself and says so.
//!
//! Two steps, both startup items (system.ini):
//! - `gpu-select`, before the device manager: chooses from what is known
//!   that early (the cards, the pack, the kernel command line) and, for an
//!   NVIDIA start, keeps nouveau from being loaded for the cards meanwhile.
//! - `gpu-driver`, after the data disk is mounted: reads `[graphics]` and
//!   the record of an earlier failure, then loads the driver (or nouveau).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The driver's files, inside the mounted pack.
pub const PACK: &str = "/usr/lib/nonfree/nvidia";
/// This start's choice and what goes with it (the EGL and Vulkan files the
/// system's /etc links lead to, the desktop's notice).
pub const RUN: &str = "/run/transom/gpu";
/// The choice, for `transom gpus`, the desktop and the sign-in program.
pub const STATE: &str = "/run/transom/gpu/nvidia.ini";
/// A notice for the person at the computer (the desktop shows it once).
pub const NOTICE: &str = "/run/transom/gpu/notice";
/// Keeps nouveau off the cards while the NVIDIA driver is chosen.
pub const MODPROBE_CONF: &str = "/run/modprobe.d/transom-nvidia.conf";
/// On the data disk: the NVIDIA driver failed here, so later starts use
/// nouveau until `transom admin nvidia retry` (removes it).
pub const FAILED: &str = "/data/nvidia-failed";

/// How the driver drives a card (gpus.txt's second column).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Turing and newer: the open kernel modules (the proprietary ones would do too).
    Open,
    /// Blackwell and newer: only the open kernel modules.
    OpenOnly,
    /// Maxwell, Pascal, Volta: only the proprietary kernel modules.
    Proprietary,
    /// Not driven by this driver (it needs an older legacy branch): nouveau.
    Legacy(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub kind: Kind,
    /// The card can be switched off at idle (runtime D3).
    pub rtd3: bool,
    pub name: String,
}

/// gpus.txt: "<device id> <kind> <rtd3|-> <name>" per line.
pub fn parse_list(text: &str) -> BTreeMap<u16, Listed> {
    let mut m = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut f = line.splitn(4, ' ');
        let (Some(id), Some(kind), Some(rtd3)) = (f.next(), f.next(), f.next()) else { continue };
        let Ok(id) = u16::from_str_radix(id, 16) else { continue };
        let kind = match kind {
            "open" => Kind::Open,
            "open-only" => Kind::OpenOnly,
            "proprietary" => Kind::Proprietary,
            k => match k.strip_prefix("legacy-") {
                Some(b) => Kind::Legacy(b.to_string()),
                None => continue,
            },
        };
        m.insert(id, Listed { kind, rtd3: rtd3 == "rtd3", name: f.next().unwrap_or("").to_string() });
    }
    m
}

/// An NVIDIA display controller on the PCI bus.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    /// 0000:01:00.0
    pub pci: String,
    pub device: u16,
    /// The firmware's boot display (the integrated GPU's, on a hybrid laptop).
    pub boot_vga: bool,
}

fn hex(p: &Path) -> u32 {
    fs::read_to_string(p).ok().and_then(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok()).unwrap_or(0)
}

/// NVIDIA cards (vendor 10de, a display controller) under `sys` (normally /sys).
pub fn cards_in(sys: &Path) -> Vec<Card> {
    let Ok(rd) = fs::read_dir(sys.join("bus/pci/devices")) else { return Vec::new() };
    let mut v: Vec<Card> = rd
        .flatten()
        .filter(|e| hex(&e.path().join("vendor")) == 0x10de && hex(&e.path().join("class")) >> 16 == 0x03)
        .map(|e| Card {
            pci: e.file_name().to_string_lossy().into_owned(),
            device: hex(&e.path().join("device")) as u16,
            boot_vga: fs::read_to_string(e.path().join("boot_vga")).is_ok_and(|b| b.trim() == "1"),
        })
        .collect();
    v.sort_by(|a, b| a.pci.cmp(&b.pci));
    v
}

/// Which kernel modules the driver loads (only one kind can be loaded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    Open,
    Proprietary,
}

impl Flavour {
    pub fn word(self) -> &'static str {
        match self {
            Flavour::Open => "open",
            Flavour::Proprietary => "proprietary",
        }
    }
}

/// What this start does with the NVIDIA cards.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// No NVIDIA card.
    NoCard,
    /// nouveau for every card, and why.
    Nouveau(String),
    Nvidia(Plan),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub flavour: Flavour,
    /// The cards the driver takes: (card, its name).
    pub cards: Vec<(Card, String)>,
    /// NVIDIA cards it doesn't take, and why (they keep nouveau, or nothing).
    pub left: Vec<(Card, String)>,
    /// Discrete cards of a hybrid laptop that can be switched off at idle
    /// (runtime D3, Turing and newer): their PCI addresses.
    pub rtd3: Vec<String>,
}

/// The name a card goes by in messages.
fn name_of(c: &Card, list: &BTreeMap<u16, Listed>) -> String {
    match list.get(&c.device) {
        Some(l) if !l.name.is_empty() => l.name.clone(),
        _ => format!("NVIDIA card 10de:{:04x}", c.device),
    }
}

/// Chooses a driver for the NVIDIA `cards` from the driver's `list` (None:
/// the pack, or the driver in it, isn't there). `off` is a reason the
/// NVIDIA driver isn't wanted this start (basic graphics, a setting, an
/// earlier failure); nouveau is then used for every card.
pub fn choose(cards: &[Card], list: Option<&BTreeMap<u16, Listed>>, off: Option<&str>) -> Choice {
    if cards.is_empty() {
        return Choice::NoCard;
    }
    let Some(list) = list else { return Choice::Nouveau("the manufacturer drivers and firmware aren't in use, so the NVIDIA driver isn't there".into()) };
    if let Some(why) = off {
        return Choice::Nouveau(why.to_string());
    }
    let mut supported: Vec<(&Card, &Listed)> = Vec::new();
    let mut left: Vec<(Card, String)> = Vec::new();
    for c in cards {
        match list.get(&c.device) {
            Some(l) => match &l.kind {
                Kind::Legacy(branch) => left.push((c.clone(), format!("{} needs NVIDIA's {branch} legacy driver, which Transom doesn't have: nouveau", name_of(c, list)))),
                _ => supported.push((c, l)),
            },
            None => left.push((c.clone(), format!("{} isn't on this driver's list: nouveau", name_of(c, list)))),
        }
    }
    if supported.is_empty() {
        let why = left.iter().map(|(_, w)| w.as_str()).collect::<Vec<_>>().join("; ");
        return Choice::Nouveau(why);
    }
    // One kind of kernel module for every card: the open ones when every card
    // takes them (NVIDIA's advice), the proprietary ones when a Maxwell to
    // Volta card is there, unless a card takes only the open ones (Blackwell),
    // which then wins and the older card goes without.
    let pre_turing = supported.iter().any(|(_, l)| l.kind == Kind::Proprietary);
    let open_only = supported.iter().any(|(_, l)| l.kind == Kind::OpenOnly);
    let flavour = if pre_turing && !open_only { Flavour::Proprietary } else { Flavour::Open };
    let mut taken = Vec::new();
    for (c, l) in supported {
        if flavour == Flavour::Open && l.kind == Kind::Proprietary {
            left.push((c.clone(), format!("{} needs the proprietary kernel modules, but another card needs the open ones: no driver", name_of(c, list))));
        } else {
            taken.push((c.clone(), l));
        }
    }
    // Runtime D3 only on a hybrid laptop's discrete card: another GPU drives
    // the screen (this one isn't the boot display) and it supports it.
    let rtd3 = taken.iter().filter(|(c, l)| l.rtd3 && !c.boot_vga).map(|(c, _)| c.pci.clone()).collect();
    let cards = taken.into_iter().map(|(c, l)| {
        let n = if l.name.is_empty() { name_of(&c, list) } else { l.name.clone() };
        (c, n)
    }).collect();
    Choice::Nvidia(Plan { flavour, cards, left, rtd3 })
}

/// Module options: kernel modesetting with its own console (fbdev), video
/// memory kept over sleep (written to /var/tmp, in memory, while asleep),
/// and runtime D3 where the plan has it.
pub fn options(module: &str, plan: &Plan) -> Vec<String> {
    match module {
        "nvidia" => {
            let mut o = vec!["NVreg_PreserveVideoMemoryAllocations=1".to_string(), "NVreg_TemporaryFilePath=/var/tmp".to_string()];
            if !plan.rtd3.is_empty() {
                o.push("NVreg_DynamicPowerManagement=0x02".into());
            }
            o
        }
        "nvidia-drm" => vec!["modeset=1".into(), "fbdev=1".into()],
        _ => Vec::new(),
    }
}

/// The modules in load order.
pub const MODULES: [&str; 4] = ["nvidia", "nvidia-modeset", "nvidia-drm", "nvidia-uvm"];

/// What the kernel command line says about the NVIDIA driver: a reason
/// not to use it, and the test hook (`transom.nvidia.test=`).
pub fn from_cmdline(cmdline: &str) -> (Option<String>, Option<String>) {
    let words: Vec<&str> = cmdline.split_whitespace().collect();
    let off = if words.contains(&"nomodeset") {
        Some("basic graphics was chosen at start (nomodeset)".to_string())
    } else if words.iter().any(|w| matches!(*w, "transom.nvidia=off" | "transom.nvidia=0" | "modprobe.blacklist=nvidia" | "nvidia.blacklist=1")) {
        Some("the start-up line says not to use it (transom.nvidia=off)".to_string())
    } else {
        None
    };
    let test = words.iter().find_map(|w| w.strip_prefix("transom.nvidia.test=")).map(String::from);
    (off, test)
}

// ------------------------------------------------------------ the record

/// This start's record (STATE), as "key = value" lines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// selected (gpu-select chose NVIDIA), loaded, nouveau, none (no card)
    pub state: String,
    pub flavour: String,
    pub version: String,
    /// Why nouveau (or what failed).
    pub why: String,
    /// "PCI name" per card the driver took.
    pub cards: Vec<String>,
    /// NVIDIA cards left out, and why.
    pub left: Vec<String>,
    pub rtd3: Vec<String>,
    /// The test hook in force, if any.
    pub test: String,
}

impl State {
    pub fn load_from(p: &Path) -> Option<State> {
        let text = fs::read_to_string(p).ok()?;
        let mut s = State::default();
        for l in text.lines() {
            let Some((k, v)) = l.split_once(" = ") else { continue };
            let v = v.to_string();
            match k {
                "state" => s.state = v,
                "flavour" => s.flavour = v,
                "version" => s.version = v,
                "why" => s.why = v,
                "card" => s.cards.push(v),
                "left" => s.left.push(v),
                "rtd3" => s.rtd3.push(v),
                "test" => s.test = v,
                _ => {}
            }
        }
        Some(s)
    }

    pub fn load() -> Option<State> {
        State::load_from(Path::new(STATE))
    }

    pub fn text(&self) -> String {
        let mut t = String::from("; The NVIDIA driver this start (docs/hardware.md). Written at start-up.\n");
        for (k, v) in [("state", &self.state), ("flavour", &self.flavour), ("version", &self.version), ("why", &self.why), ("test", &self.test)] {
            if !v.is_empty() {
                t.push_str(&format!("{k} = {}\n", v.replace('\n', " ")));
            }
        }
        for (k, list) in [("card", &self.cards), ("left", &self.left), ("rtd3", &self.rtd3)] {
            for v in list {
                t.push_str(&format!("{k} = {}\n", v.replace('\n', " ")));
            }
        }
        t
    }

    fn save(&self) -> Result<(), String> {
        fs::create_dir_all(RUN).map_err(|e| format!("{RUN}: {e}"))?;
        fs::write(STATE, self.text()).map_err(|e| format!("{STATE}: {e}"))
    }
}

// ------------------------------------------------------------ start-up

fn log(msg: &str) {
    // Startup items' output goes to their logs (transom log gpu-driver).
    println!("{msg}");
}

fn cmdline() -> String {
    fs::read_to_string("/proc/cmdline").unwrap_or_default()
}

fn pack_list() -> Option<BTreeMap<u16, Listed>> {
    fs::read_to_string(Path::new(PACK).join("gpus.txt")).ok().map(|t| parse_list(&t))
}

fn pack_version() -> String {
    fs::read_to_string(Path::new(PACK).join("version")).map(|v| v.trim().to_string()).unwrap_or_default()
}

/// The cards, with the test hook's pretend RTX 4060 when there are none
/// (`transom.nvidia.test=...`: the VM tests have no NVIDIA card).
fn cards(test: Option<&str>) -> Vec<Card> {
    let real = cards_in(Path::new("/sys"));
    if real.is_empty() && test.is_some() {
        return vec![Card { pci: "0000:ff:00.0".into(), device: 0x2882, boot_vga: true }];
    }
    real
}

/// `transom nvidia select` (startup item gpu-select, before udevd).
pub fn select() -> Result<(), String> {
    let (off, test) = from_cmdline(&cmdline());
    let cards = cards(test.as_deref());
    let list = pack_list();
    let choice = choose(&cards, list.as_ref(), off.as_deref());
    let mut st = State { version: pack_version(), test: test.clone().unwrap_or_default(), ..State::default() };
    let _ = fs::remove_file(MODPROBE_CONF);
    match &choice {
        Choice::NoCard => {
            st.state = "none".into();
            log("no NVIDIA graphics card");
        }
        Choice::Nouveau(why) => {
            st.state = "nouveau".into();
            st.why = why.clone();
            log(&format!("nouveau: {why}"));
        }
        Choice::Nvidia(plan) => {
            st.state = "selected".into();
            st.flavour = plan.flavour.word().into();
            st.cards = plan.cards.iter().map(|(c, n)| format!("{} {n}", c.pci)).collect();
            st.left = plan.left.iter().map(|(c, w)| format!("{} {w}", c.pci)).collect();
            st.rtd3 = plan.rtd3.clone();
            // Until gpu-driver has loaded one or the other, the device manager
            // mustn't load nouveau for these cards.
            fs::create_dir_all("/run/modprobe.d").map_err(|e| e.to_string())?;
            fs::write(MODPROBE_CONF, "# Written at start-up: the NVIDIA driver is chosen (docs/hardware.md).\nblacklist nouveau\n").map_err(|e| format!("{MODPROBE_CONF}: {e}"))?;
            log(&format!("NVIDIA driver {} chosen ({} kernel modules) for {}", st.version, st.flavour, st.cards.join(", ")));
            for l in &st.left {
                log(&format!("left out: {l}"));
            }
        }
    }
    st.save()
}

/// `transom nvidia load` (startup item gpu-driver, after the data disk).
/// `nvidia_setting` is system.ini's `[graphics] nvidia` (false: off).
pub fn load(nvidia_setting: bool) -> Result<(), String> {
    let Some(mut st) = State::load() else { return Ok(()) };
    if st.state != "selected" {
        return Ok(());
    }
    let off = if !nvidia_setting {
        Some("[graphics] nvidia = off in system.ini".to_string())
    } else if let Ok(t) = fs::read_to_string(FAILED) {
        let why = t.lines().next().unwrap_or("").to_string();
        let _ = notice(&format!("The NVIDIA driver failed on this computer before ({why}), so Transom is using the open driver (nouveau). To try it again at the next start: transom admin nvidia retry"));
        Some(format!("it failed here before ({why}); transom admin nvidia retry tries it again"))
    } else {
        None
    };
    if let Some(why) = off {
        log(&format!("nouveau: {why}"));
        use_nouveau(&mut st, &why);
        return st.save();
    }
    match load_modules(&st) {
        Ok(()) => {
            st.state = "loaded".into();
            st.save()?;
            log(&format!("NVIDIA driver {} loaded ({} kernel modules)", st.version, st.flavour));
            Ok(())
        }
        Err(e) => {
            log(&format!("the NVIDIA driver couldn't be loaded: {e}"));
            fail(&mut st, &format!("it couldn't be loaded: {e}"));
            Ok(())
        }
    }
}

/// Goes over to nouveau after the NVIDIA driver failed: unloads what loaded,
/// loads nouveau, keeps the failure on the data disk and tells the person.
/// Returns whether nouveau could be loaded now (false: a restart is needed).
pub fn fail(st: &mut State, why: &str) -> bool {
    let date = Command::new("/usr/bin/date").arg("+%Y-%m-%d %H:%M").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    // Kept on the data disk, so later starts go straight to nouveau (the
    // live disc without one tries again at every start).
    let kept = is_mounted("/data") && fs::write(FAILED, format!("{why}\n{date}\n")).is_ok();
    let unloaded = unload();
    let now = unloaded && use_nouveau(st, &format!("the NVIDIA driver failed: {why}"));
    if !unloaded {
        st.state = "failed".into();
        st.why = format!("the NVIDIA driver failed and couldn't be unloaded: {why}");
    }
    let _ = st.save();
    let later = if now { "" } else { " Restart the computer to use it." };
    let again = if kept { " Transom keeps using nouveau until an administrator runs: transom admin nvidia retry" } else { "" };
    let _ = notice(&format!("The NVIDIA driver couldn't be used ({why}). Transom is using the open driver (nouveau) instead.{later} Details: transom gpus.{again}"));
    log(&format!("fell back to nouveau: {why}"));
    now
}

fn is_mounted(p: &str) -> bool {
    fs::read_to_string("/proc/self/mountinfo").is_ok_and(|t| t.lines().any(|l| l.split(' ').nth(4) == Some(p)))
}

fn notice(text: &str) -> Result<(), String> {
    fs::create_dir_all(RUN).map_err(|e| e.to_string())?;
    fs::write(NOTICE, format!("{text}\n")).map_err(|e| e.to_string())
}

/// nouveau for the cards: nothing keeps it off any more, and it is loaded
/// (it takes the cards no other driver has). Returns whether it loaded.
fn use_nouveau(st: &mut State, why: &str) -> bool {
    let _ = fs::remove_file(MODPROBE_CONF);
    clear_links();
    st.state = "nouveau".into();
    st.why = why.to_string();
    // (Not for the test hook's pretend card: there is nothing for nouveau to take.)
    if !st.test.is_empty() && cards_in(Path::new("/sys")).is_empty() {
        return true;
    }
    Command::new("/usr/bin/modprobe").arg("nouveau").status().is_ok_and(|s| s.success())
}

/// Unloads the NVIDIA modules (the console first lets go of its screen).
/// True when none is left.
fn unload() -> bool {
    if !Path::new("/sys/module/nvidia").exists() {
        return true;
    }
    if let Ok(rd) = fs::read_dir("/sys/class/vtconsole") {
        for e in rd.flatten() {
            if fs::read_to_string(e.path().join("name")).is_ok_and(|n| n.contains("frame buffer")) {
                let _ = fs::write(e.path().join("bind"), "0");
            }
        }
    }
    for m in MODULES.iter().rev() {
        let m = m.replace('-', "_");
        if Path::new("/sys/module").join(&m).exists() {
            let _ = Command::new("/usr/bin/rmmod").arg(&m).status();
        }
    }
    !Path::new("/sys/module/nvidia").exists()
}

fn release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_string()
}

fn load_modules(st: &State) -> Result<(), String> {
    if st.test == "load-fails" {
        return Err("the test hook made loading fail (transom.nvidia.test=load-fails)".into());
    }
    if !st.test.is_empty() {
        // desktop-fails: pretend it loaded; the sign-in program's watch on
        // the desktop is what is tested.
        return Ok(());
    }
    let dir = Path::new(PACK).join("modules");
    let built = fs::read_to_string(dir.join("kernel")).unwrap_or_default();
    if built.trim() != release() {
        return Err(format!("its kernel modules are for Linux {}, this is {}", built.trim(), release()));
    }
    let plan = Plan {
        flavour: if st.flavour == "proprietary" { Flavour::Proprietary } else { Flavour::Open },
        cards: Vec::new(),
        left: Vec::new(),
        rtd3: st.rtd3.clone(),
    };
    for m in MODULES {
        let path = dir.join(plan.flavour.word()).join(format!("{m}.ko"));
        // The kernel's own modules it needs (drm_kms_helper, video ...).
        let deps = Command::new("/usr/bin/modinfo").args(["-F", "depends"]).arg(&path).output().map_err(|e| format!("modinfo: {e}"))?;
        let deps: Vec<String> = String::from_utf8_lossy(&deps.stdout).trim().split(',').filter(|d| !d.is_empty() && !d.starts_with("nvidia")).map(String::from).collect();
        if !deps.is_empty() {
            let out = Command::new("/usr/bin/modprobe").arg("-a").args(&deps).output().map_err(|e| format!("modprobe: {e}"))?;
            if !out.status.success() {
                unload();
                return Err(format!("{m} needs {} ({})", deps.join(", "), String::from_utf8_lossy(&out.stderr).trim()));
            }
        }
        let out = Command::new("/usr/bin/insmod").arg(&path).args(options(m, &plan)).output().map_err(|e| format!("insmod: {e}"))?;
        if !out.status.success() {
            unload();
            return Err(format!("{m}: {}", String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("insmod: ERROR: could not insert module ")));
        }
    }
    // Every card the driver took must be its now, with a display device.
    for c in st.cards.iter().filter_map(|c| c.split(' ').next()) {
        let dev = Path::new("/sys/bus/pci/devices").join(c);
        let driver = fs::read_link(dev.join("driver")).ok().and_then(|l| l.file_name().map(|f| f.to_string_lossy().into_owned())).unwrap_or_default();
        let drm = fs::read_dir(dev.join("drm")).is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("card"))));
        if driver != "nvidia" || !drm {
            unload();
            return Err(format!("the card at {c} has no display device after loading (driver '{driver}')"));
        }
    }
    device_nodes()?;
    for c in &st.rtd3 {
        runtime_pm(c);
    }
    make_links()
}

/// The device files NVIDIA's libraries open (the modules don't make them):
/// /dev/nvidiactl, /dev/nvidiaN per card, /dev/nvidia-modeset, /dev/nvidia-uvm.
/// Mode 0666, as NVIDIA's own installer makes them; what a program may do
/// with a card is the driver's to check, as with render nodes.
fn device_nodes() -> Result<(), String> {
    let devices = fs::read_to_string("/proc/devices").unwrap_or_default();
    let major = |name: &str| devices.lines().find_map(|l| l.split_once(' ').filter(|(_, n)| n.trim() == name).and_then(|(m, _)| m.trim().parse::<u32>().ok()));
    let frontend = major("nvidia-frontend").or_else(|| major("nvidia")).ok_or("no nvidia device numbers in /proc/devices")?;
    let mut nodes = vec![("nvidiactl".to_string(), frontend, 255), ("nvidia-modeset".to_string(), frontend, 254)];
    if let Ok(rd) = fs::read_dir("/proc/driver/nvidia/gpus") {
        for e in rd.flatten() {
            let info = fs::read_to_string(e.path().join("information")).unwrap_or_default();
            if let Some(minor) = info.lines().find_map(|l| l.strip_prefix("Device Minor:")).and_then(|m| m.trim().parse::<u32>().ok()) {
                nodes.push((format!("nvidia{minor}"), frontend, minor));
            }
        }
    }
    if let Some(uvm) = major("nvidia-uvm") {
        nodes.push(("nvidia-uvm".into(), uvm, 0));
        nodes.push(("nvidia-uvm-tools".into(), uvm, 1));
    }
    for (name, maj, min) in nodes {
        let p = format!("/dev/{name}");
        let _ = fs::remove_file(&p);
        let c = std::ffi::CString::new(p.clone()).unwrap();
        if unsafe { libc::mknod(c.as_ptr(), libc::S_IFCHR | 0o666, libc::makedev(maj, min)) } != 0 {
            return Err(format!("{p}: {}", std::io::Error::last_os_error()));
        }
        let _ = fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o666));
    }
    Ok(())
}

/// Lets a hybrid laptop's discrete card (and its sound, USB and USB-C
/// functions) be switched off when idle.
fn runtime_pm(pci: &str) {
    let Some(slot) = pci.rsplit_once('.').map(|(s, _)| s.to_string()) else { return };
    for f in 0..4 {
        let _ = fs::write(format!("/sys/bus/pci/devices/{slot}.{f}/power/control"), "auto");
    }
}

/// The EGL and Vulkan files the system's /etc links lead to
/// (/etc/glvnd/egl_vendor.d, /etc/vulkan/icd.d and implicit_layer.d), here
/// only while the NVIDIA driver is in use, so other GPUs' programs never
/// load NVIDIA's libraries.
fn make_links() -> Result<(), String> {
    for (dir, file, from) in [
        ("egl_vendor.d", "10_nvidia.json", "share/glvnd/egl_vendor.d/10_nvidia.json"),
        ("vulkan/icd.d", "nvidia_icd.json", "share/vulkan/icd.d/nvidia_icd.json"),
        ("vulkan/implicit_layer.d", "nvidia_layers.json", "share/vulkan/implicit_layer.d/nvidia_layers.json"),
    ] {
        let d = Path::new(RUN).join(dir);
        fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        let link = d.join(file);
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(Path::new(PACK).join(from), &link).map_err(|e| format!("{}: {e}", link.display()))?;
    }
    Ok(())
}

fn clear_links() {
    for d in ["egl_vendor.d", "vulkan"] {
        let _ = fs::remove_dir_all(PathBuf::from(RUN).join(d));
    }
}

/// `transom admin nvidia retry`: forgets an earlier failure.
pub fn retry() -> Result<String, String> {
    match fs::remove_file(FAILED) {
        Ok(()) => Ok("The NVIDIA driver is tried again at the next start.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("The NVIDIA driver hasn't failed here; nothing to do.".into()),
        Err(e) => Err(format!("{FAILED}: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// gpus.txt as the 580.196.11 driver's supported-gpus.json makes it
    /// (recipes/nvidia/gpus.py): the real list, kept as test data.
    const LIST: &str = include_str!("../testdata/nvidia-580.196.11-gpus.txt");

    fn card(device: u16, boot_vga: bool) -> Card {
        Card { pci: format!("0000:01:00.{}", if boot_vga { 0 } else { 1 }), device, boot_vga }
    }

    #[test]
    fn the_real_list() {
        let l = parse_list(LIST);
        assert!(l.len() > 1000, "{} entries", l.len());
        // The three machines: an RTX 4060 desktop (Ada AD107), an RTX 2070
        // desktop (Turing TU106), the Acer VN7's GTX 850M (Maxwell GM107).
        assert_eq!(l[&0x2882].kind, Kind::Open);
        assert_eq!(l[&0x2882].name, "NVIDIA GeForce RTX 4060");
        assert!(l[&0x2882].rtd3);
        assert_eq!(l[&0x1f02].kind, Kind::Open);
        assert_eq!(l[&0x1f02].name, "NVIDIA GeForce RTX 2070");
        assert_eq!(l[&0x1391].kind, Kind::Proprietary);
        assert_eq!(l[&0x1391].name, "NVIDIA GeForce GTX 850M");
        assert_eq!(l[&0x1380].kind, Kind::Proprietary); // GTX 750 Ti
        assert_eq!(l[&0x1c82].kind, Kind::Proprietary); // GTX 1050 Ti
        assert_eq!(l[&0x1b80].kind, Kind::Proprietary); // GTX 1080
        // Kepler: the 470 legacy branch, so nouveau.
        assert_eq!(l[&0x0fc6].kind, Kind::Legacy("470.xx".into())); // GTX 650
        // Blackwell: open modules only.
        assert_eq!(l[&0x2c02].kind, Kind::OpenOnly); // RTX 5080
    }

    #[test]
    fn choices_for_the_machines() {
        let l = parse_list(LIST);
        // RTX 4060 desktop: the open modules; a desktop card isn't switched off at idle.
        let Choice::Nvidia(p) = choose(&[card(0x2882, true)], Some(&l), None) else { panic!() };
        assert_eq!(p.flavour, Flavour::Open);
        assert_eq!(p.cards[0].1, "NVIDIA GeForce RTX 4060");
        assert!(p.rtd3.is_empty() && p.left.is_empty());
        assert_eq!(options("nvidia-drm", &p), vec!["modeset=1", "fbdev=1"]);
        assert!(!options("nvidia", &p).iter().any(|o| o.starts_with("NVreg_DynamicPowerManagement")));
        // The RTX 2070 desktop (Turing, legacy BIOS): the open modules.
        let Choice::Nvidia(p) = choose(&[Card { pci: "0000:01:00.0".into(), device: 0x1f02, boot_vga: true }], Some(&l), None) else { panic!() };
        assert_eq!((p.flavour, p.cards[0].1.as_str(), p.rtd3.len()), (Flavour::Open, "NVIDIA GeForce RTX 2070", 0));
        // Both desktops' cards in one PC: still the open modules.
        let Choice::Nvidia(p) = choose(&[card(0x2882, true), card(0x1f02, false)], Some(&l), None) else { panic!() };
        assert_eq!((p.flavour, p.cards.len()), (Flavour::Open, 2));
        // A Maxwell or Pascal desktop card: the proprietary modules.
        for d in [0x1380, 0x13c2, 0x1c82, 0x1b80] {
            let Choice::Nvidia(p) = choose(&[card(d, true)], Some(&l), None) else { panic!("{d:04x}") };
            assert_eq!(p.flavour, Flavour::Proprietary, "{d:04x}");
        }
        // The VN7: Intel drives the screen, the GTX 850M is the discrete card.
        // Proprietary; no runtime D3 (Maxwell can't).
        let Choice::Nvidia(p) = choose(&[card(0x1391, false)], Some(&l), None) else { panic!() };
        assert_eq!((p.flavour, p.rtd3.len()), (Flavour::Proprietary, 0));
        // A Turing+ laptop's discrete card: runtime D3.
        let Choice::Nvidia(p) = choose(&[card(0x28e0, false)], Some(&l), None) else { panic!() };
        assert_eq!(p.rtd3, vec!["0000:01:00.1".to_string()]);
        assert!(options("nvidia", &p).contains(&"NVreg_DynamicPowerManagement=0x02".to_string()));
    }

    #[test]
    fn nouveau_when_not_supported_or_not_wanted() {
        let l = parse_list(LIST);
        // Kepler (GTX 650): nouveau, and the message says why.
        match choose(&[card(0x0fc6, true)], Some(&l), None) {
            Choice::Nouveau(why) => assert!(why.contains("470.xx") && why.contains("GeForce GTX 650"), "{why}"),
            c => panic!("{c:?}"),
        }
        // An ID the driver doesn't know (a card newer than it, say).
        match choose(&[card(0xfffe, true)], Some(&l), None) {
            Choice::Nouveau(why) => assert!(why.contains("10de:fffe") && why.contains("isn't on this driver's list"), "{why}"),
            c => panic!("{c:?}"),
        }
        // No pack, basic graphics, a setting: nouveau whatever the card.
        assert!(matches!(choose(&[card(0x2882, true)], None, None), Choice::Nouveau(w) if w.contains("manufacturer drivers")));
        assert!(matches!(choose(&[card(0x2882, true)], Some(&l), Some("basic graphics")), Choice::Nouveau(w) if w == "basic graphics"));
        assert_eq!(choose(&[], Some(&l), None), Choice::NoCard);
    }

    #[test]
    fn mixed_cards() {
        let l = parse_list(LIST);
        // Ada with Pascal: one kind of module for both, the proprietary ones.
        let Choice::Nvidia(p) = choose(&[card(0x2882, true), card(0x1c82, false)], Some(&l), None) else { panic!() };
        assert_eq!((p.flavour, p.cards.len()), (Flavour::Proprietary, 2));
        // Blackwell with Pascal: Blackwell needs the open ones; the Pascal card goes without.
        let Choice::Nvidia(p) = choose(&[card(0x2c02, true), card(0x1c82, false)], Some(&l), None) else { panic!() };
        assert_eq!((p.flavour, p.cards.len(), p.left.len()), (Flavour::Open, 1, 1));
        // A Kepler card beside a supported one keeps nouveau; the other gets NVIDIA's.
        let Choice::Nvidia(p) = choose(&[card(0x2882, true), card(0x0fc6, false)], Some(&l), None) else { panic!() };
        assert_eq!((p.cards.len(), p.left.len()), (1, 1));
    }

    #[test]
    fn command_line() {
        assert_eq!(from_cmdline("quiet console=tty0").0, None);
        assert!(from_cmdline("quiet nomodeset").0.unwrap().contains("basic graphics"));
        assert!(from_cmdline("transom.nvidia=off").0.is_some());
        assert_eq!(from_cmdline("quiet transom.nvidia.test=load-fails").1.as_deref(), Some("load-fails"));
    }

    #[test]
    fn cards_from_sysfs() {
        let root = std::env::temp_dir().join(format!("nvidia-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mk = |pci: &str, vendor: &str, device: &str, class: &str, boot: &str| {
            let d = root.join("bus/pci/devices").join(pci);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("vendor"), vendor).unwrap();
            fs::write(d.join("device"), device).unwrap();
            fs::write(d.join("class"), class).unwrap();
            fs::write(d.join("boot_vga"), boot).unwrap();
        };
        mk("0000:00:02.0", "0x8086\n", "0x0416\n", "0x030000\n", "1\n");
        mk("0000:01:00.0", "0x10de\n", "0x1391\n", "0x030200\n", "0\n");
        mk("0000:01:00.1", "0x10de\n", "0x0fbc\n", "0x040300\n", "0\n"); // its HDMI sound: not a card
        let c = cards_in(&root);
        assert_eq!(c, vec![Card { pci: "0000:01:00.0".into(), device: 0x1391, boot_vga: false }]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn state_round_trip() {
        let s = State { state: "loaded".into(), flavour: "open".into(), version: "580.196.11".into(), cards: vec!["0000:01:00.0 NVIDIA GeForce RTX 4060".into()], ..State::default() };
        let p = std::env::temp_dir().join(format!("nvidia-state-{}", std::process::id()));
        fs::write(&p, s.text()).unwrap();
        assert_eq!(State::load_from(&p).unwrap(), s);
        let _ = fs::remove_file(p);
    }
}

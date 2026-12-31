//! Transom's system configuration (`system.ini`), shared by transom-init and
//! the `transom` command.
//!
//! The effective configuration is the built-in defaults in the read-only image
//! with `/config/system.ini` laid over them. Every value remembers the file and
//! line it came from. The settings are described in `docs/system-ini.md`.

pub mod schemes;
pub mod secureboot;
pub mod accounts;
pub mod tips;
pub mod access;
pub mod vpn;
pub mod bottle;
pub mod drives;
pub mod esp;
pub mod generate;
pub mod gpu;
pub mod guard;
pub mod nvidia;
pub mod net;
pub mod password;
pub mod procs;
pub mod power;
pub mod printers;
pub mod region;
pub mod proto;
pub mod seat;
pub mod session;
pub mod settings;
pub mod sharing;
pub mod updates;
pub mod wifi;
pub mod term;

use std::path::Path;
use std::time::Duration;
use transom_ini::{Document, Entry, Error, Section};

pub use transom_ini;

/// Built-in defaults, part of the read-only system image.
pub const DEFAULTS: &str = "/usr/lib/transom/defaults/system.ini";
/// The administrator's changes: only what differs from the defaults.
pub const OVERRIDES: &str = "/config/system.ini";
/// Only in the hardware test image (recipe transom-hwtest): the developer's
/// SSH key, which may sign in as root (docs/hardware-testing.md).
pub const HWTEST_ROOT_KEYS: &str = "/usr/lib/transom/hwtest/root_authorized_keys";
/// transom-init's control socket.
pub const CONTROL_SOCKET: &str = "/run/transom/init.sock";
/// Where the cgroup v2 hierarchy is mounted.
pub const CGROUP_ROOT: &str = "/sys/fs/cgroup";
/// The cgroup for short-lived helper programs transom-init runs itself.
pub const INIT_GROUP: &str = "init";
/// The resource groups every Transom system has (design 3.2).
pub const GROUPS: [&str; 5] = ["system", "servers", "desktop", "apps", "game"];
/// Startup items that are part of transom-init rather than services.
pub const BUILTINS: [(&str, &str); 1] = [("drives", "built in: mounts the data disk at /data and the settings folder at /config")];

#[derive(Debug, Clone)]
pub struct Config {
    pub doc: Document,
    pub system: System,
    pub drives: Drives,
    pub startup: Vec<StartupItem>,
    pub groups: Vec<Group>,
    pub services: Vec<Service>,
    pub network: net::Network,
    pub firewall: net::Firewall,
    pub remote: net::Remote,
    pub desktop: DesktopRole,
    pub web: WebRole,
    pub files: FilesRole,
    pub freelancer: FreelancerRole,
    pub stephub: StepHubRole,
    pub updates: UpdateChecks,
    pub gameservers: Vec<GameServer>,
    pub power: power::Power,
    pub graphics: Graphics,
    pub security: Security,
    pub limited: Limited,
    pub domain: Domain,
    pub managed: Managed,
    pub scripts: Scripts,
    pub guest: Guest,
    pub kiosk: Kiosk,
    pub setup: Setup,
    pub accessibility: SystemAccess,
    /// `[vpn.NAME]`: VPN connections (R14, vpn.rs).
    pub vpns: Vec<vpn::Vpn>,
}

/// `[accessibility]`: the computer's own (R14; each person's are in their
/// accessibility.ini, transom_config::access).
#[derive(Debug, Clone, Default)]
pub struct SystemAccess {
    /// The screen reader starts with the sign-in screen (Windows+Ctrl+Enter
    /// starts it there anyway).
    pub sign_in_screen_reader: bool,
}

pub fn system_access() -> SystemAccess {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.accessibility).unwrap_or_default()
}

fn access_section(sec: &Section) -> Result<SystemAccess, Error> {
    only_keys(sec, &["sign_in_screen_reader"])?;
    Ok(SystemAccess { sign_in_screen_reader: sec.get("sign_in_screen_reader").map(Entry::as_bool).transpose()?.unwrap_or(false) })
}

/// `[guest]`: a shared Guest account (R13, docs/accounts.md, Guest and
/// kiosk): passwordless, limited, its folder emptied at sign-out.
#[derive(Debug, Clone)]
pub struct Guest {
    pub enabled: bool,
}

/// `[kiosk]`: one program, signed in automatically (R13): an account (a
/// local one, not an administrator) whose desktop is that program alone,
/// full screen, started again if it is closed.
#[derive(Debug, Clone)]
pub struct Kiosk {
    pub enabled: bool,
    pub account: Option<String>,
    /// The program: an installed app's ID (as the start menu knows it: a
    /// Flatpak's, a Windows program's), or none with `url`.
    pub app: Option<String>,
    /// A web page, shown by Jalousie.
    pub url: Option<String>,
}

/// `[setup]`: how a system made to be copied is claimed at its first start
/// (docs/accounts.md, Systems made to be copied).
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// web: the console shows `page` and a setup code, and the product's page
    /// takes the code with the administrator's password (an appliance).
    /// Otherwise (console) the person at the console chooses the password.
    pub web: bool,
    /// The page to open, `{address}` standing for this computer's address.
    pub page: Option<String>,
    /// What the page is, as the console names it ("StepHub").
    pub product: Option<String>,
}

pub fn setup() -> Setup {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.setup).unwrap_or_default()
}

fn setup_section(sec: &Section) -> Result<Setup, Error> {
    only_keys(sec, &["by", "page", "product"])?;
    let text = |k: &str| sec.value(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let web = match sec.get("by") {
        None => false,
        Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
            "console" => false,
            "web" => true,
            _ => return Err(e.error("by must be console or web")),
        },
    };
    let page = text("page");
    if let Some(p) = &page {
        if !(p.starts_with("https://") || p.starts_with("http://")) || p.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(sec.get("page").unwrap().error("page must be a web address (https://{address}:8642/)"));
        }
    }
    let product = text("product");
    if let Some(n) = &product {
        if n.chars().count() > 40 || n.chars().any(char::is_control) {
            return Err(sec.get("product").unwrap().error("product must be a name of up to 40 characters"));
        }
    }
    if web && page.is_none() {
        return Err(sec.get("by").unwrap().error("by = web needs the page to open"));
    }
    Ok(Setup { web, page, product })
}

pub fn guest() -> Guest {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.guest).unwrap_or(Guest { enabled: false })
}

pub fn kiosk() -> Kiosk {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.kiosk).unwrap_or(Kiosk { enabled: false, account: None, app: None, url: None })
}

fn guest_section(sec: &Section) -> Result<Guest, Error> {
    only_keys(sec, &["enabled"])?;
    Ok(Guest { enabled: sec.get("enabled").map(Entry::as_bool).transpose()?.unwrap_or(false) })
}

fn kiosk_section(sec: &Section) -> Result<Kiosk, Error> {
    only_keys(sec, &["enabled", "account", "app", "url"])?;
    let text = |k: &str| sec.value(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let k = Kiosk { enabled: sec.get("enabled").map(Entry::as_bool).transpose()?.unwrap_or(false), account: text("account"), app: text("app"), url: text("url") };
    if let Some(u) = &k.url {
        if !(u.starts_with("https://") || u.starts_with("http://")) {
            return Err(sec.get("url").unwrap().error("url must be a web address (https://...)"));
        }
    }
    if k.enabled && (k.account.is_none() || (k.app.is_none() && k.url.is_none())) {
        return Err(sec.get("enabled").unwrap().error("a kiosk needs an account, and an app or a url"));
    }
    Ok(k)
}

/// `[scripts]`: scripts under application control (R13, docs/quill.md):
/// who it applies to, the keys whose signatures are trusted, and the
/// folders whose scripts run unsigned.
#[derive(Debug, Clone)]
pub struct Scripts {
    /// open: any script runs; limited: limited accounts run only signed or
    /// approved ones; locked: every account does (root excepted).
    pub mode: ScriptMode,
    /// Ed25519 public keys (64 hex digits), as `transom scripts keygen` makes.
    pub trusted_keys: Vec<String>,
    /// Folders whose scripts run unsigned (an administrator's own: people
    /// must not be able to write there).
    pub approved_folders: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptMode {
    Open,
    Limited,
    Locked,
}

pub fn scripts() -> Scripts {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.scripts).unwrap_or(Scripts { mode: ScriptMode::Open, trusted_keys: Vec::new(), approved_folders: Vec::new() })
}

fn scripts_section(sec: &Section) -> Result<Scripts, Error> {
    only_keys(sec, &["mode", "trusted_keys", "approved_folders"])?;
    let mode = match sec.get("mode") {
        None => ScriptMode::Open,
        Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
            "open" => ScriptMode::Open,
            "limited" => ScriptMode::Limited,
            "locked" => ScriptMode::Locked,
            _ => return Err(e.error("mode must be open, limited or locked")),
        },
    };
    let trusted_keys: Vec<String> = sec.get("trusted_keys").map(Entry::as_list).unwrap_or_default().into_iter().map(|k| k.to_ascii_lowercase()).collect();
    for k in &trusted_keys {
        if updates::public_key(k).is_none() {
            return Err(sec.get("trusted_keys").unwrap().error(format!("'{k}' isn't a key: 64 hex digits, as transom scripts keygen makes")));
        }
    }
    let approved_folders = sec.get("approved_folders").map(Entry::as_list).unwrap_or_default();
    for f in &approved_folders {
        if !f.starts_with('/') {
            return Err(sec.get("approved_folders").unwrap().error(format!("'{f}' must be a full path (/apps/scripts)")));
        }
    }
    Ok(Scripts { mode, trusted_keys, approved_folders })
}

/// `[domain]`: Active Directory membership (R13, docs/accounts.md, Domain
/// accounts). Joined when `name` is set (by `transom admin domain join`).
#[derive(Debug, Clone)]
pub struct Domain {
    /// The domain's DNS name (`corp.example.com`); its Kerberos realm is the
    /// same in capitals.
    pub name: Option<String>,
    /// Its NetBIOS name (`CORP`), found when joining.
    pub workgroup: Option<String>,
    /// AD groups whose members are administrators here.
    pub administrators: Vec<String>,
    /// AD groups whose members are standard accounts; every other domain
    /// user is limited.
    pub standard: Vec<String>,
    /// Signing in with the last good password while no domain controller
    /// can be reached (laptops).
    pub offline: bool,
    /// The drive letter for a person's AD home folder (their profile's
    /// homeDirectory share), or None.
    pub home_drive: Option<char>,
}

impl Domain {
    pub fn joined(&self) -> bool {
        self.name.is_some() && self.workgroup.is_some()
    }

    /// The Kerberos realm: the DNS name in capitals.
    pub fn realm(&self) -> Option<String> {
        self.name.as_ref().map(|n| n.to_ascii_uppercase())
    }

    /// The role a domain user with these groups gets (names as the system
    /// shows them, with or without `DOMAIN\`): administrator for a group
    /// in `administrators`, standard for one in `standard`, else limited.
    pub fn role_for(&self, groups: &[String]) -> accounts::Role {
        let plain = |g: &str| g.rsplit(['\\', '/']).next().unwrap_or(g).trim().to_ascii_lowercase();
        let has = |list: &[String]| groups.iter().any(|g| list.iter().any(|l| plain(l) == plain(g)));
        if has(&self.administrators) {
            accounts::Role::Administrator
        } else if has(&self.standard) {
            accounts::Role::Standard
        } else {
            accounts::Role::Limited
        }
    }
}

/// The organisation's settings in managed mode (R13), as last verified:
/// laid over /config/system.ini.
pub const MANAGED: &str = "/config/managed.ini";
/// The organisation's settings key, pinned when the computer joined.
pub const MANAGED_KEYS: &str = "/config/managed/keys";

/// For a sandboxed service that stays on and reads the settings again: has
/// a settings file changed since it started? Its sandbox (Landlock) allows
/// the files that were there when it started, and saving a setting puts a
/// new file in the old one's place, which it can't read: it would carry on
/// with the built-in settings. So it ends when they change, and transom-init
/// starts it again with the new ones.
pub struct SettingsStamp(Vec<std::path::PathBuf>, Vec<Option<(u64, std::time::SystemTime)>>);

impl SettingsStamp {
    pub fn now() -> SettingsStamp {
        SettingsStamp::of(&[Path::new(OVERRIDES), Path::new(MANAGED)])
    }

    fn of(files: &[&Path]) -> SettingsStamp {
        let files: Vec<_> = files.iter().map(|p| p.to_path_buf()).collect();
        let seen = SettingsStamp::look(&files);
        SettingsStamp(files, seen)
    }

    /// Which file, and when it was written (looking needs no permission to read).
    fn look(files: &[std::path::PathBuf]) -> Vec<Option<(u64, std::time::SystemTime)>> {
        use std::os::unix::fs::MetadataExt;
        files.iter().map(|p| std::fs::metadata(p).ok().and_then(|m| Some((m.ino(), m.modified().ok()?)))).collect()
    }

    pub fn changed(&self) -> bool {
        SettingsStamp::look(&self.0) != self.1
    }

    /// Waits this long, looking once a minute; true as soon as they changed.
    pub fn wait(&self, how_long: Duration) -> bool {
        let end = std::time::Instant::now() + how_long;
        loop {
            if self.changed() {
                return true;
            }
            let left = end.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return false;
            }
            std::thread::sleep(left.min(Duration::from_secs(60)));
        }
    }
}

#[cfg(test)]
mod settings_stamp_tests {
    use super::*;

    #[test]
    fn replaced_made_and_removed() {
        let dir = std::env::temp_dir().join(format!("transom-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, new) = (dir.join("system.ini"), dir.join("managed.ini"), dir.join("system.ini.new"));
        std::fs::write(&a, "x").unwrap();
        let s = SettingsStamp::of(&[&a, &b]);
        assert!(!s.changed() && !s.wait(Duration::from_millis(5)));
        // Saved as authd saves it: a new file in its place.
        std::fs::write(&new, "x").unwrap();
        std::fs::rename(&new, &a).unwrap();
        assert!(s.changed() && s.wait(Duration::from_secs(60)));
        // One that wasn't there at first.
        let s = SettingsStamp::of(&[&a, &b]);
        std::fs::write(&b, "y").unwrap();
        assert!(s.changed());
        let s = SettingsStamp::of(&[&a, &b]);
        std::fs::remove_file(&b).unwrap();
        assert!(s.changed());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The settings managed mode sets, as (section, key), lower case: these
/// can't be changed on the computer.
pub fn managed_settings() -> Vec<(String, String)> {
    let Ok(doc) = Document::load(Path::new(MANAGED)) else { return Vec::new() };
    doc.sections().iter().flat_map(|s| s.entries().iter().map(|e| (s.name.to_ascii_lowercase(), e.key.to_ascii_lowercase())).collect::<Vec<_>>()).collect()
}

/// `[managed]`: how managed mode keeps up (set by the organisation's own
/// settings, normally): how often the settings are fetched, and where the
/// computer's inventory report goes.
#[derive(Debug, Clone)]
pub struct Managed {
    pub refresh: Duration,
    /// A share (`\\\\server\\share` or with a folder) for this computer's
    /// hardware report, once a day; None: none.
    pub inventory: Option<String>,
}

pub fn managed() -> Managed {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.managed).unwrap_or(Managed { refresh: Duration::from_secs(3600), inventory: None })
}

fn managed_section(sec: &Section) -> Result<Managed, Error> {
    only_keys(sec, &["refresh", "inventory"])?;
    let refresh = match sec.get("refresh") {
        None => Duration::from_secs(3600),
        Some(e) => {
            let d = e.as_duration()?;
            if d.as_secs() < 300 {
                return Err(e.error("refresh must be at least 5m"));
            }
            d
        }
    };
    let inventory = sec.value("inventory").map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    if let Some(i) = &inventory {
        if drives::parse_unc(i).is_none() {
            return Err(sec.get("inventory").unwrap().error("inventory must be a share, like \\\\server\\inventory"));
        }
    }
    Ok(Managed { refresh, inventory })
}

pub const DOMAIN_KEYS: [&str; 6] = ["name", "workgroup", "administrators", "standard", "offline_sign_in", "home_drive"];

/// Where a domain member keeps Samba's secrets (the computer's account),
/// its ID mappings and winbind's cache of sign-ins: root only, kept.
pub const DOMAIN_DIR: &str = "/config/samba/domain";

/// The domain settings in use, or none.
pub fn domain() -> Domain {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.domain).unwrap_or_else(|_| domain_section(&Section::empty()).expect("the built-in domain settings"))
}

fn domain_section(sec: &Section) -> Result<Domain, Error> {
    only_keys(sec, &DOMAIN_KEYS)?;
    let text = |k: &str| sec.value(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let name = text("name").map(|n| n.to_ascii_lowercase());
    if let Some(n) = &name {
        if !(n.contains('.') && n.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))) {
            return Err(sec.get("name").unwrap().error("name must be the domain's DNS name, like corp.example.com"));
        }
    }
    let workgroup = text("workgroup").map(|w| w.to_ascii_uppercase());
    if let Some(w) = &workgroup {
        if w.len() > 15 || !w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(sec.get("workgroup").unwrap().error("workgroup must be the domain's NetBIOS name (15 letters, digits, - or _)"));
        }
    }
    let home_drive = match text("home_drive") {
        None => Some('H'),
        Some(v) if v.eq_ignore_ascii_case("none") => None,
        Some(v) => {
            let l = v.trim_end_matches(':').to_ascii_uppercase();
            match l.chars().next() {
                Some(c) if l.len() == 1 && ('D'..='Z').contains(&c) => Some(c),
                _ => return Err(sec.get("home_drive").unwrap().error("home_drive must be a letter from D to Z, or none")),
            }
        }
    };
    Ok(Domain {
        name,
        workgroup,
        administrators: sec.get("administrators").map(Entry::as_list).unwrap_or_else(|| vec!["Domain Admins".into()]),
        standard: sec.get("standard").map(Entry::as_list).unwrap_or_default(),
        offline: sec.get("offline_sign_in").map(Entry::as_bool).transpose()?.unwrap_or(true),
        home_drive,
    })
}

/// `[limited]`: what limited accounts may do (R13, docs/accounts.md).
#[derive(Debug, Clone)]
pub struct Limited {
    /// Only installed programs (Terminal and the install app hidden;
    /// nothing run from their folders, temporary folders or drives).
    pub installed_only: bool,
    /// Removable drives only from the allow-list, or allowed until
    /// unplugged.
    pub usb_blocked: bool,
    /// Drives limited accounts may always use: `vvvv:pppp:serial` (one
    /// USB drive), `vvvv:pppp` (every drive of that model), or a disk's
    /// identity as transom-volumes names it.
    pub allowed_drives: Vec<String>,
}

impl Limited {
    /// Whether the allow-list lets limited accounts use the drive `id`.
    pub fn allows(&self, id: &str) -> bool {
        let id = id.to_ascii_lowercase();
        !id.is_empty()
            && self.allowed_drives.iter().any(|a| {
                let a = a.trim().to_ascii_lowercase();
                // vvvv:pppp (two parts) is every drive of that model.
                a == id || (a.matches(':').count() == 1 && id.starts_with(&format!("{a}:")))
            })
    }
}

/// The limited accounts' settings in use, or the built-in ones if
/// system.ini can't be read.
pub fn limited() -> Limited {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.limited).unwrap_or_else(|_| limited_section(&Section::empty()).expect("the built-in limited settings"))
}

pub const LIMITED_KEYS: [&str; 3] = ["installed_programs_only", "usb_storage", "allowed_drives"];

fn limited_section(sec: &Section) -> Result<Limited, Error> {
    only_keys(sec, &LIMITED_KEYS)?;
    let installed_only = sec.get("installed_programs_only").map(Entry::as_bool).transpose()?.unwrap_or(true);
    let usb_blocked = match sec.get("usb_storage") {
        None => true,
        Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
            "blocked" => true,
            "allowed" => false,
            _ => return Err(e.error("usb_storage must be blocked or allowed")),
        },
    };
    Ok(Limited { installed_only, usb_blocked, allowed_drives: sec.get("allowed_drives").map(Entry::as_list).unwrap_or_default() })
}

/// `[graphics]`: the NVIDIA driver from the non-free firmware pack
/// (docs/hardware.md, "The NVIDIA driver").
#[derive(Debug, Clone)]
pub struct Graphics {
    /// `nvidia = auto`: NVIDIA's driver for the cards it supports; `off`:
    /// nouveau for every NVIDIA card.
    pub nvidia: bool,
}

/// `[gameservers.NAME]`: a game's dedicated server (docs/roles.md), run as
/// the service gs-NAME by the account `gameservers`, sandboxed to its
/// folder, its console a pipe, its ports open to the home network only.
#[derive(Debug, Clone)]
pub struct GameServer {
    pub name: String,
    pub folder: String,
    pub ports: Vec<net::Port>,
    pub enabled: bool,
    pub file: String,
    pub line: usize,
}

/// Where game servers' folders are unless `folder` says otherwise.
pub const GAMESERVERS_DIR: &str = "/data/gameservers";

fn game_server(name: &str, sec: &Section) -> Result<(Service, GameServer), Error> {
    if !valid_unit_name(name) || name.len() > 40 {
        return Err(sec.error(format!("game server name '{name}' may only contain letters, digits, '-' and '_'")));
    }
    only_keys(sec, &GAMESERVER_KEYS)?;
    let folder = match sec.get("folder") {
        Some(e) if !e.value.trim().starts_with('/') || e.value.contains(',') || e.value.contains(char::is_whitespace) => return Err(e.error("folder must be a full path without spaces or commas")),
        Some(e) => e.value.trim().trim_end_matches('/').to_string(),
        None => format!("{GAMESERVERS_DIR}/{name}"),
    };
    let exec = sec.require("exec")?.value.trim().to_string();
    let mut ports = Vec::new();
    if let Some(e) = sec.get("ports") {
        for p in e.as_list() {
            let (proto, range) = p.split_once('/').ok_or_else(|| e.error(format!("'{p}' isn't a port, like udp/27015")))?;
            let proto = match proto { "tcp" => net::Proto::Tcp, "udp" => net::Proto::Udp, _ => return Err(e.error(format!("'{p}': tcp or udp"))) };
            let (a, b) = range.split_once('-').unwrap_or((range, range));
            let (first, last) = (a.parse::<u16>().map_err(|_| e.error(format!("'{p}' isn't a port")))?, b.parse::<u16>().map_err(|_| e.error(format!("'{p}' isn't a port")))?);
            if first < 1024 || last < first {
                return Err(e.error(format!("'{p}': game server ports are 1024 to 65535")));
            }
            ports.push(net::Port { proto, first, last, why: format!("The game server {name} is on: [gameservers.{name}] ({}:{})", e.file, e.line), local: true });
        }
    }
    let enabled = sec.get("enabled").map(Entry::as_bool).transpose()?.unwrap_or(false);
    let description = sec.value("description").map(str::trim).filter(|d| !d.is_empty()).map(|d| format!("Game server {name}: {d}")).unwrap_or_else(|| format!("Game server {name}"));
    let mut text = format!(
        "[services.gs-{name}]\ndescription = {description}\nexec = /usr/bin/env -C {folder} {exec}\nuser = gameservers\ngroup = servers\ninput = yes\nseccomp = strict\nrestart = on-failure\nneeds = {folder}\nstop_timeout = 20s\nenv = HOME={folder}\nreadable = /usr, /etc, /run/transom/etc, /proc, /sys, /dev/urandom, /run/transom/generated, {folder}\nwritable = {folder}, /dev/null\n"
    );
    if let Some(m) = sec.value("memory_max") {
        text.push_str(&format!("memory_max = {}\n", m.trim()));
    }
    let doc = Document::parse(&text, &sec.file).map_err(|e| Error { file: sec.file.to_string(), line: sec.line, message: e.message })?;
    let svc_sec = doc.section(&format!("services.gs-{name}")).expect("just written");
    let mut svc = service(&format!("gs-{name}"), svc_sec).map_err(|e| Error { file: sec.file.to_string(), line: sec.line, message: format!("[gameservers.{name}]: {}", e.message) })?;
    svc.file = sec.file.to_string();
    svc.line = sec.line;
    Ok((svc, GameServer { name: name.into(), folder, ports, enabled, file: sec.file.to_string(), line: sec.line }))
}

/// `[security]`: R12's security layers for Windows programs
/// (docs/security.md).
#[derive(Debug, Clone)]
pub struct Security {
    /// The first-run check and trial mode.
    pub check_programs: bool,
    /// `signed_programs = listed`: only `trusted_publishers` run normally.
    pub listed_only: bool,
    /// Publishers' names, and `sha256:` certificate fingerprints.
    pub trusted_publishers: Vec<String>,
    /// The network for programs in trial mode.
    pub trial_network: bool,
    pub tripwire: bool,
    pub tripwire_files: u32,
    pub tripwire_seconds: Duration,
    /// The backup drive's filesystem (or LUKS container's) UUID.
    pub backup_drive: Option<String>,
    pub backup_every: Duration,
    pub backup_hourly_for: Duration,
    pub backup_daily_for: Duration,
    pub backup_warn_after: Duration,
    /// Downloading the lists: None = auto (with the desktop role).
    pub lists: Option<bool>,
    pub lists_every: Duration,
    pub abuse_ch_key: Option<String>,
    pub browser_lists: bool,
}

impl Security {
    /// Whether the lists are downloaded on this computer.
    pub fn downloads_lists(&self, desktop: bool) -> bool {
        self.lists.unwrap_or(desktop)
    }

    /// The certificate fingerprints among `trusted_publishers`.
    pub fn pinned(&self) -> Vec<String> {
        self.trusted_publishers.iter().filter(|p| p.to_ascii_lowercase().starts_with("sha256:")).cloned().collect()
    }

    /// The names among `trusted_publishers`.
    pub fn publisher_names(&self) -> Vec<String> {
        self.trusted_publishers.iter().filter(|p| !p.to_ascii_lowercase().starts_with("sha256:")).cloned().collect()
    }
}

/// The security settings in use, or the built-in ones if system.ini can't
/// be read (programs run by people: transom-bottle, the desktop).
pub fn security() -> Security {
    Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map(|l| l.config.security).unwrap_or_else(|_| security_section(&Section::empty()).expect("the built-in security settings"))
}

fn security_section(sec: &Section) -> Result<Security, Error> {
    only_keys(sec, &SECURITY_KEYS)?;
    let yes = |k: &str, d: bool| sec.get(k).map(Entry::as_bool).transpose().map(|v| v.unwrap_or(d));
    let dur = |k: &str, d: u64, min: u64| -> Result<Duration, Error> {
        match sec.get(k) {
            None => Ok(Duration::from_secs(d)),
            Some(e) => {
                let v = e.as_duration()?;
                if v.as_secs() < min { Err(e.error(format!("{k} must be at least {min}s"))) } else { Ok(v) }
            }
        }
    };
    let listed_only = match sec.get("signed_programs") {
        None => false,
        Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
            "normal" => false,
            "listed" => true,
            _ => return Err(e.error("signed_programs must be normal or listed")),
        },
    };
    let trusted_publishers = sec.get("trusted_publishers").map(Entry::as_list).unwrap_or_default();
    for p in &trusted_publishers {
        if let Some(fp) = p.strip_prefix("sha256:").or_else(|| p.strip_prefix("SHA256:")) {
            let hex: String = fp.chars().filter(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() != 64 {
                return Err(sec.get("trusted_publishers").unwrap().error(format!("'{p}': a fingerprint is sha256: and 64 hex digits")));
            }
        }
    }
    let tripwire_files = match sec.get("tripwire_files") {
        None => 30,
        Some(e) => u32::try_from(e.as_int()?).ok().filter(|n| (5..=100_000).contains(n)).ok_or_else(|| e.error("tripwire_files must be 5 to 100000"))?,
    };
    let lists = match sec.get("lists") {
        None => None,
        Some(e) if e.value.trim().eq_ignore_ascii_case("auto") => None,
        Some(e) => Some(e.as_bool().map_err(|_| e.error("lists must be auto, yes or no"))?),
    };
    let text = |k: &str| sec.value(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    if let Some(u) = text("backup_drive") {
        if !u.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Err(sec.get("backup_drive").unwrap().error("backup_drive must be a filesystem UUID"));
        }
    }
    if let Some(k) = text("abuse_ch_key") {
        if !k.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(sec.get("abuse_ch_key").unwrap().error("abuse_ch_key must be letters and digits, as abuse.ch gives it"));
        }
    }
    Ok(Security {
        check_programs: yes("check_programs", true)?,
        listed_only,
        trusted_publishers,
        trial_network: yes("trial_network", true)?,
        tripwire: yes("tripwire", true)?,
        tripwire_files,
        tripwire_seconds: dur("tripwire_seconds", 20, 1)?,
        backup_drive: text("backup_drive"),
        backup_every: dur("backup_every", 3600, 60)?,
        backup_hourly_for: dur("backup_hourly_for", 86400, 0)?,
        backup_daily_for: dur("backup_daily_for", 30 * 86400, 0)?,
        backup_warn_after: dur("backup_warn_after", 7 * 86400, 3600)?,
        lists,
        lists_every: dur("lists_every", 12 * 3600, 3600)?,
        abuse_ch_key: text("abuse_ch_key"),
        browser_lists: yes("browser_lists", true)?,
    })
}

pub const SECURITY_KEYS: [&str; 16] = ["check_programs", "signed_programs", "trusted_publishers", "trial_network", "tripwire", "tripwire_files", "tripwire_seconds", "backup_drive", "backup_every", "backup_hourly_for", "backup_daily_for", "backup_warn_after", "lists", "lists_every", "abuse_ch_key", "browser_lists"];

/// `[updates]`: looking for updates (docs/updates.md). Transom only says an
/// update is there; installing one is always asked for.
#[derive(Debug, Clone)]
pub struct UpdateChecks {
    /// Where updates are published (a folder of manifest.ini, manifest.sig
    /// and the files: https://, or file:/// for a copy on a drive or share);
    /// empty: no checks.
    pub url: Option<String>,
    /// How often, in days (0: never). Looked at while running (R15).
    pub every_days: u64,
    /// `install = auto` (R15, the default): a found update is installed
    /// into the spare slot unattended and starts at the next restart;
    /// `notify`: only said.
    pub auto: bool,
    /// Wi-Fi networks updates aren't downloaded over (a phone's hotspot);
    /// a phone's USB or Bluetooth tethering never is.
    pub metered: Vec<String>,
}

/// `[roles.freelancer]`: the Freelancer remake's dedicated server (design 8;
/// docs/roles.md), natively, for the home network, on while `[startup]
/// freelancer` is on. Its server.ini is written from these.
#[derive(Debug, Clone)]
pub struct FreelancerRole {
    pub name: String,
    pub description: String,
    /// The game's UDP port (2302, the original game's).
    pub port: u16,
    /// Player-versus-player: optional (each player chooses), on or off.
    pub pvp: String,
    pub max_players: u32,
}

/// `[roles.stephub]`: StepHub, the Step family's server (docs/roles.md): its
/// own program, installed when asked for, on while `[startup] stephub` is on.
/// Its settings file (generated/stephub.ini) is written from these.
#[derive(Debug, Clone)]
pub struct StepHubRole {
    /// Its web port (8642).
    pub port: u16,
    /// HTTPS too, with a certificate StepHub makes for itself.
    pub https: bool,
    /// The HTTPS port (8643).
    pub https_port: u16,
}

/// Where the StepHub role's program is installed (app/) and keeps everything
/// it stores (data/): on the data disk.
pub const STEPHUB_DIR: &str = "/data/roles/stephub";

/// Where the Media role's Jellyfin and ffmpeg are installed (jellyfin/,
/// ffmpeg/) and keep their state (state/): on the data disk.
pub const MEDIA_DIR: &str = "/data/roles/media";

/// Where the Freelancer role's server is installed (server/, game/) and
/// keeps its state (state/): on the data disk.
pub const FREELANCER_DIR: &str = "/data/roles/freelancer";

/// `[roles.files]`: the File sharing role (design 8; docs/roles.md), Samba
/// sharing folders with Windows and other computers on the home network,
/// on while `[startup] files` is on.
#[derive(Debug, Clone)]
pub struct FilesRole {
    /// The Public folder shared read-only with anyone on the home network.
    pub public: bool,
    /// The Windows workgroup it shows in (WORKGROUP, as Windows').
    pub workgroup: String,
}

/// `[roles.web]`: the Web role (design 8; docs/roles.md), Caddy serving a
/// folder, on while `[startup] web` is on.
#[derive(Debug, Clone)]
pub struct WebRole {
    /// The site's files.
    pub folder: String,
    /// The site's domain name: with one, Caddy gets it a certificate and
    /// serves HTTPS (ports 80 and 443); without, plain HTTP on `port`.
    pub domain: Option<String>,
    pub port: u16,
    /// Quill Server Pages: the folder's `.qsp` pages run (quill-pages).
    pub pages: bool,
    /// How long a visitor's session lasts after their last page, minutes.
    pub session_minutes: u32,
    /// How long a page may run, seconds.
    pub page_seconds: u32,
}

/// The Web role's folder unless `[roles.web] folder` names another.
pub const WEB_FOLDER: &str = "/users/Public/Website";

/// `[roles.desktop]`: the graphical desktop (design 6 and 7).
#[derive(Debug, Clone)]
pub struct DesktopRole {
    pub enabled: bool,
    /// The console it runs on (tty1); the others keep text sign-in.
    pub console: String,
}

#[derive(Debug, Clone)]
pub struct System {
    pub hostname: String,
    pub log_size: u64,
    pub log_keep: u32,
    /// The time zone (/usr/share/zoneinfo name: UTC, Australia/Sydney).
    pub timezone: String,
    /// The keyboard layout (XKB: us, gb, de), with a variant after a colon
    /// (de:nodeadkeys).
    pub keyboard: String,
}

#[derive(Debug, Clone)]
pub struct Drives {
    /// Filesystem label of the data disk; None = no data disk.
    pub data: Option<String>,
}

#[derive(Debug, Clone)]
pub struct StartupItem {
    pub name: String,
    pub enabled: bool,
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Group {
    pub name: String,
    pub cpu_weight: Option<u64>,
    pub io_weight: Option<u64>,
    pub memory_high: Option<u64>,
    pub memory_max: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Keeps running; supervised and restarted by its policy.
    Daemon,
    /// Runs its command(s) to the end; the next startup item waits for it.
    Oneshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    Always,
    OnFailure,
    Never,
}

#[derive(Debug, Clone)]
pub struct Service {
    pub name: String,
    pub description: String,
    /// One command for a daemon; one or more, run in turn, for a oneshot.
    pub exec: Vec<Vec<String>>,
    pub kind: Kind,
    pub restart: Restart,
    /// A daemon counts as started once this path exists.
    pub ready: Option<String>,
    /// How long startup waits for `ready`, or for a oneshot to finish.
    pub timeout: Duration,
    pub user: String,
    pub group: String,
    /// "console" = one copy on every active console; otherwise a tty name.
    pub tty: Option<String>,
    pub log: bool,
    pub env: Vec<(String, String)>,
    pub stop_timeout: Duration,
    pub cpu_weight: Option<u64>,
    pub memory_max: Option<u64>,
    pub tasks_max: Option<u64>,
    /// Capabilities a service that isn't root keeps (`capabilities =
    /// net_bind_service`: ports below 1024, for the Web role), by number.
    pub capabilities: Vec<u32>,
    /// With either set, the only places the service may read (and run), and
    /// change (Landlock; docs/hardening.md). A path may name a setting,
    /// `${roles.web.folder}`.
    pub readable: Vec<String>,
    pub writable: Vec<String>,
    /// Starts only once this path exists ("/sys/class/bluetooth/*": once
    /// that folder has anything in it), e.g. a device the service drives.
    pub needs: Option<String>,
    /// Part of another service: starts, stops and restarts with it (a
    /// helper that runs as another account), and has no startup item.
    pub part_of: Option<String>,
    /// Takes console input: its standard input is a pipe,
    /// /run/transom/input/<name>, that `transom admin service send` writes to.
    pub input: bool,
    /// `seccomp = strict`: system calls a service never needs are refused
    /// (docs/hardening.md).
    pub seccomp: bool,
    pub file: String,
    pub line: usize,
}

/// The result of loading: the configuration in use, plus problems found in
/// the override file (which is then ignored as a whole).
pub struct Loaded {
    pub config: Config,
    pub warnings: Vec<Error>,
}

impl Config {
    /// Loads the defaults, then lays `overrides` over them if it exists. A
    /// broken override file is reported and ignored, so a typo in /config can
    /// never stop Transom from starting. Broken defaults are a real error.
    pub fn load(defaults: &Path, overrides: Option<&Path>) -> Result<Loaded, Error> {
        let mut base = Document::load(defaults)?;
        // Drop-ins next to the defaults (system.ini.d/*.ini, in name order):
        // a variant of the system image changing its defaults (the hardware
        // test image switches SSH on); part of the read-only image too.
        let mut dir = defaults.as_os_str().to_owned();
        dir.push(".d");
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut files: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ini")).collect();
            files.sort();
            for f in files {
                base.layer(Document::load(&f)?);
            }
        }
        let mut config = Config::from_doc(base.clone())?;
        let mut warnings = Vec::new();
        let mut doc_now = base.clone();
        if let Some(path) = overrides.filter(|p| p.exists()) {
            let layered = Document::load(path).and_then(|over| {
                check_override_names(&over)?;
                let mut doc = base.clone();
                doc.layer(over);
                Ok((Config::from_doc(doc.clone())?, doc))
            });
            match layered {
                Ok((c, d)) => {
                    config = c;
                    doc_now = d;
                }
                Err(e) => warnings.push(e),
            }
        }
        // Managed mode (R13, docs/accounts.md, Managed mode): the
        // organisation's signed settings, laid over the computer's own, so
        // what they set is theirs (authd refuses local changes to it).
        if defaults == Path::new(DEFAULTS) && Path::new(MANAGED).exists() {
            let layered = Document::load(Path::new(MANAGED)).and_then(|m| {
                check_override_names(&m)?;
                let mut doc = doc_now.clone();
                doc.layer(m);
                Config::from_doc(doc)
            });
            match layered {
                Ok(c) => config = c,
                Err(e) => warnings.push(e),
            }
        }
        Ok(Loaded { config, warnings })
    }

    pub fn from_doc(doc: Document) -> Result<Config, Error> {
        for sec in doc.sections() {
            let known = ["system", "drives", "startup", "network", "firewall", "remote", "power", "gamemode", "updates", "graphics", "security", "limited", "domain", "managed", "scripts", "guest", "kiosk", "setup", "accessibility"].iter().any(|k| sec.name.eq_ignore_ascii_case(k))
                || ["groups.", "services.", "network.", "gameservers.", "vpn."].iter().any(|p| sec.name.len() > p.len() && sec.name[..p.len()].eq_ignore_ascii_case(p))
                || FUTURE_SECTIONS.iter().any(|k| sec.name.eq_ignore_ascii_case(k) || sec.name.to_ascii_lowercase().starts_with(&format!("{k}.")));
            if !known {
                return Err(sec.error(format!("unknown section [{}]", sec.name)));
            }
        }
        let empty = Section::empty();
        let sys = doc.section("system").unwrap_or(&empty);
        only_keys(sys, &["hostname", "log_size", "log_keep", "timezone", "keyboard", "region"])?;
        if let Some(e) = sys.get("region") {
            let v = e.value.trim();
            if !v.eq_ignore_ascii_case("auto") && region::by_code(v).is_none() {
                return Err(e.error("region must be auto, AU, NZ, GB, IE, US, CA, ZA or IN"));
            }
        }
        let system = System {
            hostname: match sys.get("hostname") {
                Some(e) => hostname(e)?,
                None => "transom".into(),
            },
            log_size: sys.get("log_size").map(Entry::as_size).transpose()?.unwrap_or(1 << 20).max(4096),
            log_keep: sys.get("log_keep").map(Entry::as_int).transpose()?.unwrap_or(4).clamp(0, 100) as u32,
            timezone: match sys.get("timezone") {
                Some(e) if e.value.trim().is_empty() || e.value.contains("..") || e.value.trim().starts_with('/') || !e.value.trim().chars().all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c)) => {
                    return Err(e.error("timezone must be a zone name, like Australia/Sydney or UTC"))
                }
                Some(e) => e.value.trim().to_string(),
                None => "UTC".into(),
            },
            keyboard: match sys.get("keyboard") {
                Some(e) if e.value.trim().is_empty() || !e.value.trim().chars().all(|c| c.is_ascii_alphanumeric() || "_-:".contains(c)) => {
                    return Err(e.error("keyboard must be a layout, like us, gb or de (a variant after a colon: de:nodeadkeys)"))
                }
                Some(e) => e.value.trim().to_string(),
                None => "us".into(),
            },
        };

        let gm = doc.section("gamemode").unwrap_or(&empty);
        only_keys(gm, &["game_weight", "system_weight", "servers_weight", "background_cores", "power_mode"])?;
        for k in ["game_weight", "system_weight", "servers_weight"] {
            if let Some(e) = gm.get(k) {
                let n = e.as_int()?;
                if !(1..=10000).contains(&n) {
                    return Err(e.error(format!("{k} must be a CPU weight from 1 to 10000")));
                }
            }
        }
        if let Some(e) = gm.get("background_cores") {
            if e.as_int()? < 0 {
                return Err(e.error("background_cores must be 0 (anywhere) or more"));
            }
        }
        if let Some(e) = gm.get("power_mode") {
            if !["performance", "keep"].contains(&e.value.trim().to_ascii_lowercase().as_str()) {
                return Err(e.error("power_mode must be performance or keep"));
            }
        }

        let drv = doc.section("drives").unwrap_or(&empty);
        only_keys(drv, &["data"])?;
        let drives = Drives { data: drv.value("data").map(str::trim).filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("none")).map(String::from) };

        let mut groups = Vec::new();
        for name in GROUPS {
            let sec = doc.section(&format!("groups.{name}")).unwrap_or(&empty);
            groups.push(group(name, sec)?);
        }
        for (name, sec) in doc.sections_under("groups") {
            if !GROUPS.iter().any(|g| g.eq_ignore_ascii_case(name)) {
                return Err(sec.error(format!("[groups.{name}]: the resource groups are {}", GROUPS.join(", "))));
            }
        }

        let mut services = Vec::new();
        for (name, sec) in doc.sections_under("services") {
            if !valid_unit_name(name) {
                return Err(sec.error(format!("service name '{name}' may only contain letters, digits, '-' and '_'")));
            }
            if BUILTINS.iter().any(|(b, _)| b.eq_ignore_ascii_case(name)) {
                return Err(sec.error(format!("'{name}' is a built-in startup item and can't be a service")));
            }
            services.push(service(name, sec)?);
        }
        // Game servers (docs/roles.md): each [gameservers.NAME] becomes the
        // service gs-NAME, its own folder its sandbox, home network only.
        let mut gameservers = Vec::new();
        for (name, sec) in doc.sections_under("gameservers") {
            let (svc, gs) = game_server(name, sec)?;
            services.push(svc);
            gameservers.push(gs);
        }

        let mut startup = Vec::new();
        if let Some(sec) = doc.section("startup") {
            for e in sec.entries() {
                let name = e.key.to_ascii_lowercase();
                let builtin = BUILTINS.iter().any(|(b, _)| *b == name);
                if !builtin && !services.iter().any(|s| s.name == name) {
                    return Err(e.error(format!("startup item '{}' has no [services.{}] section", e.key, e.key)));
                }
                startup.push(StartupItem { name, enabled: e.as_bool()?, file: e.file.to_string(), line: e.line });
            }
        }
        for gs in &gameservers {
            let name = format!("gs-{}", gs.name);
            if !startup.iter().any(|s| s.name == name) {
                startup.push(StartupItem { name, enabled: gs.enabled, file: gs.file.clone(), line: gs.line });
            }
        }
        let network = net::network(&doc)?;
        let firewall = net::firewall(&doc)?;
        let remote = net::remote(&doc)?;
        let ds = doc.section("roles.desktop").unwrap_or(&empty);
        only_keys(ds, &["enabled", "console"])?;
        let desktop = DesktopRole {
            enabled: ds.get("enabled").map(Entry::as_bool).transpose()?.unwrap_or(true),
            console: ds.value("console").map(str::trim).filter(|v| !v.is_empty()).unwrap_or("tty1").to_string(),
        };
        let ws = doc.section("roles.web").unwrap_or(&empty);
        only_keys(ws, &["folder", "domain", "port", "pages", "session_minutes", "page_seconds"])?;
        let web = WebRole {
            folder: match ws.get("folder") {
                Some(e) if !e.value.trim().starts_with('/') || e.value.contains(['\n', '{', '}']) => return Err(e.error("folder must be a full path, like /users/Public/Website")),
                Some(e) => e.value.trim().trim_end_matches('/').to_string(),
                None => WEB_FOLDER.to_string(),
            },
            domain: match ws.get("domain") {
                Some(e) if e.value.trim().is_empty() => None,
                Some(e) if !e.value.trim().chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) || !e.value.contains('.') => return Err(e.error("domain must be a domain name, like example.com")),
                Some(e) => Some(e.value.trim().to_ascii_lowercase()),
                None => None,
            },
            port: match ws.get("port") {
                Some(e) => u16::try_from(e.as_int()?).ok().filter(|p| *p > 0).ok_or_else(|| e.error("port must be 1 to 65535"))?,
                None => 80,
            },
            pages: ws.get("pages").map(Entry::as_bool).transpose()?.unwrap_or(false),
            session_minutes: match ws.get("session_minutes") {
                Some(e) => u32::try_from(e.as_int()?).ok().filter(|m| (1..=1440).contains(m)).ok_or_else(|| e.error("session_minutes must be 1 to 1440"))?,
                None => 20,
            },
            page_seconds: match ws.get("page_seconds") {
                Some(e) => u32::try_from(e.as_int()?).ok().filter(|s| (1..=3600).contains(s)).ok_or_else(|| e.error("page_seconds must be 1 to 3600"))?,
                None => 30,
            },
        };
        let fs = doc.section("roles.files").unwrap_or(&empty);
        only_keys(fs, &["public", "workgroup"])?;
        let files = FilesRole {
            public: fs.get("public").map(Entry::as_bool).transpose()?.unwrap_or(true),
            workgroup: match fs.get("workgroup") {
                Some(e) if e.value.trim().is_empty() || e.value.trim().len() > 15 || !e.value.trim().chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => {
                    return Err(e.error("workgroup must be 1 to 15 letters, digits, '-' or '_', like WORKGROUP"))
                }
                Some(e) => e.value.trim().to_ascii_uppercase(),
                None => "WORKGROUP".to_string(),
            },
        };
        let sh = doc.section("roles.stephub").unwrap_or(&empty);
        only_keys(sh, &["port", "https", "https_port"])?;
        let port_of = |key: &str, default: u16| -> Result<u16, Error> {
            match sh.get(key) {
                Some(e) => u16::try_from(e.as_int()?).ok().filter(|p| *p >= 1024).ok_or_else(|| e.error(format!("{key} must be 1024 to 65535"))),
                None => Ok(default),
            }
        };
        let stephub = StepHubRole { port: port_of("port", 8642)?, https: sh.get("https").map(Entry::as_bool).transpose()?.unwrap_or(false), https_port: port_of("https_port", 8643)? };
        if stephub.https && stephub.https_port == stephub.port {
            return Err(sh.get("https_port").or(sh.get("port")).unwrap().error("https_port must differ from port"));
        }
        let fl = doc.section("roles.freelancer").unwrap_or(&empty);
        only_keys(fl, &["name", "description", "port", "pvp", "max_players"])?;
        let text = |key: &str, default: &str, max: usize| -> Result<String, Error> {
            match fl.get(key) {
                Some(e) if e.value.contains([';', '\n']) || e.value.trim().chars().count() > max => {
                    Err(e.error(format!("{key} must be one line of at most {max} characters, without ';'")))
                }
                Some(e) => Ok(e.value.trim().to_string()),
                None => Ok(default.to_string()),
            }
        };
        let freelancer = FreelancerRole {
            name: text("name", "Freelancer on Transom", 64)?,
            description: text("description", "", 300)?,
            port: match fl.get("port") {
                Some(e) => u16::try_from(e.as_int()?).ok().filter(|p| *p >= 1024).ok_or_else(|| e.error("port must be 1024 to 65535"))?,
                None => 2302,
            },
            pvp: match fl.get("pvp") {
                Some(e) if !["optional", "on", "off"].contains(&e.value.trim()) => return Err(e.error("pvp must be optional, on or off")),
                Some(e) => e.value.trim().to_string(),
                None => "optional".to_string(),
            },
            max_players: match fl.get("max_players") {
                Some(e) => u32::try_from(e.as_int()?).ok().filter(|n| (1..=1000).contains(n)).ok_or_else(|| e.error("max_players must be 1 to 1000"))?,
                None => 200,
            },
        };
        let us = doc.section("updates").unwrap_or(&empty);
        only_keys(us, &["url", "check", "install", "metered"])?;
        let updates = UpdateChecks {
            url: match us.get("url") {
                Some(e) if e.value.trim().is_empty() => None,
                Some(e) if !(e.value.trim().starts_with("https://") || e.value.trim().starts_with("file:///")) || e.value.trim().contains(char::is_whitespace) => {
                    return Err(e.error("url must be an https:// address, or file:///folder for a copy on this computer"))
                }
                Some(e) => Some(e.value.trim().trim_end_matches('/').to_string()),
                None => None,
            },
            auto: match us.value("install").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
                None | Some("auto") => true,
                Some("notify") => false,
                Some(_) => return Err(us.get("install").unwrap().error("install must be auto or notify")),
            },
            metered: us.get("metered").map(|e| e.as_list()).unwrap_or_default(),
            every_days: match us.value("check").map(str::trim) {
                None | Some("daily") => 1,
                Some("weekly") => 7,
                Some("never") => 0,
                Some(_) => return Err(us.get("check").unwrap().error("check must be weekly, daily or never")),
            },
        };
        let power = power::power(&doc)?;
        let gr = doc.section("graphics").unwrap_or(&empty);
        only_keys(gr, &["nvidia"])?;
        let graphics = Graphics {
            nvidia: match gr.get("nvidia") {
                None => true,
                Some(e) => match e.value.trim().to_ascii_lowercase().as_str() {
                    "auto" | "yes" | "on" => true,
                    "off" | "no" => false,
                    _ => return Err(e.error("nvidia must be auto (NVIDIA's driver where it supports the card) or off (nouveau for every NVIDIA card)")),
                },
            },
        };
        let security = security_section(doc.section("security").unwrap_or(&empty))?;
        let limited = limited_section(doc.section("limited").unwrap_or(&empty))?;
        let domain = domain_section(doc.section("domain").unwrap_or(&empty))?;
        let managed = managed_section(doc.section("managed").unwrap_or(&empty))?;
        let scripts = scripts_section(doc.section("scripts").unwrap_or(&empty))?;
        let guest = guest_section(doc.section("guest").unwrap_or(&empty))?;
        let kiosk = kiosk_section(doc.section("kiosk").unwrap_or(&empty))?;
        let setup = setup_section(doc.section("setup").unwrap_or(&empty))?;
        let accessibility = access_section(doc.section("accessibility").unwrap_or(&empty))?;
        let mut vpns = Vec::new();
        for sec in doc.sections() {
            if sec.name.len() > 4 && sec.name[..4].eq_ignore_ascii_case("vpn.") {
                vpns.push(vpn::section(&sec.name[4..], sec)?);
            }
        }
        for s in &services {
            if let Some(p) = &s.part_of {
                if !services.iter().any(|o| o.name.eq_ignore_ascii_case(p) && o.part_of.is_none()) {
                    return Err(Error { file: s.file.clone(), line: s.line, message: format!("[services.{}] part_of: there is no service '{p}' (of its own) to be part of", s.name) });
                }
            }
        }
        Ok(Config { doc, system, drives, startup, groups, services, network, firewall, remote, desktop, web, files, freelancer, stephub, updates, gameservers, power, graphics, security, limited, domain, managed, scripts, guest, kiosk, setup, accessibility, vpns })
    }

    pub fn service(&self, name: &str) -> Option<&Service> {
        self.services.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// Whether a startup item is switched on.
    pub fn starts(&self, name: &str) -> Option<&StartupItem> {
        self.startup.iter().find(|s| s.name == name && s.enabled)
    }
}

/// Sections the design reserves for later roadmap steps. They are accepted
/// (and shown by `transom config show`) but not acted on yet.
const FUTURE_SECTIONS: [&str; 2] = ["roles", "hardware"];

/// The override file may only name sections the defaults know about or the
/// service/group families, so a misspelt section header is caught.
fn check_override_names(doc: &Document) -> Result<(), Error> {
    for sec in doc.sections() {
        if sec.name.is_empty() {
            let e = &sec.entries()[0];
            return Err(e.error(format!("'{}' must be inside a [section]", e.key)));
        }
    }
    Ok(())
}

pub(crate) fn only_keys(sec: &Section, allowed: &[&str]) -> Result<(), Error> {
    for e in sec.entries() {
        if !allowed.iter().any(|k| k.eq_ignore_ascii_case(&e.key)) {
            return Err(e.error(format!("[{}] has no setting '{}' (known: {})", sec.name, e.key, allowed.join(", "))));
        }
    }
    Ok(())
}

fn hostname(e: &Entry) -> Result<String, Error> {
    let v = e.value.trim();
    let ok = !v.is_empty() && v.len() <= 63 && !v.starts_with('-') && !v.ends_with('-') && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !ok {
        return Err(e.error("hostname may only contain letters, digits and '-' (63 at most, not starting or ending with '-')"));
    }
    Ok(v.to_ascii_lowercase())
}

impl Service {
    /// Whether what the service `needs` is there (always, if it needs nothing).
    pub fn device_present(&self) -> bool {
        match &self.needs {
            None => true,
            Some(p) => match p.strip_suffix("/*") {
                Some(dir) => std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some()),
                None => Path::new(p).exists(),
            },
        }
    }
}

pub fn valid_unit_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn group(name: &str, sec: &Section) -> Result<Group, Error> {
    only_keys(sec, &["cpu_weight", "io_weight", "memory_high", "memory_max"])?;
    Ok(Group {
        name: name.to_string(),
        cpu_weight: weight(sec.get("cpu_weight"))?,
        io_weight: weight(sec.get("io_weight"))?,
        memory_high: sec.get("memory_high").map(Entry::as_size).transpose()?,
        memory_max: sec.get("memory_max").map(Entry::as_size).transpose()?,
    })
}

fn weight(e: Option<&Entry>) -> Result<Option<u64>, Error> {
    let Some(e) = e else { return Ok(None) };
    let n = e.as_int()?;
    if !(1..=10000).contains(&n) {
        return Err(e.error(format!("'{}' must be between 1 and 10000", e.key)));
    }
    Ok(Some(n as u64))
}

/// What a [gameservers.NAME] section may set (docs/roles.md).
pub const GAMESERVER_KEYS: [&str; 6] = ["description", "folder", "exec", "ports", "enabled", "memory_max"];

pub const SERVICE_KEYS: [&str; 22] = [
    "description", "exec", "type", "restart", "ready", "timeout", "user", "group", "tty", "log", "env", "stop_timeout",
    "cpu_weight", "memory_max", "tasks_max", "needs", "capabilities", "readable", "writable", "part_of", "input", "seccomp",
];

/// The capabilities a service may keep, by name (only what a role needs).
const CAPABILITIES: [(&str, u32); 1] = [("net_bind_service", 10)];

/// A list of full paths (or `${section.key}` settings).
fn paths(e: Option<&Entry>) -> Result<Vec<String>, Error> {
    let Some(e) = e else { return Ok(Vec::new()) };
    let list = e.as_list();
    let setting = |p: &str| p.strip_prefix("${").and_then(|r| r.split_once('}')).is_some_and(|(_, rest)| rest.is_empty() || rest.starts_with('/'));
    if let Some(p) = list.iter().find(|p| !p.starts_with('/') && !setting(p)) {
        return Err(e.error(format!("'{p}' isn't a full path (or a setting, like ${{roles.web.folder}}, maybe with more after it)")));
    }
    Ok(list)
}

impl Config {
    /// A path from a service's readable/writable list, with a `${section.key}`
    /// setting replaced by its value, and anything after it kept
    /// (`${roles.web.folder}/App_Data`); None if there is no such setting.
    pub fn expand_path(&self, p: &str) -> Option<String> {
        let Some((name, rest)) = p.strip_prefix("${").and_then(|r| r.split_once('}')) else { return Some(p.to_string()) };
        let (section, key) = name.rsplit_once('.')?;
        let value = self.doc.value(section, key).map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| v.starts_with('/'))?;
        Some(format!("{value}{rest}"))
    }
}

fn service(name: &str, sec: &Section) -> Result<Service, Error> {
    only_keys(sec, &SERVICE_KEYS)?;
    let kind = match sec.value("type").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("daemon") => Kind::Daemon,
        Some("oneshot") => Kind::Oneshot,
        Some(_) => return Err(sec.get("type").unwrap().error("type must be daemon or oneshot")),
    };
    let exec_entry = sec.require("exec")?;
    let mut exec = Vec::new();
    for line in exec_entry.value.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let words = split_command(line).map_err(|m| exec_entry.error(m))?;
        if !words[0].starts_with('/') {
            return Err(exec_entry.error(format!("exec must start with a full path, like /usr/bin/{}", words[0])));
        }
        exec.push(words);
    }
    if exec.is_empty() {
        return Err(exec_entry.error("exec is empty"));
    }
    if kind == Kind::Daemon && exec.len() > 1 {
        return Err(exec_entry.error("a daemon runs one command; several lines are only for type = oneshot"));
    }
    let restart = match sec.value("restart").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None if kind == Kind::Oneshot => Restart::Never,
        None | Some("always") => Restart::Always,
        Some("on-failure") => Restart::OnFailure,
        Some("never") | Some("no") => Restart::Never,
        Some(_) => return Err(sec.get("restart").unwrap().error("restart must be always, on-failure or never")),
    };
    if kind == Kind::Oneshot && restart != Restart::Never {
        return Err(sec.get("restart").unwrap().error("a oneshot runs once; restart only applies to daemons"));
    }
    let group = sec.value("group").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_else(|| "system".into());
    if !GROUPS.contains(&group.as_str()) {
        return Err(sec.get("group").unwrap().error(format!("group must be one of {}", GROUPS.join(", "))));
    }
    let mut env = Vec::new();
    if let Some(e) = sec.get("env") {
        for item in e.as_list() {
            let Some((k, v)) = item.split_once('=') else {
                return Err(e.error(format!("env item '{item}' should be NAME=value")));
            };
            env.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let tasks_max = match sec.get("tasks_max") {
        Some(e) => Some(u64::try_from(e.as_int()?).map_err(|_| e.error("tasks_max must be positive"))?),
        None => None,
    };
    let mut capabilities = Vec::new();
    if let Some(e) = sec.get("capabilities") {
        for w in e.as_list() {
            match CAPABILITIES.iter().find(|(n, _)| n.eq_ignore_ascii_case(w.trim())) {
                Some((_, c)) => capabilities.push(*c),
                None => return Err(e.error(format!("capabilities can only be {}", CAPABILITIES.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")))),
            }
        }
    }
    Ok(Service {
        name: name.to_ascii_lowercase(),
        description: sec.value("description").unwrap_or("").trim().to_string(),
        exec,
        kind,
        restart,
        ready: sec.value("ready").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
        timeout: sec.get("timeout").map(Entry::as_duration).transpose()?.unwrap_or(Duration::from_secs(90)),
        user: sec.value("user").map(|v| v.trim().to_string()).unwrap_or_else(|| "root".into()),
        group,
        tty: sec.value("tty").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
        log: sec.get("log").map(Entry::as_bool).transpose()?.unwrap_or(true),
        env,
        stop_timeout: sec.get("stop_timeout").map(Entry::as_duration).transpose()?.unwrap_or(Duration::from_secs(10)),
        cpu_weight: weight(sec.get("cpu_weight"))?,
        memory_max: sec.get("memory_max").map(Entry::as_size).transpose()?,
        tasks_max,
        capabilities,
        readable: paths(sec.get("readable"))?,
        writable: paths(sec.get("writable"))?,
        needs: match sec.get("needs") {
            Some(e) if !e.value.trim().starts_with('/') || e.value.trim()[..e.value.trim().len().saturating_sub(1)].contains('*') => {
                return Err(e.error("needs must be a full path, with '*' only as the last part (like /sys/class/bluetooth/*)"))
            }
            Some(e) => Some(e.value.trim().to_string()),
            None => None,
        },
        part_of: sec.value("part_of").map(|v| v.trim().to_string()).filter(|v| !v.is_empty()),
        input: sec.get("input").map(Entry::as_bool).transpose()?.unwrap_or(false),
        seccomp: match sec.get("seccomp") {
            None => false,
            Some(e) if e.value.trim() == "strict" => true,
            Some(e) if e.value.trim() == "none" => false,
            Some(e) => return Err(e.error("seccomp must be strict or none")),
        },
        file: sec.file.to_string(),
        line: sec.line,
    })
}

/// Splits a command line into words: spaces separate, '...' and "..." quote,
/// and a backslash escapes the next character (outside single quotes).
pub fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => cur.push(ch),
                        None => return Err("unclosed ' quote in exec".into()),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => cur.push(chars.next().ok_or("exec ends with a backslash")?),
                        Some(ch) => cur.push(ch),
                        None => return Err("unclosed \" quote in exec".into()),
                    }
                }
            }
            '\\' => {
                in_word = true;
                cur.push(chars.next().ok_or("exec ends with a backslash")?);
            }
            _ => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    if words.is_empty() {
        return Err("empty command".into());
    }
    Ok(words)
}

/// A user account from /etc/passwd.
#[derive(Debug, Clone)]
pub struct User {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
}

pub fn lookup_user(name: &str) -> Option<User> {
    let text = std::fs::read_to_string("/etc/passwd").ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 7 || f[0] != name {
            return None;
        }
        Some(User { name: f[0].to_string(), uid: f[2].parse().ok()?, gid: f[3].parse().ok()?, home: f[5].to_string(), shell: f[6].to_string() })
    })
}

/// A group's ID from /etc/group.
pub fn lookup_group(name: &str) -> Option<u32> {
    let text = std::fs::read_to_string("/etc/group").ok()?;
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 3 && f[0] == name).then(|| f[2].parse().ok()).flatten()
    })
}

pub fn user_name(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|t| t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 2 && f[2] == uid.to_string()).then(|| f[0].to_string())
        }))
        .unwrap_or_else(|| uid.to_string())
}

/// The unit name for a service running on a tty ("console@ttyS0"), or the
/// plain service name.
pub fn unit_name(service: &str, tty: Option<&str>) -> String {
    match tty {
        Some(t) => format!("{service}@{t}"),
        None => service.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "[system]\nhostname = transom\n[startup]\nudevd = yes\ndrives = yes\n[services.udevd]\nexec = /usr/lib/systemd/systemd-udevd\nready = /run/udev/control\n";

    fn cfg(text: &str) -> Result<Config, Error> {
        Config::from_doc(Document::parse(text, "t.ini").unwrap())
    }

    #[test]
    fn setup_by_web_needs_a_page() {
        let c = cfg("[setup]\nby = web\npage = http://{address}:8642/\nproduct = StepHub\n").unwrap();
        assert!(c.setup.web);
        assert_eq!(c.setup.page.as_deref(), Some("http://{address}:8642/"));
        assert!(!cfg("").unwrap().setup.web);
        assert!(cfg("[setup]\nby = web\n").unwrap_err().message.contains("needs the page"));
        assert!(cfg("[setup]\nby = mail\n").unwrap_err().message.contains("console or web"));
        assert!(cfg("[setup]\npage = ftp://x/\n").unwrap_err().message.contains("web address"));
    }

    #[test]
    fn defaults_parse() {
        let c = cfg(BASE).unwrap();
        assert_eq!(c.system.hostname, "transom");
        assert_eq!(c.startup.len(), 2);
        let s = c.service("udevd").unwrap();
        assert_eq!((s.kind, s.restart, s.group.as_str(), s.log), (Kind::Daemon, Restart::Always, "system", true));
        assert_eq!(c.groups.len(), 5);
    }

    #[test]
    fn override_keeps_source() {
        let mut d = Document::parse(BASE, "defaults.ini").unwrap();
        d.layer(Document::parse("[system]\nhostname = Box-1\n[startup]\nudevd = no\n", "/config/system.ini").unwrap());
        let c = Config::from_doc(d).unwrap();
        assert_eq!(c.system.hostname, "box-1");
        let e = c.doc.get("system", "hostname").unwrap();
        assert_eq!((&*e.file, e.line), ("/config/system.ini", 2));
        assert!(!c.startup[0].enabled);
        assert_eq!(c.startup[0].file, "/config/system.ini");
    }

    #[test]
    fn mistakes_are_caught() {
        assert!(cfg("[startup]\nnope = yes\n").unwrap_err().message.contains("no [services.nope]"));
        assert!(cfg("[services.x]\nexec = sleep 1\n").unwrap_err().message.contains("full path"));
        assert!(cfg("[services.x]\nexec = /bin/a\nrestrat = always\n").unwrap_err().message.contains("no setting 'restrat'"));
        assert!(cfg("[sytem]\nhostname = a\n").unwrap_err().message.contains("unknown section"));
        assert!(cfg("[system]\nhostname = -bad\n").is_err());
        assert!(cfg("[services.x]\nexec =\n    /bin/a\n    /bin/b\n").unwrap_err().message.contains("oneshot"));
        assert!(cfg("[services.x]\ntype = oneshot\nexec =\n    /bin/a\n    /bin/b\n").is_ok());
        assert!(cfg("[groups.games]\ncpu_weight = 5\n").is_err());
        assert!(cfg("[services.drives]\nexec = /bin/a\n").is_err());
    }

    #[test]
    fn command_splitting() {
        assert_eq!(split_command(r#"/bin/sh -c 'echo "hi there"' a\ b "c\"d""#).unwrap(), vec!["/bin/sh", "-c", "echo \"hi there\"", "a b", "c\"d"]);
        assert!(split_command("/bin/a 'open").is_err());
    }
}

#[cfg(test)]
mod limited_tests {
    use super::*;

    #[test]
    fn allow_list() {
        let sec = Document::parse("[limited]\nallowed_drives = 0781:5583, 0951:1666:ABC123, serial-qemu_harddisk\nusb_storage = blocked\n", "t.ini").unwrap();
        let l = limited_section(sec.section("limited").unwrap()).unwrap();
        assert!(l.usb_blocked && l.installed_only);
        assert!(l.allows("0781:5583:4c530001"));
        assert!(l.allows("0781:5583"));
        assert!(!l.allows("0781:5584:4c530001"));
        assert!(l.allows("0951:1666:abc123"));
        assert!(!l.allows("0951:1666:abc124"));
        assert!(l.allows("serial-qemu_harddisk"));
        assert!(!l.allows(""));
        assert_eq!(drives::usb_id("0781", "5583", " 4C53 0001 "), "0781:5583:4c530001");
        assert_eq!(drives::usb_id("46f4", "0001", ""), "46f4:0001");
        let bad = Document::parse("[limited]\nusb_storage = maybe\n", "t.ini").unwrap();
        assert!(limited_section(bad.section("limited").unwrap()).is_err());
    }

    #[test]
    fn domain_roles() {
        let doc = Document::parse("[domain]\nname = Corp.Test\nworkgroup = corp\nadministrators = Domain Admins, IT Staff\nstandard = Staff\n", "t.ini").unwrap();
        let d = domain_section(doc.section("domain").unwrap()).unwrap();
        assert!(d.joined());
        assert_eq!(d.realm().as_deref(), Some("CORP.TEST"));
        assert_eq!(d.workgroup.as_deref(), Some("CORP"));
        assert_eq!(d.home_drive, Some('H'));
        assert_eq!(d.role_for(&["domain users".into(), "CORP\\domain admins".into()]), accounts::Role::Administrator);
        assert_eq!(d.role_for(&["staff".into()]), accounts::Role::Standard);
        assert_eq!(d.role_for(&["domain users".into()]), accounts::Role::Limited);
        let empty = domain_section(&Section::empty()).unwrap();
        assert!(!empty.joined() && empty.offline);
        assert_eq!(empty.administrators, vec!["Domain Admins".to_string()]);
        for bad in ["[domain]\nname = corp\n", "[domain]\nworkgroup = waytoolongworkgroupname\n", "[domain]\nhome_drive = C\n"] {
            let doc = Document::parse(bad, "t.ini").unwrap();
            assert!(domain_section(doc.section("domain").unwrap()).is_err(), "{bad}");
        }
    }
}

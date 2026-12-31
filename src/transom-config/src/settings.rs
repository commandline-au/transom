//! What the Settings app shows (roadmap step 11): every setting of
//! system.ini, with a label, a line of help and the kind of value it takes,
//! grouped in pages. The sections with names chosen by the computer
//! (`[startup]` items, `[network.NAME]` interfaces, `[groups.NAME]`,
//! `[gameservers.NAME]`, `[services.NAME]`) are listed from the
//! configuration in use, and new interfaces, game servers and services can
//! be added (each key of their sections described here too).
//!
//! A test checks that every key the built-in settings have, and every key
//! the role sections accept, is described here, so nothing can be added to
//! system.ini without the Settings app knowing it.

use crate::Config;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// yes or no.
    Bool,
    /// A whole number in a range.
    Number { min: i64, max: i64 },
    /// Free text (checked when saved).
    Text,
    /// One of these values, with what each means.
    Choice(&'static [(&'static str, &'static str)]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Page {
    System,
    Network,
    Remote,
    Power,
    Games,
    Roles,
    Updates,
    Security,
    Startup,
    Services,
}

impl Page {
    pub const ALL: [Page; 10] = [Page::System, Page::Network, Page::Remote, Page::Power, Page::Games, Page::Roles, Page::Updates, Page::Security, Page::Startup, Page::Services];

    pub fn title(self) -> &'static str {
        match self {
            Page::System => "System",
            Page::Network => "Network",
            Page::Remote => "Firewall and remote access",
            Page::Power => "Power",
            Page::Games => "Games and performance",
            Page::Roles => "Server roles",
            Page::Updates => "Updates",
            Page::Security => "Security",
            Page::Startup => "Startup",
            Page::Services => "Services",
        }
    }

    /// Pages whose rows are one section at a time, picked from a list.
    pub fn chooses_section(self) -> bool {
        self == Page::Services
    }

    /// What a page can add (a new named section): the button's words and
    /// the name box's hint.
    pub fn adds(self) -> Option<(&'static str, &'static str)> {
        match self {
            Page::Network => Some(("Add an interface", "its name, like eth1")),
            Page::Roles => Some(("Add a game server", "its name, like valheim")),
            Page::Services => Some(("Add a service", "its name, like myserver")),
            _ => None,
        }
    }
}

/// Whether `name` can be a new section on `page` (as the parser takes it).
pub fn check_new_name(page: Page, name: &str) -> Result<(), String> {
    let ok = match page {
        Page::Network => !name.is_empty() && name.len() <= 15 && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)),
        Page::Roles => crate::valid_unit_name(name) && name.len() <= 40,
        Page::Services => crate::valid_unit_name(name) && !name.starts_with("gs-"),
        _ => false,
    };
    if ok { Ok(()) } else { Err(format!("'{name}' can't be a name here: letters, digits, '-' and '_'")) }
}

const RESTARTS: &[(&str, &str)] = &[("always", "Always (the default for a daemon)"), ("on-failure", "Only after a failure"), ("never", "Never")];

/// Every key of a [services.NAME] section: (key, label, help, kind), the
/// default first in a choice.
pub const SERVICE_FIELDS: &[(&str, &str, &str, Kind)] = &[
    ("description", "Description", "Shown by transom startup and Task Manager.", Kind::Text),
    ("exec", "Command", "Starting with a full path, like /usr/bin/myserver --port 8080 (required).", Kind::Text),
    ("type", "Kind", "A daemon keeps running and is supervised; a oneshot runs to the end.", Kind::Choice(&[("daemon", "Daemon (the default)"), ("oneshot", "Oneshot")])),
    ("restart", "Restart", "When a daemon is started again after it ends.", Kind::Choice(RESTARTS)),
    ("ready", "Ready when", "A path the daemon makes once it is ready, such as its socket; startup waits for it.", Kind::Text),
    ("timeout", "Startup wait", "How long startup waits for it to be ready (90s if empty).", Kind::Text),
    ("user", "Account", "The account it runs as (root if empty).", Kind::Text),
    ("group", "Resource group", "Its group: system (the default), servers, desktop or game.", Kind::Text),
    ("tty", "Terminal", "Runs on a terminal, like tty2, instead of logging (empty: no terminal).", Kind::Text),
    ("log", "Log", "Its output goes to /data/logs/NAME.log.", Kind::Choice(&[("yes", "Logged (the default)"), ("no", "Not logged")])),
    ("env", "Environment", "Extra variables: NAME=value, NAME2=value.", Kind::Text),
    ("stop_timeout", "Stop wait", "How long a stopping service gets before it is ended (10s if empty).", Kind::Text),
    ("cpu_weight", "Processor share", "Within its group (100 is normal; empty: normal).", Kind::Text),
    ("memory_max", "Memory limit", "For it and everything it starts, like 2G (empty: none).", Kind::Text),
    ("tasks_max", "Process limit", "Most processes and threads at once (empty: none).", Kind::Text),
    ("needs", "Waits for", "A path it starts once it exists, like a device (empty: starts at once).", Kind::Text),
    ("capabilities", "Root rights kept", "Only net_bind_service (ports below 1024) for a service that isn't root.", Kind::Text),
    ("readable", "Sandbox: readable", "With this or the next set it is sandboxed: full paths it may read, comma separated.", Kind::Text),
    ("writable", "Sandbox: writable", "Full paths it may change, comma separated.", Kind::Text),
    ("part_of", "Part of", "Another service it starts and stops with (then it has no startup item).", Kind::Text),
    ("input", "Console input", "Lines sent with transom admin service send NAME TEXT.", Kind::Choice(&[("no", "None (the default)"), ("yes", "From a pipe")])),
    ("seccomp", "System call filter", "Refuses system calls no service needs.", Kind::Choice(&[("none", "None (the default)"), ("strict", "Strict")])),
];

/// Every key of a [gameservers.NAME] section.
pub const GAMESERVER_FIELDS: &[(&str, &str, &str, Kind)] = &[
    ("description", "Description", "A line for transom gameservers and Task Manager.", Kind::Text),
    ("exec", "Command", "Run in its folder, like ./server -port 2456 (required).", Kind::Text),
    ("ports", "Ports", "What players connect to, like udp/2456-2458, tcp/27015 (home network only).", Kind::Text),
    ("folder", "Folder", "Where its files are (/data/gameservers/NAME if empty).", Kind::Text),
    ("enabled", "Start with the computer", "Off: started by hand (transom service start gs-NAME).", Kind::Choice(&[("no", "No (the default)"), ("yes", "Yes")])),
    ("memory_max", "Memory limit", "The most memory it may use, like 4G (empty: none).", Kind::Text),
];

/// Every key of a [network.NAME] section.
pub const INTERFACE_FIELDS: &[(&str, &str, &str, Kind)] = &[
    ("dhcp", "automatic address", "Off to give this interface a fixed address.", Kind::Bool),
    ("address", "fixed address", "Like 192.168.1.10/24.", Kind::Text),
    ("gateway", "gateway", "The router, like 192.168.1.1.", Kind::Text),
];

/// The rows of one named section of a page.
pub fn section_rows(page: Page, name: &str) -> Vec<Setting> {
    let (sec, fields, prefix) = match page {
        Page::Network => (format!("network.{name}"), INTERFACE_FIELDS, format!("{name}: ")),
        Page::Roles => (format!("gameservers.{name}"), GAMESERVER_FIELDS, format!("Game server {name}: ")),
        Page::Services => (format!("services.{name}"), SERVICE_FIELDS, String::new()),
        _ => return Vec::new(),
    };
    fields.iter().map(|&(k, l, h, kind)| Setting { page, section: sec.clone(), key: k.into(), label: format!("{prefix}{l}"), help: h.into(), kind }).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub page: Page,
    pub section: String,
    pub key: String,
    pub label: String,
    pub help: String,
    pub kind: Kind,
}

const ACTIONS: &[(&str, &str)] = &[("sleep", "Sleep"), ("hibernate", "Hibernate"), ("shutdown", "Switch off"), ("nothing", "Do nothing")];
const LID_ACTIONS: &[(&str, &str)] = &[("sleep", "Sleep"), ("hibernate", "Hibernate"), ("shutdown", "Switch off"), ("lock", "Lock"), ("nothing", "Do nothing")];
const CRITICAL: &[(&str, &str)] = &[("hibernate", "Hibernate"), ("sleep", "Sleep"), ("shutdown", "Switch off")];
const PROFILES: &[(&str, &str)] = &[("power-saver", "Power saver"), ("balanced", "Balanced"), ("performance", "Performance")];
const SIGNED: &[(&str, &str)] = &[("normal", "Run normally (the default)"), ("listed", "Only trusted publishers' run normally")];
const SCRIPT_MODES: &[(&str, &str)] = &[("open", "Any script runs (the default)"), ("limited", "Limited accounts: signed or approved scripts only"), ("locked", "Every account: signed or approved scripts only")];
const USB: &[(&str, &str)] = &[("blocked", "Only allowed drives (the default)"), ("allowed", "Any drive")];
const LISTS: &[(&str, &str)] = &[("auto", "With the desktop (the default)"), ("yes", "Always"), ("no", "Never")];
const YESNO_CHECK: &[(&str, &str)] = &[("daily", "Every day"), ("weekly", "Every week"), ("never", "Never")];
const REGION: &[(&str, &str)] = &[("auto", "From the time zone"), ("AU", "Australia"), ("NZ", "New Zealand"), ("GB", "United Kingdom"), ("IE", "Ireland"), ("US", "United States"), ("CA", "Canada"), ("ZA", "South Africa"), ("IN", "India")];
const INSTALL: &[(&str, &str)] = &[("auto", "Automatically, ready at the next restart"), ("notify", "Only say an update is there")];
const PVP: &[(&str, &str)] = &[("optional", "Each player chooses"), ("on", "On for everyone"), ("off", "Off")];
const NVIDIA: &[(&str, &str)] = &[("auto", "NVIDIA's driver where it supports the card"), ("off", "nouveau (the open driver) for every NVIDIA card")];
const GAME_POWER: &[(&str, &str)] = &[("performance", "Run flat out"), ("keep", "Leave the power mode as it is")];

/// (page, section, key, label, help, kind) for the fixed sections.
const FIXED: &[(Page, &str, &str, &str, &str, Kind)] = &[
    (Page::System, "system", "hostname", "Computer name", "Its name on the network (Windows shows it in capitals, up to 15 letters).", Kind::Text),
    (Page::System, "system", "region", "Region", "How dates, times and numbers are written, in Transom and in Windows programs; automatic follows the time zone. From the next sign-in.", Kind::Choice(REGION)),
    (Page::System, "system", "timezone", "Time zone", "Like Australia/Sydney or Europe/London (UTC until set); the clock and programs follow it from the next start.", Kind::Text),
    (Page::System, "system", "keyboard", "Keyboard layout", "Like us, gb, de or fr (a variant after a colon: de:nodeadkeys); from the next start.", Kind::Text),
    (Page::System, "system", "log_size", "Log size", "Each log is started afresh once it is this big, like 1M.", Kind::Text),
    (Page::System, "system", "log_keep", "Old logs kept", "How many earlier copies of each log are kept.", Kind::Number { min: 0, max: 100 }),
    (Page::Network, "network", "dhcp", "Automatic addresses (DHCP)", "On every network interface without its own settings below.", Kind::Bool),
    (Page::Network, "network", "dns", "Name servers (DNS)", "'auto' uses the ones the network offers; or list your own, like 1.1.1.1, 9.9.9.9.", Kind::Text),
    (Page::Network, "network", "time_servers", "Time servers", "Where the clock is set from, separated by commas.", Kind::Text),
    (Page::Remote, "firewall", "ping", "Answer ping", "Whether this computer answers when another one pings it.", Kind::Bool),
    (Page::Remote, "firewall", "allow", "Open ports", "Ports other computers may reach, like tcp/8080, udp/27015-27030 (server roles open their own).", Kind::Text),
    (Page::Remote, "startup", "sshd", "SSH", "Text sign-in from other computers.", Kind::Bool),
    (Page::Remote, "remote", "ssh_port", "SSH port", "The port SSH listens on.", Kind::Number { min: 1, max: 65535 }),
    (Page::Remote, "remote", "ssh_passwords", "SSH sign-in with a password", "Keys in ~/.ssh/authorized_keys always work; this allows passwords too.", Kind::Bool),
    (Page::Power, "power", "power_button", "Power button", "What pressing the power button does.", Kind::Choice(ACTIONS)),
    (Page::Power, "power", "lid", "Closing the lid (on battery)", "What closing a laptop's lid does while it runs on its battery (charger unplugged).", Kind::Choice(LID_ACTIONS)),
    (Page::Power, "power", "lid_on_ac", "Closing the lid (plugged in)", "What closing the lid does while the charger is plugged in: a laptop on its charger follows this one, not the battery one.", Kind::Choice(LID_ACTIONS)),
    (Page::Power, "power", "lid_docked", "Closing the lid (with a screen)", "What closing the lid does while another screen is connected (this one comes first, plugged in or not).", Kind::Choice(LID_ACTIONS)),
    (Page::Power, "power", "screen_off_after", "Screen off after (plugged in)", "Idle time before the screen turns off, like 10m ('never' to keep it on).", Kind::Text),
    (Page::Power, "power", "screen_off_after_on_battery", "Screen off after (on battery)", "The same on battery.", Kind::Text),
    (Page::Power, "power", "sleep_after", "Sleep after (plugged in)", "Idle time before the computer sleeps, like 30m ('never' to stay awake).", Kind::Text),
    (Page::Power, "power", "sleep_after_on_battery", "Sleep after (on battery)", "The same on battery.", Kind::Text),
    (Page::Power, "power", "low_battery", "Low battery warning", "A warning at this charge, like 10%.", Kind::Text),
    (Page::Power, "power", "critical_battery", "Critical battery", "At this charge the computer does what is chosen next, like 5%.", Kind::Text),
    (Page::Power, "power", "critical_action", "At critical battery", "What happens at the critical charge.", Kind::Choice(CRITICAL)),
    (Page::Power, "power", "profile", "Power mode (plugged in)", "The desktop's quick settings change it until it is changed here again.", Kind::Choice(PROFILES)),
    (Page::Power, "power", "profile_on_battery", "Power mode (on battery)", "The power mode on battery.", Kind::Choice(PROFILES)),
    (Page::Games, "gamemode", "game_weight", "Game's share of the processor", "While a game runs, its weight (others have 100).", Kind::Number { min: 1, max: 10000 }),
    (Page::Games, "gamemode", "system_weight", "Background services' share", "Their weight while a game runs (throttled, not stopped).", Kind::Number { min: 1, max: 10000 }),
    (Page::Games, "gamemode", "servers_weight", "Server roles' share", "Their weight while a game runs.", Kind::Number { min: 1, max: 10000 }),
    (Page::Games, "gamemode", "background_cores", "Cores kept for the background", "With six cores or more, everything else is kept to this many (0: anywhere).", Kind::Number { min: 0, max: 256 }),
    (Page::Games, "gamemode", "power_mode", "Power while a game runs", "Whether the power service runs flat out during a game.", Kind::Choice(GAME_POWER)),
    (Page::Games, "graphics", "nvidia", "NVIDIA driver", "NVIDIA's own driver (from the manufacturer drivers and firmware) for the NVIDIA cards it supports, or the open nouveau driver for all of them. From the next start.", Kind::Choice(NVIDIA)),
    (Page::Roles, "roles.desktop", "enabled", "Graphical desktop", "Off for a server without a screen: every console keeps text sign-in.", Kind::Bool),
    (Page::Roles, "roles.desktop", "console", "Desktop's console", "The console the desktop runs on.", Kind::Text),
    (Page::Roles, "startup", "web", "Web role", "Serves a folder's files as a web site (Caddy).", Kind::Bool),
    (Page::Roles, "roles.web", "folder", "Web site folder", "The site's files.", Kind::Text),
    (Page::Roles, "roles.web", "domain", "Web site domain", "With a domain pointing here, the site gets HTTPS by itself; empty for none.", Kind::Text),
    (Page::Roles, "roles.web", "port", "Web site port", "Without a domain, the port for plain HTTP.", Kind::Number { min: 1, max: 65535 }),
    (Page::Roles, "roles.web", "pages", "Web pages (Quill Server Pages)", "The site's .qsp pages run: pages written in Quill, as classic ASP.", Kind::Bool),
    (Page::Roles, "roles.web", "session_minutes", "Web pages' sessions (minutes)", "How long a visitor's session lasts after their last page.", Kind::Number { min: 1, max: 1440 }),
    (Page::Roles, "roles.web", "page_seconds", "Web page time limit (seconds)", "How long one page may run before it's stopped.", Kind::Number { min: 1, max: 3600 }),
    (Page::Roles, "startup", "files", "File sharing", "Shares folders with Windows and other computers on the home network (Samba).", Kind::Bool),
    (Page::Roles, "roles.files", "public", "Share the Public folder", "Read only, with everyone on the home network.", Kind::Bool),
    (Page::Roles, "roles.files", "workgroup", "Workgroup", "The Windows workgroup it shows in.", Kind::Text),
    (Page::Roles, "startup", "media", "Media server", "Streams the home's videos, music and photos to TVs, phones and other computers (Jellyfin; install it first).", Kind::Bool),
    (Page::Roles, "startup", "stephub", "StepHub", "The Step family's server: programs, data and dashboards for the people of a business, in their browsers (install it first).", Kind::Bool),
    (Page::Roles, "roles.stephub", "port", "StepHub port", "Its web address's port: http://NAME:8642.", Kind::Number { min: 1024, max: 65535 }),
    (Page::Roles, "roles.stephub", "https", "StepHub HTTPS", "Also serve HTTPS, with a certificate StepHub makes for itself (browsers warn until told to trust it).", Kind::Bool),
    (Page::Roles, "roles.stephub", "https_port", "StepHub HTTPS port", "The port for HTTPS.", Kind::Number { min: 1024, max: 65535 }),
    (Page::Roles, "startup", "freelancer", "Freelancer server", "The Freelancer remake's server, for the home network (install it first).", Kind::Bool),
    (Page::Roles, "roles.freelancer", "name", "Freelancer server name", "Its name in players' server lists.", Kind::Text),
    (Page::Roles, "roles.freelancer", "description", "Freelancer server description", "A line shown with it.", Kind::Text),
    (Page::Roles, "roles.freelancer", "port", "Freelancer server port", "The game's UDP port.", Kind::Number { min: 1024, max: 65535 }),
    (Page::Roles, "roles.freelancer", "pvp", "Player against player", "Whether players may fight each other.", Kind::Choice(PVP)),
    (Page::Roles, "roles.freelancer", "max_players", "Most players", "How many may play at once.", Kind::Number { min: 1, max: 1000 }),
    (Page::Updates, "updates", "url", "Where updates come from", "An https:// address (or file:/// for a copy on a drive); empty: Transom doesn't look.", Kind::Text),
    (Page::Updates, "updates", "check", "Look for updates", "While the computer is on, every day or week.", Kind::Choice(YESNO_CHECK)),
    (Page::Updates, "updates", "install", "Install updates", "Automatically: downloaded and installed in the background, then the tray offers Restart to finish updating (the old system comes back if the new one can't start). Or only say one is there.", Kind::Choice(INSTALL)),
    (Page::Updates, "updates", "metered", "Metered Wi-Fi networks", "Wi-Fi networks to download updates over only when asked (a phone's hotspot), comma separated; a phone's USB or Bluetooth tethering always counts.", Kind::Text),
    (Page::Security, "security", "check_programs", "Check Windows programs first", "Who signed a program, and whether it is known to be harmful, before it first runs; unsigned ones start in trial mode.", Kind::Bool),
    (Page::Security, "security", "signed_programs", "Signed programs", "Whether any validly signed program runs normally, or only trusted publishers' programs.", Kind::Choice(SIGNED)),
    (Page::Security, "security", "trusted_publishers", "Trusted publishers", "Names as the check shows them, or sha256:FINGERPRINT of a certificate, comma separated.", Kind::Text),
    (Page::Security, "security", "trial_network", "Network in trial mode", "Programs in trial mode may use the network (installers download).", Kind::Bool),
    (Page::Security, "security", "tripwire", "Ransomware tripwire", "A Windows program changing many of your files at once is paused, and you're asked.", Kind::Bool),
    (Page::Security, "security", "tripwire_files", "Tripwire: files", "How many existing files changed trips it.", Kind::Number { min: 5, max: 100000 }),
    (Page::Security, "security", "tripwire_seconds", "Tripwire: within", "In how long, like 20s.", Kind::Text),
    (Page::Security, "security", "backup_drive", "Backup drive", "Its filesystem's UUID, filled in when you choose a drive on this page.", Kind::Text),
    (Page::Security, "security", "backup_every", "Back up every", "How often File history copies while the drive is plugged in, like 1h.", Kind::Text),
    (Page::Security, "security", "backup_hourly_for", "Keep every version for", "Then one a day, like 1d.", Kind::Text),
    (Page::Security, "security", "backup_daily_for", "Keep daily versions for", "Then one a week, like 30d.", Kind::Text),
    (Page::Security, "security", "backup_warn_after", "Remind after", "A notice when no backup was made for this long, like 7d.", Kind::Text),
    (Page::Security, "security", "lists", "Download the lists", "Known harmful programs and dangerous sites; nothing about you is sent.", Kind::Choice(LISTS)),
    (Page::Security, "security", "lists_every", "Download them every", "Like 12h.", Kind::Text),
    (Page::Security, "security", "abuse_ch_key", "abuse.ch key", "A free Auth-Key from auth.abuse.ch, for the list of known harmful programs (none without it).", Kind::Text),
    (Page::Security, "security", "browser_lists", "Warn about dangerous sites", "Jalousie warns before a phishing or malware site.", Kind::Bool),
    (Page::System, "guest", "enabled", "Guest account", "A Guest tile on the sign-in screen: no password, installed programs only, its folder emptied at sign-out.", Kind::Bool),
    (Page::System, "accessibility", "sign_in_screen_reader", "Screen reader at the sign-in screen", "The screen reader (Orca) reads out the sign-in screen from the start; Windows+Ctrl+Enter turns it on there anyway.", Kind::Bool),
    (Page::System, "kiosk", "enabled", "Kiosk", "One program, signed in automatically and full screen (Ctrl+Alt+Del and an administrator's password leave it).", Kind::Bool),
    (Page::System, "kiosk", "account", "Kiosk: account", "The local account the kiosk signs in as (not an administrator).", Kind::Text),
    (Page::System, "kiosk", "app", "Kiosk: app", "The program, by its ID: its .desktop file's name without the ending, like transom-notepad, or for a Windows program bottle. and its folder's name in C:\\Programs. Or leave empty and give a web page.", Kind::Text),
    (Page::System, "kiosk", "url", "Kiosk: web page", "A web page the kiosk shows in Jalousie (https://...).", Kind::Text),
    (Page::System, "domain", "administrators", "Domain: administrators", "AD groups whose members are administrators on this computer (when it is in a domain).", Kind::Text),
    (Page::System, "domain", "standard", "Domain: standard accounts", "AD groups whose members are standard accounts; every other domain user is limited.", Kind::Text),
    (Page::System, "domain", "offline_sign_in", "Domain: offline sign-in", "Domain users who signed in here before can sign in while no domain controller answers.", Kind::Bool),
    (Page::System, "domain", "home_drive", "Domain: home drive", "The letter for a domain user's home folder share, or none.", Kind::Text),
    (Page::Security, "scripts", "mode", "Scripts (Quill)", "Who may run only scripts signed by a trusted key or in an approved folder; every run is then logged.", Kind::Choice(SCRIPT_MODES)),
    (Page::Security, "scripts", "trusted_keys", "Scripts: trusted keys", "The public keys (64 hex digits) whose signatures are trusted, comma separated (transom scripts keygen).", Kind::Text),
    (Page::Security, "scripts", "approved_folders", "Scripts: approved folders", "Folders whose scripts run unsigned (only administrators should be able to write there), comma separated.", Kind::Text),
    (Page::Security, "limited", "installed_programs_only", "Limited accounts: installed programs only", "Limited accounts run only programs installed for everyone; Terminal and the install app are hidden from them.", Kind::Bool),
    (Page::Security, "limited", "usb_storage", "Limited accounts: USB drives", "Removable drives (USB, SD cards, discs) for limited accounts: only allowed ones, or any.", Kind::Choice(USB)),
    (Page::Security, "limited", "allowed_drives", "Limited accounts: allowed drives", "Drives limited accounts may always use, comma separated (an administrator adds one from its prompt: Always allow).", Kind::Text),
];

/// Startup items that must stay on: without them Transom doesn't start
/// properly, so the Settings app doesn't offer them.
pub const ESSENTIAL: &[&str] = &["udevd", "udev-coldplug", "drives", "generate", "firewall", "dbus", "authd", "volumes", "console"];

/// Startup items that run before /config is there to read, so a change made
/// on this computer would do nothing: not offered either.
pub const TOO_EARLY: &[&str] = &["gpu-select", "usb-recover"];

/// Whether the Settings app leaves a startup item or service out.
fn not_offered(name: &str) -> bool {
    ESSENTIAL.contains(&name) || TOO_EARLY.contains(&name)
}

/// Every setting the Settings app shows for this configuration: the fixed
/// ones, the switchable startup items, each network interface's own
/// settings and each resource group's.
pub fn all(c: &Config) -> Vec<Setting> {
    let mut v: Vec<Setting> = FIXED.iter().map(|&(page, s, k, l, h, kind)| Setting { page, section: s.into(), key: k.into(), label: l.into(), help: h.into(), kind }).collect();
    let fixed_startup: Vec<&str> = FIXED.iter().filter(|f| f.1 == "startup").map(|f| f.2).collect();
    for item in &c.startup {
        if not_offered(&item.name) || fixed_startup.contains(&item.name.as_str()) || crate::BUILTINS.iter().any(|(b, _)| *b == item.name) {
            continue;
        }
        let help = c.service(&item.name).map(|s| s.description.clone()).unwrap_or_default();
        v.push(Setting { page: Page::Startup, section: "startup".into(), key: item.name.clone(), label: item.name.clone(), help, kind: Kind::Bool });
    }
    for i in &c.network.interfaces {
        v.extend(section_rows(Page::Network, &i.name));
    }
    for g in &c.gameservers {
        v.extend(section_rows(Page::Roles, &g.name));
    }
    // Every service but the game servers' (on Server roles) and those
    // Transom can't run without (changed only in system.ini), by name.
    let mut names: Vec<&str> = c.services.iter().map(|s| s.name.as_str()).filter(|n| !n.starts_with("gs-") && !not_offered(n)).collect();
    names.sort();
    for n in names {
        v.extend(section_rows(Page::Services, n));
    }
    for g in &c.groups {
        let sec = format!("groups.{}", g.name);
        v.push(Setting { page: Page::Games, section: sec.clone(), key: "cpu_weight".into(), label: format!("'{}' group: processor share", g.name), help: "Its weight when the processor is busy (100 is normal).".into(), kind: Kind::Number { min: 1, max: 10000 } });
        v.push(Setting { page: Page::Games, section: sec.clone(), key: "io_weight".into(), label: format!("'{}' group: disk share", g.name), help: "Its weight when the disk is busy (100 is normal).".into(), kind: Kind::Number { min: 1, max: 10000 } });
        v.push(Setting { page: Page::Games, section: sec.clone(), key: "memory_high".into(), label: format!("'{}' group: memory, soft limit", g.name), help: "Above it the group is slowed and its memory taken back first, like 2G (empty: none).".into(), kind: Kind::Text });
        v.push(Setting { page: Page::Games, section: sec, key: "memory_max".into(), label: format!("'{}' group: memory, hard limit", g.name), help: "It can never use more, like 3G (empty: none).".into(), kind: Kind::Text });
    }
    v
}

/// A setting's value in the configuration in use (built-in or changed),
/// and whether /config/system.ini changed it.
pub fn value(c: &Config, s: &Setting) -> (String, bool) {
    match c.doc.section(&s.section).and_then(|sec| sec.get(&s.key)) {
        Some(e) => (e.value.trim().to_string(), &*e.file == crate::OVERRIDES),
        None => (String::new(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULTS: &str = include_str!("../../../recipes/transom-init/files/usr/lib/transom/defaults/system.ini");

    #[test]
    fn every_setting_is_described() {
        let doc = transom_ini::Document::parse(DEFAULTS, "system.ini").unwrap();
        let c = Config::from_doc(doc.clone()).unwrap();
        let shown = all(&c);
        let described = |sec: &str, key: &str| shown.iter().any(|s| s.section.eq_ignore_ascii_case(sec) && s.key == key);
        for sec in doc.sections() {
            let n = sec.name.to_ascii_lowercase();
            if n.starts_with("services.") || n.starts_with("groups.") || n.starts_with("network.") || n == "drives" {
                continue;
            }
            for e in sec.entries() {
                if n == "startup" && (not_offered(&e.key) || crate::BUILTINS.iter().any(|(b, _)| *b == e.key)) {
                    continue;
                }
                assert!(described(&n, &e.key), "[{n}] {} isn't described for the Settings app", e.key);
            }
        }
        // Sections the defaults leave out, with what their parser accepts.
        for (sec, keys) in [("roles.files", &["public", "workgroup"][..]), ("roles.freelancer", &["name", "description", "port", "pvp", "max_players"][..])] {
            for k in keys {
                assert!(described(sec, k), "[{sec}] {k} isn't described");
            }
        }
        // Every resource group's settings.
        assert!(described("groups.servers", "cpu_weight"));
        // Every key a service, game server or interface may have.
        for k in crate::SERVICE_KEYS {
            assert!(SERVICE_FIELDS.iter().any(|f| f.0 == k), "[services.NAME] {k} isn't described");
            assert!(described("services.sshd", k), "sshd's {k} isn't shown");
        }
        for k in crate::GAMESERVER_KEYS {
            assert!(GAMESERVER_FIELDS.iter().any(|f| f.0 == k), "[gameservers.NAME] {k} isn't described");
        }
        for k in ["dhcp", "address", "gateway"] {
            assert!(INTERFACE_FIELDS.iter().any(|f| f.0 == k), "[network.NAME] {k} isn't described");
        }
    }

    #[test]
    fn choices_are_what_the_parser_takes() {
        // A choice the parser refused would be a dead end in the app.
        for &(_, sec, key, _, _, kind) in FIXED {
            if let Kind::Choice(list) = kind {
                for (v, _) in list {
                    let text = format!("[{sec}]\n{key} = {v}\n");
                    let mut doc = transom_ini::Document::parse(DEFAULTS, "system.ini").unwrap();
                    doc.layer(transom_ini::Document::parse(&text, "test.ini").unwrap());
                    assert!(Config::from_doc(doc).is_ok(), "[{sec}] {key} = {v} is refused");
                }
            }
        }
    }
}

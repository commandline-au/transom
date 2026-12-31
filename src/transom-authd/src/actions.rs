//! The changes authd carries out once a request is approved.

use crate::{FILES, load_accounts, log};
use std::ffi::CStr;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use transom_config::accounts::{self, Accounts, Role};
use transom_config::transom_ini::edit;
use transom_config::{Config, password, proto, term};

pub struct Context {
    pub request: u64,
    pub caller: String,
    pub caller_uid: u32,
    #[allow(dead_code)]
    pub caller_pid: i32,
    pub approver: String,
}

pub enum Action {
    Service { verb: String, name: String },
    Power(String),
    ConfigSet { section: String, key: String, value: String },
    ConfigUnset { section: String, key: String },
    /// Several settings at once (the Settings app's Apply): each (section,
    /// key, Some(value)) set or (section, key, None) back to built-in.
    ConfigMany(Vec<(String, String, Option<String>)>),
    AccountAdd { name: String, role: Role, full_name: String, password: String },
    AccountRemove(String),
    AccountRole { name: String, role: Role },
    AccountPassword { name: String, password: String },
    Shell { term: String, rows: u16, cols: u16 },
    /// `transom hardware-report` with the parts only root can read; the
    /// report goes back as a file descriptor (it is bigger than a message).
    HardwareReport { measure: bool, problem: bool },
    /// Task Manager's End task for a process the asker doesn't own.
    EndProcess(i32),
    /// Safely remove a drive (D:, E: ...).
    Eject(String),
    /// Opening a drive that waits (a removable Linux one).
    OpenDrive(String),
    /// Approves the internal disk a drive is on, for everyone (R13): never
    /// without an administrator, even at the computer.
    ApproveDrive(String),
    /// Withdraws a disk's approval, by its identity.
    ForgetDrive(String),
    DriveLetter { from: String, to: String },
    /// Joins an Active Directory domain (R13): its DNS name, and a domain
    /// administrator's name and password for the computer's account.
    DomainJoin { name: String, user: String, password: String },
    /// Leaves it; the domain administrator removes the computer's account.
    DomainLeave { user: String, password: String },
    /// Leaves the kiosk until the next start (R13): an administrator's.
    KioskExit,
    /// Pins the organisation's settings key from SYSVOL (managed mode),
    /// when it wasn't there at joining.
    ManagedPin,
    /// Fetches the organisation's settings now.
    ManagedSync,
    /// Allows a removable drive for limited accounts (R13): until it's
    /// unplugged, or always (on the allow-list in system.ini).
    AllowDrive { letter: String, always: bool },
    /// Unlocking a BitLocker drive (read-only) with its password or
    /// recovery key.
    UnlockDrive { letter: String, secret: String },
    /// Check a drive's file system (look only), or check and repair it.
    DriveCheck { letter: String, repair: bool },
    /// A program set up in the caller's profile, installed for everyone.
    BottleInstall { staging: String, id: String },
    BottleRemove(String),
    BottleSet { id: String, section: String, key: String, value: String },
    /// A USB drive erased and made File history's backup drive
    /// (docs/security.md): its UUID, encrypted or not, the passphrase.
    BackupSetup { uuid: String, encrypt: bool, passphrase: String },
    /// A program on the known-bad list allowed by its hash (docs/security.md).
    SecurityAllow { sha256: String, name: String },
    /// A Flatpak repository for everyone (`unsigned`: its signatures aren't
    /// checked, for a local test repository).
    FlatpakRemoteAdd { name: String, url: String, unsigned: bool },
    FlatpakInstall { remote: String, app: String },
    FlatpakRemove(String),
    FlatpakRefresh,
    FlatpakUpdate(Option<String>),
    /// The Freelancer server, from a folder made by the remake.
    FreelancerInstall(String),
    /// StepHub, from its unpacked Linux package.
    StepHubInstall(String),
    /// A line for a service's console (input = yes).
    ServiceSend { name: String, text: String },
    /// Start installed systems with or without the non-free firmware pack.
    Firmware(bool),
    /// Forget that the NVIDIA driver failed here (it is tried at the next start).
    NvidiaRetry,
    /// Queue Transom's Secure Boot keys for MokManager.
    SecureBootEnroll,
    /// A game server's files into its folder.
    GameServerInstall { name: String, folder: String },
    /// The Media role's Jellyfin: downloaded, or from a folder.
    MediaInstall(Option<String>),
    /// Transom from the live disc onto a disk (erasing it), with the new
    /// system's first settings (the installer's screens) or without.
    /// Install on a disk; `beside`: in its free space, keeping what is there.
    InstallDisk(String, Option<crate::install::Setup>, bool),
    /// An update, from a folder or a web address, into the spare slot.
    UpdateInstall(String),
    /// A printer for everyone (driverless), and whether it becomes the
    /// default; its description and location (from the printer, if found).
    PrinterAdd { name: String, uri: String, default: bool, info: String, location: String },
    PrinterRemove(String),
    PrinterDefault(String),
    /// Pause (true) or resume a printer.
    PrinterPause(String, bool),
    /// Cancel anyone's print job.
    PrinterCancel(String),
    /// A Wi-Fi network's settings for iwd (an enterprise network, or one
    /// added before it is in range; docs/network.md).
    WifiSave(transom_config::wifi::Profile),
    /// A VPN set up (R14): its section in system.ini and its secret file
    /// (a WireGuard configuration, an OpenVPN profile, a certificate).
    VpnAdd { name: String, kind: transom_config::vpn::Kind, server: String, user: String, protocol: String, remote_id: String, file: String },
    VpnRemove(String),
    /// A new recovery key (R15), shown once; the old one stops working.
    RecoveryKeyNew,
    /// Reset a password (R15): an account of the Transom installed on a
    /// disk here, from the live disc only.
    ResetPassword { name: String, password: String, passphrase: String },
    /// Start over (R15): everything on the data disk goes at the next
    /// start; the new first administrator's name, full name and password.
    StartOver { name: String, full_name: String, password: String },
}

fn name_arg(s: &str) -> Result<String, String> {
    let n = s.trim().to_ascii_lowercase();
    if !accounts::valid_name(&n) {
        return Err(format!("'{s}' is not a valid account name (a lower-case letter, then a-z, 0-9, '-' or '_')"));
    }
    Ok(n)
}

fn role_arg(s: &str) -> Result<Role, String> {
    Role::parse(s).ok_or_else(|| format!("'{s}' is not a role: use administrator, standard or limited"))
}

impl Action {
    pub fn parse(args: &[String]) -> Result<Action, String> {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(match a.as_slice() {
            ["service", verb @ ("start" | "stop" | "restart" | "try-restart"), name] => {
                let config = Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map_err(|e| e.to_string())?.config;
                let svc = config.service(name).ok_or_else(|| format!("there is no service '{name}' in the settings"))?;
                Action::Service { verb: verb.to_string(), name: svc.name.clone() }
            }
            ["power", what @ ("poweroff" | "reboot")] => Action::Power(what.to_string()),
            ["drive-eject", letter] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => Action::Eject(letter.to_ascii_uppercase()),
            ["drive-open", letter] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => Action::OpenDrive(letter.to_ascii_uppercase()),
            ["drive-approve", letter] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => Action::ApproveDrive(letter.to_ascii_uppercase()),
            ["domain-join", name, user, pw] => {
                let n = name.trim().to_ascii_lowercase();
                if !(n.contains('.') && n.split('.').all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))) {
                    return Err(format!("'{name}' isn't a domain's DNS name, like corp.example.com"));
                }
                if user.is_empty() || user.contains(['\n', '%']) || pw.is_empty() {
                    return Err("a domain administrator's name and password are needed".into());
                }
                Action::DomainJoin { name: n, user: user.to_string(), password: pw.to_string() }
            }
            ["vpn-add", name, kind, server, user, protocol, remote_id, file] => {
                if !transom_config::vpn::valid_name(name) {
                    return Err(format!("'{name}' isn't a VPN name: letters, digits, - and _, at most 15"));
                }
                let kind = transom_config::vpn::Kind::parse(kind).ok_or("the kind is wireguard, openvpn, ikev2 or openconnect")?;
                let bad = |s: &str| s.contains(['\n', '\r', '[', ']', '=']);
                if [server, user, protocol, remote_id].iter().any(|s| bad(s)) {
                    return Err("a VPN's server, name, kind and identity are one line each".into());
                }
                if matches!(kind, transom_config::vpn::Kind::WireGuard | transom_config::vpn::Kind::OpenVpn) && file.trim().is_empty() {
                    return Err(format!("a {} VPN needs its configuration file", kind.title()));
                }
                Action::VpnAdd { name: name.to_string(), kind, server: server.to_string(), user: user.to_string(), protocol: protocol.to_string(), remote_id: remote_id.to_string(), file: file.to_string() }
            }
            ["vpn-remove", name] if transom_config::vpn::valid_name(name) => Action::VpnRemove(name.to_string()),
            ["managed-pin"] => Action::ManagedPin,
            ["kiosk-exit"] => Action::KioskExit,
            ["managed-sync"] => Action::ManagedSync,
            ["domain-leave", user, pw] => {
                if user.is_empty() || user.contains(['\n', '%']) || pw.is_empty() {
                    return Err("a domain administrator's name and password are needed".into());
                }
                Action::DomainLeave { user: user.to_string(), password: pw.to_string() }
            }
            ["drive-allow", letter, how @ ("once" | "always")] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => Action::AllowDrive { letter: letter.to_ascii_uppercase(), always: *how == "always" },
            ["drive-letter", from, to] if [from, to].iter().all(|l| l.len() == 1 && l.chars().all(|c| c.is_ascii_alphabetic())) => Action::DriveLetter { from: from.to_ascii_uppercase(), to: to.to_ascii_uppercase() },
            ["drive-forget", id] if !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) => Action::ForgetDrive(id.to_string()),
            ["drive-unlock", letter, secret] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => {
                if secret.is_empty() || secret.len() > 256 || secret.chars().any(|c| c == '\n' || c == '\r') {
                    return Err("enter the drive's password or its recovery key".into());
                }
                Action::UnlockDrive { letter: letter.to_ascii_uppercase(), secret: secret.to_string() }
            }
            [verb @ ("drive-check" | "drive-repair"), letter] if letter.len() == 1 && letter.chars().all(|c| c.is_ascii_alphabetic()) => {
                Action::DriveCheck { letter: letter.to_ascii_uppercase(), repair: *verb == "drive-repair" }
            }
            // The name is checked before it's described: describing reads the
            // program's app.ini by it, before any password is asked.
            ["bottle-remove" | "bottle-set", id, ..] | ["bottle-install", _, id] if !transom_config::bottle::valid_id(id) => {
                return Err(format!("'{id}' can't be a program's folder name"));
            }
            ["backup-setup", uuid, how @ ("plain" | "encrypt"), pass] if !uuid.is_empty() && uuid.len() <= 64 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') => {
                if *how == "encrypt" && (pass.chars().count() < 8 || pass.len() > 512 || pass.contains(['\n', '\r'])) {
                    return Err("the backup drive's passphrase must be at least 8 characters".into());
                }
                Action::BackupSetup { uuid: uuid.to_string(), encrypt: *how == "encrypt", passphrase: if *how == "encrypt" { pass.to_string() } else { String::new() } }
            }
            ["security-allow", sha, name] if sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) && !name.is_empty() && name.len() <= 255 && !name.contains(['\n', '\r', '=']) => {
                Action::SecurityAllow { sha256: sha.to_ascii_lowercase(), name: name.to_string() }
            }
            ["bottle-install", staging, id] => Action::BottleInstall { staging: staging.to_string(), id: id.to_string() },
            ["bottle-remove", id] => Action::BottleRemove(id.to_string()),
            ["bottle-set", id, section, key, value] => Action::BottleSet { id: id.to_string(), section: section.to_string(), key: key.to_string(), value: value.to_string() },
            ["flatpak-remote-add", name, url, rest @ ..] => {
                let unsigned = rest == ["unsigned"];
                if !crate::flatpak::valid_remote(name) {
                    return Err(format!("'{name}' isn't a repository name (letters, digits, - and _)"));
                }
                if !crate::flatpak::valid_url(url, unsigned) {
                    return Err(format!("'{url}' isn't a repository address (https://...)"));
                }
                Action::FlatpakRemoteAdd { name: name.to_string(), url: url.to_string(), unsigned }
            }
            ["flatpak-install", remote, app] if crate::flatpak::valid_remote(remote) && crate::flatpak::valid_ref(app) => Action::FlatpakInstall { remote: remote.to_string(), app: app.to_string() },
            ["flatpak-remove", app] if crate::flatpak::valid_ref(app) => Action::FlatpakRemove(app.to_string()),
            ["flatpak-refresh"] => Action::FlatpakRefresh,
            ["flatpak-update"] => Action::FlatpakUpdate(None),
            ["flatpak-update", app] if crate::flatpak::valid_ref(app) => Action::FlatpakUpdate(Some(app.to_string())),
            ["gameserver-install", name, folder] if folder.starts_with('/') && !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') => {
                Action::GameServerInstall { name: name.to_string(), folder: folder.to_string() }
            }
            ["media-install"] => Action::MediaInstall(None),
            ["media-install", folder] if folder.starts_with('/') => Action::MediaInstall(Some(folder.to_string())),
            ["install-disk", disk] if crate::install::valid_disk(disk) => Action::InstallDisk(disk.to_string(), None, false),
            ["install-beside", disk] if crate::install::valid_disk(disk) => Action::InstallDisk(disk.to_string(), None, true),
            ["install-disk", disk, hostname, profile, name, full_name, pw, rest @ ..] if crate::install::valid_disk(disk) && rest.len() <= 5 => {
                password::check_new(pw)?;
                let passphrase = rest.first().copied().unwrap_or("");
                let timezone = rest.get(1).copied().unwrap_or("UTC");
                let keyboard = rest.get(2).copied().unwrap_or("us");
                if !passphrase.is_empty() && passphrase.chars().count() < 8 {
                    return Err("the encryption passphrase needs at least 8 characters".into());
                }
                let mut setup = crate::install::Setup::new(hostname, profile, &name_arg(name)?, full_name, pw, passphrase)?.region(timezone, keyboard)?;
                setup.nonfree = rest.get(3).copied() != Some("no");
                Action::InstallDisk(disk.to_string(), Some(setup), rest.get(4).copied() == Some("beside"))
            }
            ["install-disk", disk] => return Err(format!("'{disk}' isn't a disk (lsblk lists them: sda, nvme0n1, vda ...)")),
            ["secureboot-enroll"] => Action::SecureBootEnroll,
            ["firmware", "on"] => Action::Firmware(true),
            ["firmware", "off"] => Action::Firmware(false),
            ["nvidia-retry"] => Action::NvidiaRetry,
            ["update-install", source] if source.starts_with('/') || source.starts_with("https://") || source.starts_with("http://") => Action::UpdateInstall(source.to_string()),
            ["update-install", source] => return Err(format!("an update comes from a folder (a full path) or an http(s) address, not '{source}'")),
            ["freelancer-install", folder] if folder.starts_with('/') => Action::FreelancerInstall(folder.to_string()),
            ["stephub-install", folder] if folder.starts_with('/') => Action::StepHubInstall(folder.to_string()),
            ["service-send", name, text] => {
                let config = Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(transom_config::OVERRIDES))).map_err(|e| e.to_string())?.config;
                let svc = config.service(name).ok_or_else(|| format!("there is no service '{name}' in the settings"))?;
                if !svc.input {
                    return Err(format!("the service {} takes no console input", svc.name));
                }
                Action::ServiceSend { name: svc.name.clone(), text: text.replace(['\n', '\r'], " ") }
            }
            ["process-end", pid] => Action::EndProcess(pid.parse().map_err(|_| format!("'{pid}' is not a process number"))?),
            ["config-set", section, key, value] => Action::ConfigSet { section: section.to_string(), key: key.to_string(), value: value.to_string() },
            ["config-unset", section, key] => Action::ConfigUnset { section: section.to_string(), key: key.to_string() },
            ["config-many", rest @ ..] if !rest.is_empty() => {
                let mut v = Vec::new();
                let mut i = 0;
                while i < rest.len() {
                    match rest[i] {
                        "set" if i + 3 < rest.len() => {
                            v.push((rest[i + 1].to_string(), rest[i + 2].to_string(), Some(rest[i + 3].to_string())));
                            i += 4;
                        }
                        "unset" if i + 2 < rest.len() => {
                            v.push((rest[i + 1].to_string(), rest[i + 2].to_string(), None));
                            i += 3;
                        }
                        _ => return Err("config-many takes set SECTION KEY VALUE and unset SECTION KEY".into()),
                    }
                }
                Action::ConfigMany(v)
            }
            ["account-add", name, role, full_name, pw] => {
                password::check_new(pw)?;
                Action::AccountAdd { name: name_arg(name)?, role: role_arg(role)?, full_name: full_name.replace([':', '\n'], " "), password: pw.to_string() }
            }
            ["account-remove", name] => Action::AccountRemove(name_arg(name)?),
            ["account-role", name, role] => Action::AccountRole { name: name_arg(name)?, role: role_arg(role)? },
            ["account-password", name, pw] => {
                password::check_new(pw)?;
                Action::AccountPassword { name: name_arg(name)?, password: pw.to_string() }
            }
            ["printer-add", name, address, rest @ ..] if rest.len() <= 3 => {
                let name = crate::printers::name_arg(name)?;
                let uri = transom_config::printers::device_uri(address)?;
                let text = |i: usize| rest.get(i).map(|t| crate::printers::text_arg(t)).unwrap_or_default();
                Action::PrinterAdd { name, uri, default: rest.first() == Some(&"default"), info: text(1), location: text(2) }
            }
            ["printer-remove", name] => Action::PrinterRemove(crate::printers::name_arg(name)?),
            ["printer-default", name] => Action::PrinterDefault(crate::printers::name_arg(name)?),
            [verb @ ("printer-pause" | "printer-resume"), name] => Action::PrinterPause(crate::printers::name_arg(name)?, *verb == "printer-pause"),
            ["printer-cancel", job] => Action::PrinterCancel(crate::printers::job_arg(job)?),
            ["wifi-save", name, security, hidden, auto, identity, password, domain] => {
                let security = transom_config::wifi::Security::parse(security).ok_or_else(|| format!("'{security}' is not a kind of Wi-Fi network (open, psk, peap, ttls-pap, ttls-mschapv2)"))?;
                let flag = |v: &str| v == "yes";
                let p = transom_config::wifi::Profile {
                    name: name.to_string(),
                    security,
                    password: password.to_string(),
                    identity: identity.to_string(),
                    domain: domain.trim().to_string(),
                    hidden: flag(hidden),
                    autoconnect: flag(auto),
                };
                p.check()?;
                Action::WifiSave(p)
            }
            ["recovery-key-new"] => Action::RecoveryKeyNew,
            ["reset-password", name, pw, passphrase] => {
                password::check_new(pw)?;
                Action::ResetPassword { name: name_arg(name)?, password: pw.to_string(), passphrase: passphrase.to_string() }
            }
            ["start-over", name, full_name, pw] => {
                password::check_new(pw)?;
                Action::StartOver { name: name_arg(name)?, full_name: full_name.replace([':', '\n'], " "), password: pw.to_string() }
            }
            ["hardware-report"] => Action::HardwareReport { measure: false, problem: false },
            ["hardware-report", "--measure"] => Action::HardwareReport { measure: true, problem: false },
            ["problem-report"] => Action::HardwareReport { measure: false, problem: true },
            ["shell", term, rows, cols] => Action::Shell {
                term: term.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect(),
                rows: rows.parse().unwrap_or(24),
                cols: cols.parse().unwrap_or(80),
            },
            _ => return Err(format!("unknown request '{}'", a.first().copied().unwrap_or(""))),
        })
    }

    /// Ejecting, like switching off, needs no password at the computer.
    pub fn is_eject(&self) -> bool {
        matches!(self, Action::Eject(_) | Action::OpenDrive(_) | Action::UnlockDrive { .. })
    }

    /// Saving a Wi-Fi network needs no password at the computer either:
    /// joining one never did (iwd lets the network group in).
    pub fn is_wifi(&self) -> bool {
        matches!(self, Action::WifiSave(_))
    }

    pub fn is_power(&self) -> bool {
        matches!(self, Action::Power(_))
    }

    /// What the change is, in plain words, for the prompt and the log.
    /// Passwords never appear here.
    pub fn describe(&self) -> String {
        match self {
            Action::Service { verb, name } if verb == "try-restart" => format!("restart the service {name} if it is running"),
            Action::Service { verb, name } => format!("{verb} the service {name}"),
            Action::Power(w) if w == "poweroff" => "switch off the computer".into(),
            Action::Power(_) => "restart the computer".into(),
            Action::ConfigSet { section, key, value } => format!("set [{section}] {key} = {value} in {}", transom_config::OVERRIDES),
            Action::ConfigUnset { section, key } => format!("remove [{section}] {key} from {} (back to the built-in value)", transom_config::OVERRIDES),
            Action::ConfigMany(list) => format!(
                "change {} in {}: {}",
                if list.len() == 1 { "a setting".to_string() } else { format!("{} settings", list.len()) },
                transom_config::OVERRIDES,
                list.iter().map(|(s, k, v)| match v { Some(v) => format!("[{s}] {k} = {v}"), None => format!("[{s}] {k} back to built-in") }).collect::<Vec<_>>().join("; ")
            ),
            Action::AccountAdd { name, role, .. } => format!("add the {} account '{name}'", role.word()),
            Action::AccountRemove(name) => format!("remove the account '{name}' (its home folder is kept)"),
            Action::AccountRole { name, role: Role::Administrator } => format!("make '{name}' an administrator"),
            Action::AccountRole { name, role: Role::Limited } => format!("make '{name}' a limited account"),
            Action::AccountRole { name, .. } => format!("make '{name}' a standard account"),
            Action::AccountPassword { name, .. } => format!("set a new password for '{name}'"),
            Action::Shell { .. } => "open an administrator shell (root)".into(),
            Action::RecoveryKeyNew => "make a new recovery key (the old one stops working)".into(),
            Action::ResetPassword { name, .. } => format!("set a new password for '{name}' on the Transom installed on this computer's disk"),
            Action::StartOver { name, .. } => format!("START OVER: remove every account, everyone's files, the programs and settings at the next restart (the new first administrator: {name})"),
            Action::HardwareReport { problem: true, .. } => "make a problem report as root (adds the system's logs, disk health, kernel messages and missing firmware)".into(),
            Action::HardwareReport { .. } => "make a hardware report as root (adds disk health, kernel messages, missing firmware and power readings)".into(),
            Action::Eject(l) => format!("eject drive {l}:"),
            Action::OpenDrive(l) => format!("open drive {l}: (a removable drive with a Linux file system)"),
            Action::ApproveDrive(l) => format!("approve drive {l}: ({}) for everyone on this computer: a disk put in the computer since drive approval began", waiting_disk(l).unwrap_or_else(|| "a new disk".into())),
            Action::DriveLetter { from, to } => format!("make drive {from}:{} drive {to}: from now on (programs and shortcuts that use {from}: won't find it there)", mounted_value(from, "label").map_or(String::new(), |l| format!(" ({l})"))),
            Action::ForgetDrive(id) => format!("withdraw the approval of the disk {id}"),
            Action::DomainJoin { name, user, .. } => format!("join this computer to the domain {name} (as {user}); domain users can then sign in here"),
            Action::KioskExit => "leave the kiosk: its program closes and the sign-in screen shows, until the next start".to_string(),
            Action::VpnAdd { name, kind, .. } => format!("set up the VPN {name} ({}) for everyone on this computer", kind.title()),
            Action::VpnRemove(name) => format!("remove the VPN {name}"),
            Action::ManagedPin => "pin the organisation's settings key from the domain (managed mode): its settings then can't be changed here".to_string(),
            Action::ManagedSync => "fetch the organisation's settings from the domain now (managed mode)".to_string(),
            Action::DomainLeave { user, .. } => format!("take this computer out of its domain (as {user}); domain users can no longer sign in here"),
            Action::AllowDrive { letter, always: false } => format!("let limited accounts use drive {letter}: ({}) until it's unplugged", drive_words(letter)),
            Action::AllowDrive { letter, always: true } => format!("let limited accounts use drive {letter}: ({}) always: it goes on the allow-list", drive_words(letter)),
            Action::UnlockDrive { letter, .. } => format!("unlock the BitLocker drive {letter}: (read-only)"),
            Action::DriveCheck { letter, .. } if letter == "C" => "check and repair drive C: at the next restart (it is in use now)".to_string(),
            Action::DriveCheck { letter, repair: false } => format!("check drive {letter}: for errors (it is closed while it is checked)"),
            Action::DriveCheck { letter, repair: true } => format!("check and repair drive {letter}: (it is closed while it is repaired)"),
            Action::BottleInstall { staging, id } => crate::bottles::describe_install(staging, id),
            Action::BottleRemove(id) => crate::bottles::describe_remove(id),
            Action::BottleSet { id, section, key, value } => crate::bottles::describe_set(id, section, key, value),
            Action::BackupSetup { uuid, encrypt, .. } => {
                let d = transom_config::drives::list().into_iter().find(|d| d.uuid == *uuid);
                let what = d.map_or(format!("the drive {uuid}"), |d| format!("the drive {}:{}", d.letter, if d.label.is_empty() { String::new() } else { format!(" ({})", d.label) }));
                format!("ERASE everything on {what} and make it the backup drive for File history{}", if *encrypt { ", encrypted" } else { "" })
            }
            Action::SecurityAllow { sha256, name } => format!("allow the program '{name}' (SHA-256 {}...) to run although it is on the list of known harmful programs", &sha256[..16]),
            Action::FlatpakRemoteAdd { name, url, unsigned: false } => format!("add the Flatpak repository '{name}' ({url}) for everyone"),
            Action::FlatpakRemoteAdd { name, url, unsigned: true } => format!("add the Flatpak repository '{name}' ({url}) for everyone, WITHOUT checking its signatures"),
            Action::FlatpakInstall { remote, app } => format!("install the Flatpak app {app} from '{remote}' for everyone"),
            Action::FlatpakRemove(app) => format!("remove the Flatpak app {app} (installed for everyone)"),
            Action::FlatpakRefresh => "fetch the list of apps from the Flatpak repositories".into(),
            Action::FlatpakUpdate(None) => "update the Flatpak apps installed for everyone".into(),
            Action::FlatpakUpdate(Some(app)) => format!("update the Flatpak app {app} (installed for everyone)"),
            Action::FreelancerInstall(folder) => crate::roles::describe_install(folder),
            Action::StepHubInstall(folder) => crate::roles::describe_stephub(folder),
            Action::InstallDisk(disk, setup, beside) => crate::install::describe_install(disk, setup.as_ref(), *beside),
            Action::MediaInstall(from) => crate::roles::describe_media(from.as_deref()),
            Action::GameServerInstall { name, folder } => crate::roles::describe_gameserver(name, folder),
            Action::Firmware(on) => crate::install::describe_firmware(*on),
            Action::NvidiaRetry => "try the NVIDIA driver again at the next start (it failed here before)".into(),
            Action::SecureBootEnroll => crate::secureboot::describe(),
            Action::UpdateInstall(source) => crate::install::describe_update(source),
            Action::ServiceSend { name, text } => crate::roles::describe_send(name, text),
            Action::PrinterAdd { name, uri, default, .. } => crate::printers::describe_add(name, uri, *default),
            Action::PrinterRemove(name) => format!("remove the printer {name} (for everyone)"),
            Action::PrinterDefault(name) => format!("make {name} the default printer (for everyone)"),
            Action::PrinterPause(name, true) => format!("pause the printer {name} (jobs wait)"),
            Action::PrinterPause(name, false) => format!("resume the printer {name}"),
            Action::PrinterCancel(job) => format!("cancel the print job {job} (whoever sent it)"),
            Action::WifiSave(p) => format!("save the Wi-Fi network '{}' ({}{})", p.name, p.security.describe(), if p.hidden { ", hidden" } else { "" }),
            Action::EndProcess(pid) => match transom_config::procs::read(*pid) {
                Some(p) => format!("end process {pid} ({}, run by {})", p.comm, transom_config::user_name(p.uid)),
                None => format!("end process {pid}"),
            },
        }
    }

    pub fn run(&self, ctx: &Context, conn: &UnixStream) -> Result<String, String> {
        match self {
            Action::Service { verb, name } => init_request(&format!("{verb} {name}")),
            Action::Power(w) => init_request(w),
            Action::ConfigSet { section, key, value } => edit_settings(|t| edit::set(t, section, key, value)),
            Action::ConfigUnset { section, key } => edit_settings(|t| edit::unset(t, section, key)),
            Action::ConfigMany(list) => edit_settings(|t| {
                let mut text = t.to_string();
                for (s, k, v) in list {
                    text = match v {
                        Some(v) => edit::set(&text, s, k, v)?,
                        None => edit::unset(&text, s, k)?,
                    };
                }
                Ok(text)
            }),
            Action::AccountAdd { name, role, full_name, password } => add_account(name, *role, full_name, password),
            Action::AccountRemove(name) => remove_account(ctx, name),
            Action::AccountRole { name, role } => change_role(ctx, name, *role),
            Action::AccountPassword { name, password } => {
                let acc = load_accounts()?;
                if !acc.users.iter().any(|a| &a.name == name && a.role != Role::Live) {
                    return Err(format!("there is no user account '{name}'"));
                }
                set_password(name, password).map(|()| format!("new password set for {name}"))
            }
            Action::Shell { term, rows, cols } => admin_shell(ctx, conn, term, *rows, *cols),
            Action::HardwareReport { measure, problem } => hardware_report(conn, *measure, *problem),
            Action::ResetPassword { name, password, passphrase } => {
                // Only from the live disc: an installed system changes its
                // own passwords in Settings.
                if !load_accounts()?.live {
                    return Err("Reset a password works from the Transom USB stick (the live session); here, Settings, Accounts sets passwords".into());
                }
                crate::install::reset_password(name, password, passphrase)
            }
            Action::RecoveryKeyNew => {
                let key = crate::recovery::generate()?;
                crate::recovery::store(&key)?;
                log(&format!("a new recovery key was made (approved by {})", ctx.approver));
                Ok(format!("Recovery key: {key}"))
            }
            Action::StartOver { name, full_name, password } => {
                let msg = crate::recovery::stage_start_over(name, full_name, password)?;
                // After the answer has gone back, so Settings can say so.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    let _ = init_request("reboot");
                });
                Ok(msg)
            }
            Action::EndProcess(pid) => end_process(*pid),
            Action::Eject(l) => eject(l),
            Action::OpenDrive(l) => volumes_request("open", l),
            Action::ApproveDrive(l) => volumes_request("approve", l),
            Action::ForgetDrive(id) => volumes_request("forget", id),
            Action::DriveLetter { from, to } => volumes_request("letter", &format!("{from} {to}")),
            Action::DomainJoin { name, user, password } => domain_join(name, user, password),
            Action::DomainLeave { user, password } => domain_leave(user, password),
            Action::ManagedPin => managed_pin(),
            Action::KioskExit => {
                let _ = fs::write("/run/transom/kiosk-off", "");
                let k = transom_config::kiosk();
                let uid = k.account.as_deref().and_then(|n| load_accounts().ok()?.find(n).map(|a| a.uid));
                let ended = uid.map(end_processes).unwrap_or(0);
                crate::log(&format!("kiosk left; {ended} of its processes ended"));
                Ok("The kiosk is left until the computer restarts.".into())
            }
            Action::ManagedSync => run_tool("/usr/bin/transom", &["managed", "sync"]),
            Action::VpnAdd { name, kind, server, user, protocol, remote_id, file } => {
                let v = transom_config::vpn::Vpn { name: name.clone(), kind: *kind, server: None, user: None, protocol: None, remote_id: None, sign_in: false };
                if !file.trim().is_empty() {
                    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
                    let _ = fs::DirBuilder::new().mode(0o700).recursive(true).create(transom_config::vpn::DIR);
                    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(v.file()).map_err(|e| format!("{}: {e}", v.file().display()))?;
                    std::io::Write::write_all(&mut f, file.as_bytes()).map_err(|e| e.to_string())?;
                }
                let sec = format!("vpn.{name}");
                edit_settings(|t| {
                    let mut t = transom_config::transom_ini::edit::remove_section(t, &sec).unwrap_or_else(|_| t.to_string());
                    t = transom_config::transom_ini::edit::set(&t, &sec, "type", kind.name())?;
                    for (k, val) in [("server", server), ("user", user), ("protocol", protocol), ("remote_id", remote_id)] {
                        if !val.trim().is_empty() {
                            t = transom_config::transom_ini::edit::set(&t, &sec, k, val.trim())?;
                        }
                    }
                    // The profile is for root only, so this is noted for the
                    // programs that ask.
                    if *kind == transom_config::vpn::Kind::OpenVpn && transom_config::vpn::profile_asks(file) {
                        t = transom_config::transom_ini::edit::set(&t, &sec, "sign_in", "yes")?;
                    }
                    Ok(t)
                })
                .map(|_| format!("The VPN {name} is set up: connect it from quick settings or Settings, Network, VPN (transom vpn connect {name})."))
            }
            Action::VpnRemove(name) => {
                let _ = crate::vpn::disconnect(name);
                let sec = format!("vpn.{name}");
                let r = edit_settings(|t| transom_config::transom_ini::edit::remove_section(t, &sec));
                for ext in ["conf", "ovpn", "ca.pem", "cert.pem"] {
                    let _ = fs::remove_file(format!("{}/{name}.{ext}", transom_config::vpn::DIR));
                }
                r.map(|_| format!("The VPN {name} is removed."))
            }
            Action::AllowDrive { letter, always: false } => volumes_request("allow", &format!("{letter} once")),
            Action::AllowDrive { letter, always: true } => {
                let id = mounted_value(letter, "drive_id").ok_or_else(|| format!("drive {letter}: isn't a removable drive in use"))?;
                edit_settings(|t| {
                    let doc = transom_config::transom_ini::Document::parse(t, transom_config::OVERRIDES).map_err(|e| e.to_string())?;
                    let mut list = doc.get("limited", "allowed_drives").map(|e| e.as_list()).unwrap_or_default();
                    if !list.iter().any(|x| x.eq_ignore_ascii_case(&id)) {
                        list.push(id.clone());
                    }
                    edit::set(t, "limited", "allowed_drives", &list.join(", "))
                })?;
                volumes_request("allow", &format!("{letter} always"))
            }
            Action::UnlockDrive { letter, secret } => volumes_request("unlock", &format!("{letter}\n{secret}")),
            Action::DriveCheck { letter, repair } => drive_check(letter, *repair),
            Action::BottleInstall { staging, id } => crate::bottles::install(&ctx.caller, ctx.caller_uid, staging, id),
            Action::BottleRemove(id) => crate::bottles::remove(&ctx.caller, id),
            Action::FlatpakRemoteAdd { name, url, unsigned } => crate::flatpak::remote_add(name, url, *unsigned),
            Action::FlatpakInstall { remote, app } => crate::flatpak::install(remote, app),
            Action::FlatpakRemove(app) => crate::flatpak::remove(app),
            Action::FlatpakRefresh => crate::flatpak::refresh(),
            Action::FlatpakUpdate(app) => crate::flatpak::update(app.as_deref()),
            Action::FreelancerInstall(folder) => crate::roles::install_freelancer(folder),
            Action::StepHubInstall(folder) => crate::roles::install_stephub(folder),
            Action::InstallDisk(disk, setup, beside) => crate::install::install(disk, setup.as_ref(), *beside),
            Action::MediaInstall(from) => crate::roles::install_media(from.as_deref()),
            Action::GameServerInstall { name, folder } => crate::roles::install_gameserver(name, folder),
            Action::Firmware(on) => crate::install::set_firmware(*on),
            Action::NvidiaRetry => transom_config::nvidia::retry(),
            Action::SecureBootEnroll => crate::secureboot::enroll(),
            Action::UpdateInstall(source) => crate::install::update(source),
            Action::ServiceSend { name, text } => crate::roles::send(name, text),
            Action::BottleSet { id, section, key, value } => crate::bottles::set(&ctx.caller, id, section, key, value),
            Action::SecurityAllow { sha256, name } => security_allow(&ctx.caller, sha256, name),
            Action::BackupSetup { uuid, encrypt, passphrase } => backup_setup(&ctx.caller, uuid, *encrypt, passphrase),
            Action::PrinterAdd { name, uri, default, info, location } => crate::printers::add(name, uri, *default, info, location),
            Action::PrinterRemove(name) => crate::printers::remove(name),
            Action::PrinterDefault(name) => crate::printers::set_default(name),
            Action::PrinterPause(name, pause) => crate::printers::pause(name, *pause),
            Action::PrinterCancel(job) => crate::printers::cancel(job),
            Action::WifiSave(p) => wifi_save(p),
        }
    }
}

/// Ends a process: asked to stop, then stopped after three seconds if it
/// hasn't. Process 1 and kernel threads are refused.
fn end_process(pid: i32) -> Result<String, String> {
    let p = transom_config::procs::read(pid).ok_or_else(|| format!("there is no process {pid}"))?;
    if pid <= 1 || p.kthread {
        return Err(format!("process {pid} is part of the system itself and can't be ended"));
    }
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if transom_config::procs::read(pid).is_none() {
            return Ok(format!("process {pid} ({}) ended", p.comm));
        }
    }
    unsafe { libc::kill(pid, libc::SIGKILL) };
    Ok(format!("process {pid} ({}) was stopped", p.comm))
}

/// A request to transom-volumes; its answer's text.
fn volumes(line: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    let mut s = UnixStream::connect("/run/transom/volumes.sock").map_err(|e| format!("the drive service (transom-volumes) isn't running: {e}"))?;
    s.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| e.to_string())?;
    match reply.trim_end().split_once('\t') {
        Some(("ok", t)) => Ok(t.to_string()),
        Some((_, e)) => Err(e.to_string()),
        None => Err("no answer from the drive service".into()),
    }
}

/// Checks a drive's file system, or checks and repairs it, as Windows'
/// chkdsk does: the drive is let go of (transom-volumes), its file system's
/// checker runs (ntfsck, fsck.exfat, fsck.fat, e2fsck), and it is mounted
/// again. An NTFS volume Windows left half-closed (its journal not
/// replayed) is still for Windows' chkdsk: ntfsck says so.
fn drive_check(letter: &str, repair: bool) -> Result<String, String> {
    if letter == "C" {
        return check_c_at_restart();
    }
    let answer = volumes(&format!("release {letter}"))?;
    let (dev, fs) = answer.split_once('\t').ok_or("the drive service answered oddly")?;
    let (prog, args): (&str, Vec<&str>) = match (fs, repair) {
        ("ntfs" | "ntfs3", false) => ("/usr/bin/ntfsck", vec!["-n"]),
        ("ntfs" | "ntfs3", true) => ("/usr/bin/ntfsck", vec!["-y"]),
        ("exfat", false) => ("/usr/bin/fsck.exfat", vec!["-n"]),
        ("exfat", true) => ("/usr/bin/fsck.exfat", vec!["-y"]),
        ("vfat", false) => ("/usr/bin/fsck.fat", vec!["-n"]),
        ("vfat", true) => ("/usr/bin/fsck.fat", vec!["-a", "-w"]),
        ("ext2" | "ext3" | "ext4", false) => ("/usr/bin/e2fsck", vec!["-f", "-n"]),
        ("ext2" | "ext3" | "ext4", true) => ("/usr/bin/e2fsck", vec!["-f", "-y"]),
        _ => {
            let _ = volumes(&format!("restore {dev}"));
            return Err(format!("{letter}: is {fs}, which Transom can't check"));
        }
    };
    let out = std::process::Command::new(prog).args(&args).arg(dev).output();
    let restored = volumes(&format!("restore {dev}"));
    let out = out.map_err(|e| format!("{prog}: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(30)..].join("\n");
    // The checkers' exit codes (fsck's): 0 clean, 1 errors fixed, 4 errors left.
    let code = out.status.code().unwrap_or(8);
    let summary = match (code, repair) {
        (0, false) => format!("{letter}: no problems found."),
        (0, true) => format!("{letter}: checked and marked clean; no problems left."),
        (1, true) | (2, true) | (3, true) => format!("{letter}: problems were found and repaired."),
        (_, false) => format!("{letter}: problems found. Repair them with Check and repair (or: transom admin drive repair {letter})."),
        (_, true) => format!("{letter}: problems remain that couldn't be repaired here (status {code}); Windows' chkdsk may do better on an NTFS drive."),
    };
    if let Err(e) = restored {
        return Ok(format!("{summary}\n{tail}\n(mounting it again failed: {e})"));
    }
    Ok(format!("{summary}\n{tail}"))
}

/// C: (the data disk) is always in use, so it is checked at the next start,
/// before it is mounted (transom-init's check_data), as Windows checks its
/// system drive: a file at the top of the disk asks for that check to be a
/// full one. (Marking the disk itself, tune2fs's force_fsck, doesn't last on
/// a mounted disk: the kernel writes it clean again when it is closed.)
/// The data disk's "check me in full at the next start" file
/// (transom-init's CHECK_AT_START names the same one).
const CHECK_AT_START: &str = "/data/check-at-start";

fn check_c_at_restart() -> Result<String, String> {
    let mountinfo = fs::read_to_string("/proc/self/mountinfo").map_err(|e| e.to_string())?;
    let (dev, fs) = mountinfo
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let dash = f.iter().position(|x| *x == "-")?;
            (f.get(4) == Some(&"/data")).then(|| (f.get(dash + 2).copied().unwrap_or("").to_string(), f.get(dash + 1).copied().unwrap_or("").to_string()))
        })
        .ok_or("C:'s data disk isn't mounted (a live disc keeps C: in memory: there is nothing to check)")?;
    if !matches!(fs.as_str(), "ext2" | "ext3" | "ext4") {
        return Err(format!("C: is {fs}, which Transom can't check at start"));
    }
    let _ = dev;
    fs::write(CHECK_AT_START, "Asked for with Check and repair: transom-init checks this disk in full at the next start, then deletes this file.\n").map_err(|e| format!("C: couldn't be marked for checking: {e}"))?;
    Ok("C: will be checked and repaired at the next restart, before it is opened (a few minutes on a large drive, with a progress bar). Restart when it suits you.".into())
}

/// Asks transom-volumes to let go of a drive.
pub(crate) fn eject(letter: &str) -> Result<String, String> {
    volumes_request("eject", letter)
}

/// One request to transom-volumes (`eject D`, `open E`): its answer.
/// Writes /run/transom/generated again from system.ini (Samba's and
/// Kerberos' settings after a domain change).
fn regenerate() -> Result<(), String> {
    let out = std::process::Command::new("/usr/bin/transom").arg("generate").output().map_err(|e| format!("transom generate: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("transom generate: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

/// Joins the domain (R13): its NetBIOS name asked of a domain controller,
/// [domain] written and Samba's settings generated, the computer's account
/// made by `net ads join`, then winbind started (and at every start). Any
/// failure puts the settings back.
fn domain_join(name: &str, user: &str, password: &str) -> Result<String, String> {
    if transom_config::domain().joined() {
        return Err("this computer is already in a domain: leave it first (transom admin domain leave)".into());
    }
    let workgroup = crate::domain::workgroup_of(name)?;
    edit_settings(|t| {
        let t = edit::set(t, "domain", "name", name)?;
        edit::set(&t, "domain", "workgroup", &workgroup)
    })?;
    let undo = || {
        let _ = edit_settings(|t| {
            let t = edit::unset(t, "domain", "name")?;
            edit::unset(&t, "domain", "workgroup")
        });
        let _ = regenerate();
    };
    if let Err(e) = regenerate() {
        undo();
        return Err(e);
    }
    for d in ["", "/private", "/state", "/cache"] {
        let p = format!("{}{d}", transom_config::DOMAIN_DIR);
        let _ = fs::create_dir_all(&p);
        let _ = fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    }
    match crate::domain::join(user, password) {
        Ok(out) => crate::log(&format!("domain {name} ({workgroup}) joined: {}", out.lines().last().unwrap_or(""))),
        Err(e) => {
            undo();
            return Err(format!("couldn't join {name}: {e}"));
        }
    }
    edit_settings(|t| edit::set(t, "startup", "winbind", "yes"))?;
    init_request("start winbind")?;
    // Managed mode, if the domain publishes a Transom settings key.
    let managed = match managed_pin() {
        Ok(m) => format!(" {m}"),
        Err(e) => format!(" Not managed: {e}."),
    };
    Ok(format!("This computer is in the domain {name} ({workgroup}). Domain users can sign in: at the sign-in screen, Other user. Members of Domain Admins are administrators here; set [domain] administrators and standard for other groups (everyone else is limited).{managed}"))
}

/// Pins the organisation's settings key (managed mode, R13): its public
/// key, fetched from the domain's SYSVOL with the computer's own account
/// (transom/key.pub), is kept in /config/managed/keys; managed mode then
/// starts (and at every start).
fn managed_pin() -> Result<String, String> {
    let out = std::process::Command::new("/usr/bin/transom").args(["managed", "fetch-key"]).output().map_err(|e| format!("transom: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().trim_start_matches("transom: ").to_string());
    }
    edit_settings(|t| edit::set(t, "startup", "managed", "yes"))?;
    let _ = init_request("start managed");
    crate::log(&format!("managed mode: {text}"));
    Ok(format!("Managed by the domain: its settings key {text} is pinned; its settings apply and can't be changed here."))
}

/// Leaves the domain (R13): `net ads leave` with a domain administrator's
/// password, then winbind stopped, [domain]'s name and workgroup removed
/// and the computer's secrets deleted.
fn domain_leave(user: &str, password: &str) -> Result<String, String> {
    let d = transom_config::domain();
    let Some(name) = d.name.clone().filter(|_| d.joined()) else { return Err("this computer isn't in a domain".into()) };
    crate::domain::leave(user, password).map_err(|e| format!("couldn't leave {name}: {e}"))?;
    let _ = init_request("stop winbind");
    // Not managed any more: the organisation's settings and key go.
    let _ = init_request("stop managed");
    let _ = fs::remove_file(transom_config::MANAGED);
    let _ = fs::remove_dir_all(transom_config::MANAGED_KEYS);
    let _ = edit_settings(|t| edit::set(t, "startup", "managed", "no"));
    edit_settings(|t| {
        let t = edit::unset(t, "domain", "name")?;
        let t = edit::unset(&t, "domain", "workgroup")?;
        edit::set(&t, "startup", "winbind", "no")
    })?;
    regenerate()?;
    let _ = fs::remove_dir_all(transom_config::DOMAIN_DIR);
    crate::log(&format!("domain {name} left"));
    Ok(format!("This computer has left the domain {name}. Domain users' folders in C:\\Users are kept."))
}

/// What the disk a drive waiting for approval is (its model and size), as
/// transom-volumes lists it.
fn waiting_disk(letter: &str) -> Option<String> {
    mounted_value(letter, "disk")
}

/// A network drive request to transom-volumes (R13): its answer's text.
pub fn net_request(req: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    let mut s = UnixStream::connect("/run/transom/volumes.sock").map_err(|e| format!("the drive service (transom-volumes) isn't running: {e}"))?;
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
    match line.trim_end().split_once('\t') {
        Some(("ok", t)) => Ok(t.to_string()),
        Some((_, e)) => Err(e.to_string()),
        None => Err("no answer from the drive service".into()),
    }
}

/// One value of a drive in transom-volumes' list (/run/transom/drives.ini).
fn mounted_value(letter: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(transom_config::drives::MOUNTED).ok()?;
    let doc = transom_config::transom_ini::Document::parse(&text, transom_config::drives::MOUNTED).ok()?;
    doc.section(letter)?.value(key).map(|d| d.trim().to_string()).filter(|d| !d.is_empty())
}

/// A removable drive for the prompt: its name, or "a USB drive".
fn drive_words(letter: &str) -> String {
    mounted_value(letter, "label").map_or("a USB drive".into(), |l| format!("the USB drive {l}"))
}

fn volumes_request(verb: &str, letter: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    let mut s = UnixStream::connect("/run/transom/volumes.sock").map_err(|e| format!("the drive service (transom-volumes) isn't running: {e}"))?;
    s.write_all(format!("{verb} {letter}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).map_err(|e| e.to_string())?;
    match line.trim_end().split_once('\t') {
        Some(("ok", t)) => Ok(t.to_string()),
        Some((_, e)) => Err(e.to_string()),
        None => Err("no answer from the drive service".into()),
    }
}

/// Forwards a request to transom-init's control socket.
fn init_request(req: &str) -> Result<String, String> {
    let mut s = UnixStream::connect(transom_config::CONTROL_SOCKET).map_err(|e| format!("cannot reach transom-init: {e}"))?;
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut reply = String::new();
    s.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    let (first, rest) = reply.split_once('\n').unwrap_or((&reply, ""));
    match first.strip_prefix("error: ") {
        Some(e) => Err(e.to_string()),
        None => Ok(rest.trim_end().to_string()),
    }
}

/// Replaces a file atomically, with the given permissions.
/// A file written whole or not at all, with its mode from the start.
pub fn write_file(path: &str, text: &str, mode: u32) -> Result<(), String> {
    write_atomic(path, text, mode)
}

fn write_atomic(path: &str, text: &str, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::io::Write;
    let tmp = format!("{path}.new");
    // Made with its final permissions: written first and changed after, the
    // password file was readable by everyone for a moment (umask 022).
    let _ = fs::remove_file(&tmp);
    let mut f = std::os::unix::fs::OpenOptionsExt::mode(fs::OpenOptions::new().write(true).create_new(true), mode).custom_flags(libc::O_NOFOLLOW).open(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
    f.write_all(text.as_bytes()).map_err(|e| format!("{tmp}: {e}"))?;
    f.sync_all().map_err(|e| format!("{tmp}: {e}"))?;
    drop(f);
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| format!("{path}: {e}"))
}

/// Writes a Wi-Fi network's file into iwd's folder, which iwd watches: it
/// knows the network at once (and joins it by itself when it is in range
/// and set to connect automatically). Only root may read it.
fn wifi_save(p: &transom_config::wifi::Profile) -> Result<String, String> {
    use std::os::unix::fs::DirBuilderExt;
    let (file, text) = p.file()?;
    if !Path::new(transom_config::wifi::DIR).is_dir() {
        fs::DirBuilder::new().mode(0o700).create(transom_config::wifi::DIR).map_err(|e| format!("{}: {e}", transom_config::wifi::DIR))?;
    }
    write_atomic(&format!("{}/{file}", transom_config::wifi::DIR), &text, 0o600)?;
    log(&format!("Wi-Fi: saved {file}"));
    Ok(format!("The Wi-Fi network '{}' is saved.", p.name))
}

fn persistence_note() -> &'static str {
    let data = fs::read_to_string("/proc/self/mountinfo").map(|t| t.lines().any(|l| l.split(' ').nth(4) == Some("/data"))).unwrap_or(false);
    if data { "" } else { " There is no data disk, so this lasts only until the computer is switched off." }
}

fn edit_settings(change: impl Fn(&str) -> Result<String, String>) -> Result<String, String> {
    let _lock = FILES.lock().unwrap();
    let path = transom_config::OVERRIDES;
    let old = fs::read_to_string(path).unwrap_or_default();
    let new = change(&old)?;
    // Managed mode (R13): what the organisation's settings set isn't
    // changed here.
    let managed = transom_config::managed_settings();
    if !managed.is_empty() {
        let (o, n) = (transom_config::transom_ini::Document::parse(&old, path), transom_config::transom_ini::Document::parse(&new, path));
        if let (Ok(o), Ok(n)) = (o, n) {
            if let Some((s, k)) = managed.iter().find(|(s, k)| o.value(s, k) != n.value(s, k)) {
                return Err(format!("[{s}] {k} is set by your organisation (managed mode) and can't be changed on this computer"));
            }
        }
    }
    // Check the result exactly as transom-init will read it.
    let tmp = format!("{path}.check");
    fs::write(&tmp, &new).map_err(|e| format!("{tmp}: {e}"))?;
    let loaded = Config::load(Path::new(transom_config::DEFAULTS), Some(Path::new(&tmp)));
    let _ = fs::remove_file(&tmp);
    match loaded {
        Ok(l) if l.warnings.is_empty() => {}
        Ok(l) => return Err(format!("not saved, because the result would be wrong: {}", l.warnings[0].message)),
        Err(e) => return Err(e.to_string()),
    }
    write_atomic(path, &new, 0o644)?;
    // The power service reads [power] again when something wakes it.
    if let Ok(mut s) = UnixStream::connect(transom_config::power::SOCKET) {
        let _ = s.write_all(b"status\n");
    }
    // The allow-list for limited accounts ([limited]) takes effect at once.
    let _ = volumes_request("reload", "-");
    // So does the Guest account ([guest]): the account files again.
    if let Ok(acc) = load_accounts() {
        if let Ok(pw) = accounts::load_passwords(Path::new(accounts::PASSWORDS)) {
            let _ = accounts::write_etc(Path::new(accounts::ETC), &acc, &pw);
        }
    }
    Ok(format!("Saved to {path}. Most settings take effect at the next start.{}", persistence_note()))
}

/// Writes the account and password files after checking them, then
/// regenerates /etc/passwd, group and shadow.
fn save_accounts(acc_text: &str, pw_text: &str) -> Result<(), String> {
    let check = format!("{}.check", accounts::ACCOUNTS);
    fs::write(&check, acc_text).map_err(|e| format!("{check}: {e}"))?;
    let loaded = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(&check)));
    let _ = fs::remove_file(&check);
    let (acc, problem) = loaded.map_err(|e| e.to_string())?;
    if let Some(p) = problem {
        return Err(format!("not saved, because the result would be wrong: {}", p.error.message));
    }
    transom_config::transom_ini::Document::parse(pw_text, accounts::PASSWORDS).map_err(|e| e.to_string())?;
    write_atomic(accounts::PASSWORDS, pw_text, 0o600)?;
    write_atomic(accounts::ACCOUNTS, acc_text, 0o644)?;
    let passwords = accounts::load_passwords(Path::new(accounts::PASSWORDS)).map_err(|e| e.to_string())?;
    accounts::write_etc(Path::new(accounts::ETC), &acc, &passwords).map_err(|e| format!("updating {}: {e}", accounts::ETC))
}

fn with_password(pw_text: &str, name: &str, pw: &str) -> Result<String, String> {
    let hash = password::hash(pw)?;
    let t = edit::set(pw_text, name, "hash", &hash)?;
    edit::set(&t, name, "changed", &accounts::today().to_string())
}

/// An administrator sets someone's password (a forgotten one): their vault
/// key can't be opened any more, so it goes (keyring.rs).
pub fn set_password(name: &str, pw: &str) -> Result<(), String> {
    let _lock = FILES.lock().unwrap();
    let acc_text = fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default();
    let pw_text = fs::read_to_string(accounts::PASSWORDS).unwrap_or_default();
    let had_vault = crate::keyring::stored(name).is_some();
    let t = edit::unset(&with_password(&pw_text, name, pw)?, name, "vault")?;
    save_accounts(&acc_text, &t)?;
    if let Some(a) = load_accounts().ok().and_then(|a| a.find(name).cloned()) {
        crate::keyring::dropped(a.uid);
    }
    if had_vault {
        log(&format!("keyring: {name}'s vault key is gone with the old password (their saved passwords can't be read any more)"));
    }
    Ok(())
}

/// A person changes their own password: their vault key is wrapped with the
/// new one in the same write.
pub fn change_own_password(name: &str, current: &str, new: &str) -> Result<(), String> {
    let _lock = FILES.lock().unwrap();
    let acc_text = fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default();
    let pw_text = fs::read_to_string(accounts::PASSWORDS).unwrap_or_default();
    let t = crate::keyring::rewrap(&with_password(&pw_text, name, new)?, name, current, new)?;
    save_accounts(&acc_text, &t)
}

/// Stores (or, with None, removes) an account's wrapped vault key.
/// Where domain users' vault keys are kept (R13): their accounts aren't in
/// accounts.ini, so passwords.ini (a hash per account) can't hold them.
pub const DOMAIN_VAULTS: &str = "/config/samba/domain/vaults.ini";

pub fn set_vault(name: &str, stored: Option<&str>) -> Result<(), String> {
    let _lock = FILES.lock().unwrap();
    if load_accounts()?.find(name).is_none() {
        let text = fs::read_to_string(DOMAIN_VAULTS).unwrap_or_default();
        let t = match stored {
            Some(v) => edit::set(&text, name, "vault", v)?,
            None => edit::unset(&text, name, "vault")?,
        };
        let _ = fs::create_dir_all(transom_config::DOMAIN_DIR);
        return write_atomic(DOMAIN_VAULTS, &t, 0o600);
    }
    let acc_text = fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default();
    let pw_text = fs::read_to_string(accounts::PASSWORDS).unwrap_or_default();
    let t = match stored {
        Some(v) => edit::set(&pw_text, name, "vault", v)?,
        None => edit::unset(&pw_text, name, "vault")?,
    };
    save_accounts(&acc_text, &t)
}

fn add_account(name: &str, role: Role, full_name: &str, pw: &str) -> Result<String, String> {
    let _lock = FILES.lock().unwrap();
    let acc = load_accounts()?;
    if acc.find(name).is_some() || acc.groups.iter().any(|g| g.name == name) {
        return Err(format!("the name '{name}' is already taken"));
    }
    // Never the number of a removed account whose files or processes are
    // still about: the new account would own its kept home folder, and
    // whatever it left running would count as the new account.
    let mut uid = acc.next_uid();
    while uid_left_behind(uid) || acc.all().any(|a| a.uid == uid) || acc.groups.iter().any(|g| g.gid == uid) {
        uid += 1;
    }
    let section = format!("accounts.{name}");
    let mut t = fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default();
    if !full_name.trim().is_empty() {
        t = edit::set(&t, &section, "full_name", full_name.trim())?;
    }
    t = edit::set(&t, &section, "role", role.key())?;
    t = edit::set(&t, &section, "uid", &uid.to_string())?;
    let pw_text = with_password(&fs::read_to_string(accounts::PASSWORDS).unwrap_or_default(), name, pw)?;
    save_accounts(&t, &pw_text)?;
    let live = if acc.live { " The live account is gone now; sign in with the new account." } else { "" };
    Ok(format!("Added {} account '{name}' (user ID {uid}).{live}{}", role.word(), persistence_note()))
}

/// Whether a user number is still in use by a removed account: a folder in
/// /users, or a process.
fn uid_left_behind(uid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    let owns = |dir: &str| fs::read_dir(dir).map(|rd| rd.flatten().any(|e| e.metadata().is_ok_and(|m| m.uid() == uid))).unwrap_or(false);
    owns("/users") || owns("/proc")
}

/// Ends every process of `uid` (its real, effective or saved user), again
/// and again until none is left, so a program that forks can't outrun it.
/// Returns how many were ended.
fn end_processes(uid: u32) -> usize {
    if uid < 1000 {
        return 0;
    }
    let mut ended = std::collections::HashSet::new();
    for _ in 0..50 {
        let mine: Vec<i32> = fs::read_dir("/proc")
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).collect())
            .unwrap_or_default();
        let mine: Vec<i32> = mine.into_iter().filter(|pid| process_uids(*pid).is_some_and(|u| u.contains(&uid))).collect();
        if mine.is_empty() {
            break;
        }
        for pid in mine {
            // Stopped first, so none of them starts another meanwhile.
            unsafe { libc::kill(pid, libc::SIGSTOP) };
        }
        let mine: Vec<i32> = fs::read_dir("/proc")
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()).collect())
            .unwrap_or_default();
        for pid in mine.into_iter().filter(|pid| process_uids(*pid).is_some_and(|u| u.contains(&uid))) {
            if unsafe { libc::kill(pid, libc::SIGKILL) } == 0 {
                ended.insert(pid);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    ended.len()
}

/// A process's real, effective and saved user ids (/proc/PID/status).
fn process_uids(pid: i32) -> Option<[u32; 3]> {
    let s = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = s.lines().find_map(|l| l.strip_prefix("Uid:"))?;
    let v: Vec<u32> = line.split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
    (v.len() == 3).then(|| [v[0], v[1], v[2]])
}

/// Whether an account has any process running (a session, a program).
fn signed_in(uid: u32) -> bool {
    fs::read_dir("/proc").is_ok_and(|d| d.flatten().filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<i32>().ok())).any(|pid| process_uids(pid).is_some_and(|u| u.contains(&uid))))
}

fn remove_account(ctx: &Context, name: &str) -> Result<String, String> {
    let _lock = FILES.lock().unwrap();
    let acc = load_accounts()?;
    let Some(a) = acc.users.iter().find(|a| a.name == name && a.role != Role::Live) else {
        return Err(format!("there is no user account '{name}'"));
    };
    if a.uid == ctx.caller_uid {
        return Err("you can't remove the account you are using".into());
    }
    if a.role == Role::Administrator && acc.admins().count() == 1 {
        return Err(format!("'{name}' is the only administrator; make another account an administrator first"));
    }
    let t = edit::remove_section(&fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default(), &format!("accounts.{name}"))?;
    let p = edit::remove_section(&fs::read_to_string(accounts::PASSWORDS).unwrap_or_default(), name)?;
    save_accounts(&t, &p)?;
    crate::sharing::forget(name);
    // Anything it still runs ends now (signed in over SSH or remote
    // desktop, a program left behind): removing an account is most
    // likely because of an intrusion (the maintainer, 2026-11-24).
    let ended = end_processes(a.uid);
    crate::log(&format!("account {name} removed; {ended} of its processes ended"));
    let ended = if ended > 0 { format!(" {ended} of its programs were ended.") } else { String::new() };
    Ok(format!("Removed '{name}'.{ended} The home folder {} is kept.", a.home))
}

fn change_role(_ctx: &Context, name: &str, role: Role) -> Result<String, String> {
    let _lock = FILES.lock().unwrap();
    let acc = load_accounts()?;
    let Some(a) = acc.users.iter().find(|a| a.name == name && a.role != Role::Live) else {
        return Err(format!("there is no user account '{name}'"));
    };
    if a.role == Role::Administrator && role != Role::Administrator && acc.admins().count() == 1 {
        return Err(format!("'{name}' is the only administrator, so it must stay one"));
    }
    let t = edit::set(&fs::read_to_string(accounts::ACCOUNTS).unwrap_or_default(), &format!("accounts.{name}"), "role", role.key())?;
    let p = fs::read_to_string(accounts::PASSWORDS).unwrap_or_default();
    save_accounts(&t, &p)?;
    let article = if role == Role::Administrator { "an" } else { "a" };
    // A session already running keeps what it started with (a shell, a
    // drive): the new role applies from the next sign-in.
    let later = if a.role != role && signed_in(a.uid) { " They are signed in now: it applies from their next sign-in." } else { "" };
    Ok(format!("'{name}' is now {article} {} account.{later}", role.key()))
}

/// Runs the hardware report as root into a file only in memory, and hands
/// that file to the client (`report`), which saves it where the person
/// asked; nothing is written in their folders as root.
fn hardware_report(conn: &UnixStream, measure: bool, problem: bool) -> Result<String, String> {
    use std::io::Seek;
    let fd = unsafe { libc::memfd_create(c"hardware-report".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(format!("hardware report: {}", std::io::Error::last_os_error()));
    }
    let mut file = fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let mut cmd = Command::new("/usr/lib/transom/hardware-report");
    cmd.arg("--stdout");
    if measure {
        cmd.arg("--measure");
    }
    if problem {
        cmd.arg("--problem");
    }
    let out = file.try_clone().map_err(|e| e.to_string())?;
    let err = file.try_clone().map_err(|e| e.to_string())?;
    let status = cmd.stdin(Stdio::null()).stdout(out).stderr(err).env("HOME", "/root").status().map_err(|e| format!("hardware report: {e}"))?;
    file.seek(std::io::SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    proto::send_with_fd(conn, &["report"], file.as_raw_fd()).map_err(|e| format!("hardware report: {e}"))?;
    Ok(format!("hardware report made as root ({status})"))
}

/// Opens a root shell on a new terminal and hands the terminal to the client,
/// which relays its own keyboard and screen to it. The shell runs in its own
/// cgroup under authd's, so `transom ps` shows it as an administrator shell.
fn admin_shell(ctx: &Context, conn: &UnixStream, term_name: &str, rows: u16, cols: u16) -> Result<String, String> {
    let master = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if master < 0 {
        return Err(format!("no terminal available: {}", std::io::Error::last_os_error()));
    }
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    let mut name = [0 as libc::c_char; 128];
    unsafe {
        if libc::grantpt(master.as_raw_fd()) != 0 || libc::unlockpt(master.as_raw_fd()) != 0 || libc::ptsname_r(master.as_raw_fd(), name.as_mut_ptr(), name.len()) != 0 {
            return Err(format!("setting up the terminal: {}", std::io::Error::last_os_error()));
        }
    }
    let slave_path = unsafe { CStr::from_ptr(name.as_ptr()) }.to_string_lossy().into_owned();
    term::set_size(master.as_raw_fd(), rows, cols);
    let slave = fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOCTTY).open(&slave_path).map_err(|e| format!("{slave_path}: {e}"))?;

    let own = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let own = own.lines().find_map(|l| l.strip_prefix("0::")).unwrap_or("/").trim_end_matches('/').to_string();
    let dir = format!("{}{own}/admin-shell-{}-{}", transom_config::CGROUP_ROOT, ctx.caller, ctx.request);
    fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
    let procs = std::ffi::CString::new(format!("{dir}/cgroup.procs")).unwrap();

    let mut cmd = Command::new("/usr/bin/bash");
    cmd.arg("-l")
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LANG", "en_AU.UTF-8")
        .env("HOME", "/root")
        .env("USER", "root")
        .env("LOGNAME", "root")
        .env("SHELL", "/usr/bin/bash")
        .env("TERM", if term_name.is_empty() { "linux" } else { term_name })
        .env("TRANSOM_ADMIN_SHELL", format!("{} (request {}, approved by {})", ctx.caller, ctx.request, ctx.approver))
        .current_dir("/root")
        .stdin(Stdio::from(slave.try_clone().map_err(|e| e.to_string())?))
        .stdout(Stdio::from(slave.try_clone().map_err(|e| e.to_string())?))
        .stderr(Stdio::from(slave));
    unsafe {
        cmd.pre_exec(move || {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            let fd = libc::open(procs.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if fd >= 0 {
                libc::write(fd, b"0".as_ptr().cast(), 1);
                libc::close(fd);
            }
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| format!("starting the shell: {e}"))?;
    log(&format!("request {}: administrator shell for {} opened (process {})", ctx.request, ctx.caller, child.id()));
    let sent = proto::send_with_fd(conn, &["pty"], master.as_raw_fd());
    drop(master);
    if sent.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    // Closing the shell ends everything started from it, as signing out does.
    let _ = fs::write(format!("{dir}/cgroup.kill"), "1");
    for _ in 0..50 {
        if fs::read_to_string(format!("{dir}/cgroup.events")).is_ok_and(|t| t.contains("populated 0")) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = fs::remove_dir(&dir);
    Ok(format!("administrator shell closed ({status})"))
}

trait NoCtty {
    fn custom_flags(&mut self, flags: i32) -> &mut Self;
}

impl NoCtty for fs::OpenOptions {
    fn custom_flags(&mut self, flags: i32) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::custom_flags(self, flags)
    }
}

/// Adds a hash to /config/security/allowed.ini (`hash = name`), which the
/// first-run check reads (docs/security.md).
fn security_allow(caller: &str, sha256: &str, name: &str) -> Result<String, String> {
    let path = Path::new(transom_trust_allowed());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut text = std::fs::read_to_string(path).unwrap_or_else(|_| "; Programs on the known-bad list an administrator allowed (docs/security.md).\n[allowed]\n".into());
    if !text.lines().any(|l| l.split('=').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(sha256))) {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("{sha256} = {name}\n"));
        let tmp = path.with_extension("ini.new");
        std::fs::write(&tmp, &text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    }
    crate::log(&format!("security: {caller} allowed {name} (SHA-256 {sha256}) though it is on the known-bad list"));
    Ok(format!("{name} is allowed; it runs in trial mode or normally, by its signature."))
}

fn transom_trust_allowed() -> &'static str {
    "/config/security/allowed.ini"
}

fn run_tool(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{} {}: {}", cmd.rsplit('/').next().unwrap_or(cmd), args.first().unwrap_or(&""), String::from_utf8_lossy(&out.stderr).trim().lines().last().unwrap_or("failed")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Erases a USB drive and makes it File history's backup drive: ext4
/// (hard links between versions need it), in LUKS2 when asked, with this
/// computer's own key (so hourly backups need nothing typed) and the
/// person's passphrase (to open it on another computer). Then [security]
/// backup_drive names it, and transom-volumes no longer gives it a letter.
fn backup_setup(caller: &str, uuid: &str, encrypt: bool, passphrase: &str) -> Result<String, String> {
    let dev = run_tool("/usr/bin/blkid", &["-U", uuid]).map_err(|_| "that drive isn't plugged in".to_string())?;
    let name = Path::new(&dev).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    // Only a removable (USB) drive, never Transom's own disks.
    let sys = fs::canonicalize(format!("/sys/class/block/{name}")).map_err(|e| e.to_string())?;
    let disk = if sys.join("partition").exists() { sys.parent().map(Path::to_path_buf).unwrap_or(sys.clone()) } else { sys.clone() };
    let removable = fs::read_to_string(disk.join("removable")).is_ok_and(|r| r.trim() == "1") || sys.to_string_lossy().contains("/usb");
    let label = run_tool("/usr/bin/blkid", &["-o", "value", "-s", "LABEL", &dev]).unwrap_or_default();
    if !removable || label.starts_with("TRANSOM-") && label != transom_config::guard::LABEL || label.starts_with("TRANSOM_") {
        return Err("only a USB drive can be the backup drive".into());
    }
    // Out of use first (it had a letter): the drive service lets go of it
    // and doesn't mount it again (as for a check).
    if let Some(d) = transom_config::drives::list().into_iter().find(|d| d.uuid == uuid && d.path.is_some()) {
        volumes(&format!("release {}", d.letter)).map_err(|e| format!("the drive can't be erased while it is in use: {e}"))?;
    }
    let _ = run_tool("/usr/bin/wipefs", &["-a", "-q", &dev]);
    let label_fs = transom_config::guard::LABEL;
    let new_uuid = if encrypt {
        let key = transom_config::guard::BACKUP_KEY;
        let _ = fs::create_dir_all("/config/security");
        let mut b = [0u8; 64];
        fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b)).map_err(|e| e.to_string())?;
        write_atomic(key, &String::from_utf8_lossy(&b.iter().map(|x| format!("{x:02x}")).collect::<String>().into_bytes()), 0o600)?;
        let pass = "/run/transom/backup-passphrase.tmp";
        write_atomic(pass, passphrase, 0o600)?;
        let r = (|| -> Result<String, String> {
            run_tool("/usr/bin/cryptsetup", &["luksFormat", "--type", "luks2", "--batch-mode", "--label", label_fs, "--key-file", key, &dev])?;
            run_tool("/usr/bin/cryptsetup", &["luksAddKey", "--key-file", key, &dev, pass])?;
            run_tool("/usr/bin/cryptsetup", &["open", "--key-file", key, &dev, "transom-backup-new"])?;
            let made = run_tool("/usr/bin/mkfs.ext4", &["-q", "-F", "-L", label_fs, "/dev/mapper/transom-backup-new"]);
            let _ = run_tool("/usr/bin/cryptsetup", &["close", "transom-backup-new"]);
            made?;
            run_tool("/usr/bin/blkid", &["-o", "value", "-s", "UUID", &dev])
        })();
        let _ = fs::remove_file(pass);
        r?
    } else {
        run_tool("/usr/bin/mkfs.ext4", &["-q", "-F", "-L", label_fs, &dev])?;
        run_tool("/usr/bin/blkid", &["-p", "-o", "value", "-s", "UUID", &dev])?
    };
    edit_settings(|t| edit::set(t, "security", "backup_drive", &new_uuid))?;
    crate::log(&format!("security: {caller} made {dev} the backup drive ({}, UUID {new_uuid})", if encrypt { "encrypted" } else { "not encrypted" }));
    Ok(format!("The drive is File history's backup drive now{}. The first backup starts within a minute while it is plugged in.", if encrypt { ", encrypted" } else { "" }))
}

//! `transom`: the command for looking at and changing a Transom system.
//!
//! Run `transom help` for the list. Started as `poweroff` or `reboot` (links
//! to this program), it does just that.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};
use transom_config::{BUILTINS, Config, DEFAULTS, OVERRIDES};

mod admin;
mod diag;
mod managed;
mod hw;
mod security;

const HELP: &str = "\
transom: look at and manage this Transom system

Anyone:
  transom config show [section]   the settings in use, each with the file and line it comes from
  transom config check [file]     check /config/system.ini (or another file) for mistakes
  transom startup                 what starts with Transom, in order, and where each item is set
  transom ps                      every running process and what started it
  transom service list            the state of every service
  transom service status NAME     one service's state
  transom log NAME [LINES]        the end of a log (default 40 lines); 'transom-init' and 'authd' are Transom's own
  transom diag focus              where the keyboard goes: the desktop's focus, XWayland's focus and active window
  transom network                 interfaces, addresses, DNS and time servers
  transom firewall                which incoming connections are allowed, and why
  transom printers                the printers: added and found on the network, their state, the default
  transom accounts                the accounts on this computer
  transom whoami                  who you are signed in as, and your role
  transom password                change your own password
  transom sharing [on|off]        share your folder with the File sharing role (with a sharing password), or stop
  transom game-mode [status]      Game Mode until Ctrl+C (at the computer), or what it is on for
  transom firmware                the manufacturer drivers and firmware, and which drivers here use them
  transom power                   battery, brightness, power mode and what the computer can do
  transom displays                the screens of your desktop: mode, scale, position
  transom gpus                    the graphics devices, which one runs the desktop, and the NVIDIA driver
  transom hardware-report [--measure] [--as-me] [FILE]   the parts, their drivers, what is missing; saved to a file (asks for an administrator for the full report; --as-me doesn't)
  transom report [--as-me] [FILE]   a problem report to attach to a bug report or forum post: the hardware report, the
                                  services, recent logs and the version, in one text file to read first (nothing is sent)
  transom run-on discrete|integrated PROGRAM ...   run a program on the other GPU (hybrid laptops)
  transom sleep | hibernate       put the computer to sleep (at the computer itself)
  transom power-mode MODE         power-saver, balanced or performance (at the computer itself)
  transom brightness PERCENT      the screen's brightness (at the computer itself)

Needs authorisation (you are asked for a password):
  transom service start|stop|restart NAME
  transom service try-restart NAME              restart only if it is running
  transom admin config set SECTION KEY VALUE    change a setting in /config/system.ini
  transom admin config unset SECTION KEY        back to the built-in value
  transom admin config change set S K V | unset S K ...   several at once, with one approval
  transom admin account add NAME [--admin|--limited] [--name \"Full Name\"]
  transom admin account remove NAME             (the home folder is kept)
  transom admin account role NAME administrator|standard|limited
  transom admin account password NAME           set someone else's password
  transom admin shell                           a root shell, for repairs (logged)
  transom admin recovery-key                    a new recovery key for Forgot password at sign-in (shown once; the old one stops working)
  transom admin start-over NAME [--name \"Full Name\"]
                                                remove EVERYTHING (accounts, files, programs, settings) at a restart, keeping
                                                Transom; NAME is the new first administrator (asked for a password)
  transom admin end-process PID                 end another user's or a system process
  transom admin bottle remove NAME              uninstall a Windows program for everyone
  transom admin bottle set NAME SECTION KEY VALUE   change a Windows program's app.ini
  transom admin flatpak remote-add NAME URL [--unsigned]   a Flatpak repository for everyone
  transom admin flatpak install REMOTE APP      install a Flatpak app for everyone
  transom admin printer add NAME ADDRESS [--default]   keep a printer (driverless): ipp://..., ipps://... or a host name
  transom admin printer remove|default|pause|resume NAME   remove it, make it the default, pause or resume it
  transom admin printer cancel JOB              cancel anyone's print job (your own: cancel JOB)
  transom admin flatpak remove APP              uninstall a Flatpak app installed for everyone
  transom admin flatpak refresh                 fetch the list of apps the repositories offer (for searching)
  transom admin flatpak update [APP]            update the Flatpak apps installed for everyone (or one)
  transom admin install DISK                    install Transom from the live disc onto DISK (sda, nvme0n1 ...), erasing it
  transom admin install DISK --setup NAME PROFILE ACCOUNT
                                                the same, naming the computer, with a profile (desktop, server, both)
                                                and a first administrator (asked for a password)
  transom admin update install FOLDER|URL       install a signed update; it starts at the next restart
  transom update                                the running system, its slots, and whether an update waits
  transom update check                          look for an update at [updates] url (installed automatically when [updates] install = auto)
  transom security                              the first-run check, trial programs, the tripwire, File history, the lists
  transom security update-lists                 download the lists of known harmful programs and dangerous sites now (administrator shell)
  transom security answer ID stop|continue|always   answer the tripwire about a paused program
  transom security backup now                   make a File history backup now (the backup drive plugged in)
  transom security versions PATH                File history's copies of a file or folder of yours
  transom security restore VERSION PATH [DEST]  puts a copy back (in place, or at DEST)
  transom admin security allow FILE             allow a program on the known-bad list (administrator)
  transom admin security backup-drive UUID plain|encrypt   ERASE a USB drive and make it File history's backup drive
  transom admin bottle trust NAME               trust an installed program in trial mode (administrator)
  transom gameservers                           the game servers ([gameservers.NAME]) and whether each is on
  transom web new-site [NAME [FOLDER]]          copy a ready-made site (blog, board) into the Web role's folder (Quill Server Pages)
  transom admin gameserver install NAME FOLDER  copy a game server's files into its folder
  transom secureboot                            whether Secure Boot is on and Transom's keys are enrolled
  transom remote-desktop                        whether it is on, its certificate's fingerprints, whose session runs
  transom admin secureboot enroll               ask MokManager to enroll Transom's keys at the next start
  transom admin firmware on|off                 start this installed system with or without the manufacturer drivers and firmware
  transom admin nvidia retry                    try the NVIDIA driver again at the next start, after it failed here
  transom admin media install [FOLDER]          install the media server (Jellyfin): downloaded, or from a folder with its two files
  transom admin freelancer install FOLDER       install the Freelancer remake's server (made by its build-linux-server.cmd)
  transom admin stephub install FOLDER          install StepHub from its unpacked Linux package (stephub-VERSION-linux-x64)
  transom admin service send NAME TEXT          a line for a service's console (the Freelancer server's: admin NAME, ban NAME ...)
  (Windows programs are installed with transom-bottle install, which asks too.)
  transom drives                  drive letters: C: and the other volumes (D:, E: ...)
  transom eject D                 safely remove drive D: (no password at the computer itself)
  transom mount E                 open drive E: (a USB drive with a Linux file system waits
                                  until opened; no password at the computer itself); a new
                                  internal disk is approved for everyone (an administrator)
  transom drives approved         the internal disks approved on this computer
  transom domain                  the Active Directory domain this computer is in, if any
  transom scripts keygen FILE     a key for signing scripts (FILE and FILE.pub)
  transom scripts sign FILE --key KEY
                                  sign a script (FILE.sig beside it), for [scripts] trusted_keys
  transom scripts check FILE      whether a script may run here ([scripts]); Quill asks this
  transom managed                 managed mode: the organisation's settings key and settings
  transom managed keygen FILE     a settings key for an organisation (FILE and FILE.pub)
  transom managed sign settings.ini --key FILE
                                  sign the organisation's settings (settings.ini.sig)
  transom admin managed pin|sync  pin the domain's settings key; fetch its settings now
  transom net use [H:] //server/share [--user 'DOMAIN\\NAME']
                                  open a network share as a drive (your domain sign-in,
                                  or the name given and its password); transom net lists
                                  yours; transom net use H: /delete disconnects one
  transom vpn [connect|disconnect NAME]
                                  the VPNs set up here; connect one (asks for a name and
                                  password if it needs them) or disconnect it
  transom admin vpn add NAME --type wireguard|openvpn|ikev2|openconnect
                    [--file F] [--server S] [--user U] [--protocol P] [--remote-id R]
                                  set up a VPN for everyone (F: a WireGuard .conf, an
                                  OpenVPN .ovpn, a server's CA certificate); transom admin
                                  vpn remove NAME takes it away
  transom admin domain join corp.example.com --user ADMIN
                                  join a domain (asks for the domain administrator's password)
  transom admin domain leave --user ADMIN
                                  leave it (a domain administrator removes the computer)
  transom admin drive letter D F  make drive D: drive F: from now on
  transom admin drive forget ID   withdraw a disk's approval (its drives close)
  transom admin drive allow E [--always]
                                  let limited accounts use USB drive E: until it's
                                  unplugged, or always (the allow-list, [limited])
  transom unlock E                unlock BitLocker drive E: with its password or recovery
                                  key, read-only (asked; no administrator at the computer)
  transom admin drive check D     look for errors on drive D: (it is closed meanwhile)
  transom admin drive repair D    check drive D: and repair what is wrong (as chkdsk /f)
  transom poweroff | reboot       switch off or restart (no password at the computer itself)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let prog = Path::new(&args[0]).file_name().and_then(|s| s.to_str()).unwrap_or("transom");
    let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
    let result = match prog {
        "poweroff" => change(&["power", "poweroff"]),
        "reboot" => change(&["power", "reboot"]),
        _ => dispatch(&rest),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fail::Usage(m)) => {
            eprintln!("transom: {m}\n\n{HELP}");
            ExitCode::from(2)
        }
        Err(Fail::Error(m)) => {
            eprintln!("transom: {m}");
            ExitCode::from(1)
        }
    }
}

enum Fail {
    Usage(String),
    Error(String),
}

impl From<String> for Fail {
    fn from(s: String) -> Fail {
        Fail::Error(s)
    }
}

fn dispatch(args: &[&str]) -> Result<(), Fail> {
    match args {
        [] | ["help"] | ["--help"] | ["-h"] => {
            print!("{HELP}");
            Ok(())
        }
        ["config", "show"] => config_show(None),
        ["config", "show", section] => config_show(Some(section)),
        ["config", "check"] => config_check(Path::new(OVERRIDES)),
        ["config", "check", file] => config_check(Path::new(file)),
        ["startup"] => startup(),
        ["ps"] => ps(),
        ["service", "list"] => service_table(&request("list")?),
        ["service", "devices-changed"] => request("devices-changed").map(|_| ()),
        ["admin", "end-process", pid] => change(&["process-end", pid]),
        ["admin", "bottle", "install", staging, id] => change(&["bottle-install", staging, id]),
        ["admin", "bottle", "remove", id] => change(&["bottle-remove", id]),
        ["admin", "bottle", "set", id, section, key, value] => change(&["bottle-set", id, section, key, value]),
        ["admin", "bottle", "trust", id] => change(&["bottle-set", id, "trust", "mode", "trusted"]),
        ["admin", "security", "backup-drive", uuid, how @ ("plain" | "encrypt")] => {
            let pass = if *how == "encrypt" { security::ask_passphrase().map_err(Fail::Error)? } else { String::new() };
            change(&["backup-setup", uuid, how, &pass])
        }
        ["admin", "security", "allow", file] => {
            let (sha, name) = security::hash_of(file).map_err(Fail::Error)?;
            change(&["security-allow", &sha, &name])
        }
        ["security"] => security::show().map_err(Fail::Error),
        ["security", "lists-service"] => security::lists_service().map_err(Fail::Error),
        ["security", "update-lists"] => security::update_lists(true).map_err(Fail::Error),
        ["security", "answer", id, what @ ("stop" | "continue" | "always")] => security::guard_print(&["answer", id, what]).map_err(Fail::Error),
        ["security", "backup", "now"] => security::guard_print(&["backup-now"]).map_err(Fail::Error),
        ["security", "versions", path] => security::versions(path).map_err(Fail::Error),
        ["security", "restore", stamp, path] => security::restore(stamp, path, None).map_err(Fail::Error),
        ["security", "restore", stamp, path, dest] => security::restore(stamp, path, Some(dest)).map_err(Fail::Error),
        ["security", "allow-again", id] => security::guard_print(&["watch-again", id]).map_err(Fail::Error),
        ["admin", "flatpak", "remote-add", name, url] => change(&["flatpak-remote-add", name, url]),
        ["admin", "flatpak", "remote-add", name, url, "--unsigned"] => change(&["flatpak-remote-add", name, url, "unsigned"]),
        ["admin", "flatpak", "install", remote, app] => change(&["flatpak-install", remote, app]),
        ["admin", "flatpak", "remove", app] => change(&["flatpak-remove", app]),
        ["admin", "flatpak", "refresh"] => change(&["flatpak-refresh"]),
        ["admin", "flatpak", "update"] => change(&["flatpak-update"]),
        ["admin", "flatpak", "update", app] => change(&["flatpak-update", app]),
        ["admin", "install", disk] => change(&["install-disk", disk.trim_start_matches("/dev/")]),
        // unattended, with the new system's settings and first administrator (asked for their password):
        // what the installer's screens send (appliances: a script that installs one)
        ["admin", "install", disk, "--setup", hostname, profile, account] => {
            let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
            let pw = admin::new_password(&tty)?;
            change(&["install-disk", disk.trim_start_matches("/dev/"), hostname, profile, account, account, &pw])
        }
        ["admin", "install", disk, "--beside"] | ["admin", "install", "--beside", disk] => change(&["install-beside", disk.trim_start_matches("/dev/")]),
        ["admin", "update", "install", source] => change(&["update-install", &update_source(source)?]),
        ["update"] => show_update(),
        ["update", "check"] => check_update(false),
        ["update", "check", "--if-due"] => check_update(true),
        ["update", "check", "--service"] => update_service(),
        ["admin", "gameserver", "install", name, folder] => {
            let full = std::fs::canonicalize(folder).map_err(|e| Fail::Error(format!("{folder}: {e}")))?;
            change(&["gameserver-install", name, &full.display().to_string()])
        }
        ["web", "new-site"] | ["web", "templates"] => {
            println!("Ready-made sites (docs/qsp.md): transom web new-site NAME [FOLDER]");
            for (name, what) in WEB_TEMPLATES {
                println!("  {name:<8} {what}");
            }
            Ok(())
        }
        ["web", "new-site", name] => web_new_site(name, None),
        ["web", "new-site", name, folder] => web_new_site(name, Some(folder)),
        ["gameservers"] => {
            let (config, _) = load()?;
            if config.gameservers.is_empty() {
                println!("No game servers: describe one in /config/system.ini as [gameservers.NAME] (docs/roles.md).");
            }
            for g in &config.gameservers {
                let on = config.starts(&format!("gs-{}", g.name)).is_some();
                let ports: Vec<String> = g.ports.iter().map(|p| p.spec()).collect();
                println!("  {:<16} {:<4} {:<34} {}", g.name, if on { "on" } else { "off" }, g.folder, if ports.is_empty() { "no ports".into() } else { ports.join(", ") + " (home network only)" });
            }
            Ok(())
        }
        ["printers"] => show_printers(),
        ["admin", "printer", "add", name, address] => change(&["printer-add", name, address]),
        ["admin", "printer", "add", name, address, "--default"] | ["admin", "printer", "add", "--default", name, address] => change(&["printer-add", name, address, "default"]),
        ["admin", "printer", verb @ ("remove" | "default" | "pause" | "resume"), name] => change(&[&format!("printer-{verb}"), name]),
        ["admin", "printer", "cancel", job] => change(&["printer-cancel", job]),
        ["admin", "firmware", which @ ("on" | "off")] => change(&["firmware", which]),
        ["admin", "secureboot", "enroll"] => change(&["secureboot-enroll"]),
        ["remote-desktop"] => {
            let (config, _) = load()?;
            let on = config.starts("remote-desktop").is_some();
            println!("Remote desktop: {}", if on { "on (port 3389, home network only)" } else { "off (Settings, Startup: remote-desktop)" });
            let cert = "/config/remote-desktop/cert.pem";
            if Path::new(cert).exists() {
                for alg in ["-sha1", "-sha256"] {
                    if let Ok(o) = std::process::Command::new("/usr/bin/openssl").args(["x509", "-noout", "-fingerprint", alg, "-in", cert]).output() {
                        let t = String::from_utf8_lossy(&o.stdout);
                        if let Some((_, fp)) = t.trim().split_once('=') {
                            println!("Certificate {} fingerprint: {fp}", if alg == "-sha1" { "SHA-1 (Windows: thumbprint)" } else { "SHA-256" });
                        }
                    }
                }
            } else if on {
                println!("Its certificate is made at its first start.");
            }
            let session = std::fs::read_to_string("/run/transom/remote-desktop/session").unwrap_or_default();
            let f: Vec<&str> = session.split_whitespace().collect();
            match f.as_slice() {
                [name, uid, size] if Path::new(&format!("/run/user/{uid}/remote/transom-remote/control.sock")).exists() => println!("Session: {name}'s, at {size} (until they sign out)"),
                _ => println!("Session: none"),
            }
            Ok(())
        }
        ["secureboot"] => {
            use transom_config::secureboot as sb;
            let enrolled = sb::enrolled();
            match sb::state() {
                sb::State::Bios => println!("Secure Boot: none (this PC started the BIOS way)"),
                sb::State::Off => println!("Secure Boot: off (the firmware doesn't check what starts)"),
                sb::State::On => println!("Secure Boot: on (the firmware checks what starts)"),
            }
            if sb::state() != sb::State::Bios {
                let all: Vec<String> = sb::certificates().into_iter().map(|(n, _)| n).collect();
                for n in &all {
                    println!("Transom's key {n}: {}", if enrolled.contains(n) { "enrolled" } else { "not enrolled" });
                }
                if sb::pending() {
                    println!("An enrolment waits for MokManager at the next start (password: {}).", sb::ENROLL_PASSWORD);
                } else if enrolled.len() < all.len() {
                    println!("transom admin secureboot enroll enrolls the rest at the next start.");
                }
            }
            Ok(())
        }
        ["admin", "media", "install"] => change(&["media-install"]),
        ["admin", "media", "install", folder] => {
            let full = std::fs::canonicalize(folder).map_err(|e| Fail::Error(format!("{folder}: {e}")))?;
            change(&["media-install", &full.display().to_string()])
        }
        ["admin", "stephub", "install", folder] => {
            let full = std::fs::canonicalize(folder).map_err(|e| Fail::Error(format!("{folder}: {e}")))?;
            change(&["stephub-install", &full.display().to_string()])
        }
        ["admin", "freelancer", "install", folder] => {
            let full = std::fs::canonicalize(folder).map_err(|e| Fail::Error(format!("{folder}: {e}")))?;
            change(&["freelancer-install", &full.display().to_string()])
        }
        ["admin", "service", "send", name, text @ ..] if !text.is_empty() => change(&["service-send", name, &text.join(" ")]),
        ["eject", letter] => change(&["drive-eject", letter.trim_end_matches([':', '\\'])]),
        ["mount", letter] => {
            let l = letter.trim_end_matches([':', '\\']);
            // A disk no administrator approved yet is approved instead (R13).
            let approval = transom_config::drives::waiting().iter().any(|d| d.approval && d.letter.to_string().eq_ignore_ascii_case(l));
            change(&[if approval { "drive-approve" } else { "drive-open" }, l])
        }
        ["drives", "approved"] => approved_drives(),
        ["domain"] => domain_status(),
        ["managed"] => managed::status(),
        ["kiosk", "exit"] => change(&["kiosk-exit"]),
        ["scripts", "check", file] => scripts_check(file, false),
        ["scripts", "check", file, "--stdin"] => scripts_check(file, true),
        ["scripts", "sign", file, "--key", key] => managed::sign_script(file, key),
        ["scripts", "keygen", file] => managed::keygen(file),
        ["managed", "keygen", file] => managed::keygen(file),
        ["managed", "sign", file, "--key", key] => managed::sign(file, key),
        ["managed", "fetch-key"] => managed::fetch_key(),
        ["managed", "sync"] => managed::sync(false),
        ["managed", "sync", "--loop"] => managed::sync(true),
        ["admin", "managed", "pin"] => change(&["managed-pin"]),
        ["admin", "managed", "sync"] => change(&["managed-sync"]),
        ["vpn"] => vpn_list(),
        ["vpn", "connect", name] => vpn_connect(name, None),
        ["vpn", "connect", name, "--user", user] => vpn_connect(name, Some(user)),
        ["vpn", "disconnect", name] => {
            println!("{}", admin::ask_plain(&["vpn-disconnect", name])?);
            Ok(())
        }
        ["admin", "vpn", "add", name, rest @ ..] => vpn_add(name, rest),
        ["admin", "vpn", "remove", name] => change(&["vpn-remove", name]),
        ["net"] | ["net", "use"] => net_list(),
        ["net", "use", letter, "/delete"] => {
            let l = letter.trim_end_matches(':');
            let t = admin::ask_plain(&["net-unmount", l])?;
            println!("{t}");
            Ok(())
        }
        ["net", "use", rest @ ..] => net_use(rest),
        ["admin", "domain", "join", name, "--user", user] => {
            let pw = domain_password(user)?;
            change(&["domain-join", name, user, &pw])
        }
        ["admin", "domain", "leave", "--user", user] => {
            let pw = domain_password(user)?;
            change(&["domain-leave", user, &pw])
        }
        ["admin", "drive", "letter", from, to] => change(&["drive-letter", from.trim_end_matches([':', '\\']), to.trim_end_matches([':', '\\'])]),
        ["admin", "drive", "forget", id] => change(&["drive-forget", id]),
        ["admin", "drive", "allow", letter] => change(&["drive-allow", letter.trim_end_matches([':', '\\']), "once"]),
        ["admin", "drive", "allow", letter, "--always"] => change(&["drive-allow", letter.trim_end_matches([':', '\\']), "always"]),
        ["unlock", letter] => {
            let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
            let Some(secret) = transom_config::term::prompt(&tty, "Password or recovery key: ", false).map_err(|e| e.to_string())? else { return Ok(()) };
            change(&["drive-unlock", letter.trim_end_matches([':', '\\']), secret.trim_end_matches(['\n', '\r'])])
        }
        ["admin", "drive", verb @ ("check" | "repair"), letter] => change(&[if *verb == "check" { "drive-check" } else { "drive-repair" }, letter.trim_end_matches([':', '\\'])]),
        ["drives"] => drives(),
        ["firmware"] => hw::firmware(),
        ["power"] => hw::power(),
        ["displays"] => hw::displays(),
        ["gpus"] => hw::gpus(),
        ["nvidia", step @ ("select" | "load")] => nvidia_step(step),
        ["admin", "nvidia", "retry"] => change(&["nvidia-retry"]),
        ["hardware-report", rest @ ..] => hardware_report(rest, false),
        ["report", rest @ ..] => hardware_report(rest, true),
        ["admin", "recovery-key"] => change(&["recovery-key-new"]),
        ["admin", "start-over", name, rest @ ..] => {
            let full = match rest {
                [] => String::new(),
                ["--name", n] => n.to_string(),
                _ => return Err(Fail::Usage("transom admin start-over NAME [--name \"Full Name\"]".into())),
            };
            let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
            println!("START OVER removes every account, everyone's files, the programs and the settings at the next restart; Transom itself stays.");
            println!("Choose a password for the new first administrator, {name} (at least 8 characters).");
            let pw = admin::new_password(&tty)?;
            change(&["start-over", name, &full, &pw])
        }
        ["diag", "focus"] => diag::focus(),
        ["run-on", which, argv @ ..] => hw::run_on(which, argv),
        ["sleep"] => hw::power_change("sleep"),
        ["hibernate"] => hw::power_change("hibernate"),
        ["power-mode", m] => hw::power_change(&format!("profile {m}")),
        ["brightness", b] => hw::power_change(&format!("brightness {b}")),
        ["service", "status", name] => service_table(&request(&format!("status {name}"))?),
        ["service", verb @ ("start" | "stop" | "restart" | "try-restart"), name] | ["admin", "service", verb @ ("start" | "stop" | "restart" | "try-restart"), name] => {
            let rows = admin::authorise(&["service", verb, name])?;
            service_table(&rows)
        }
        ["log", name] => show_log(name, 40),
        ["log", name, n] => show_log(name, n.parse().map_err(|_| Fail::Usage(format!("'{n}' is not a number of lines")))?),
        ["accounts"] => list_accounts(),
        ["generate"] => generate(),
        ["firewall"] => show_firewall(),
        ["network"] => show_network(),
        ["whoami"] => {
            let (name, role, live) = admin::whoami().ok_or_else(|| Fail::Error("cannot reach the authorisation service".into()))?;
            println!("{name} ({role}){}", if live { ", live session" } else { "" });
            Ok(())
        }
        ["password"] => admin::change_own_password().map_err(Fail::Error),
        ["sharing"] => admin::sharing_status().map_err(Fail::Error),
        ["sharing", "on"] => admin::sharing_on().map_err(Fail::Error),
        ["sharing", "off"] => admin::sharing_off().map_err(Fail::Error),
        ["game-mode"] => admin::game_mode().map_err(Fail::Error),
        ["game-mode", "status"] => admin::game_mode_status().map_err(Fail::Error),
        ["password-hash"] => password_hash(),
        ["admin", "config", "set", section, key, value] => change(&["config-set", section, key, value]),
        ["admin", "config", "unset", section, key] => change(&["config-unset", section, key]),
        ["admin", "config", "change", rest @ ..] if !rest.is_empty() => {
            let mut fields = vec!["config-many"];
            fields.extend(rest.iter().copied());
            change(&fields)
        }
        ["admin", "account", "add", name, opts @ ..] => account_add(name, opts),
        ["admin", "account", "remove", name] => change(&["account-remove", name]),
        ["admin", "account", "role", name, role] => change(&["account-role", name, role]),
        ["admin", "account", "password", name] => {
            let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
            let pw = admin::new_password(&tty)?;
            change(&["account-password", name, &pw])
        }
        ["admin", "shell"] => admin_shell(),
        ["poweroff"] => change(&["power", "poweroff"]),
        ["reboot"] => change(&["power", "reboot"]),
        _ => Err(Fail::Usage(format!("unknown command '{}'", args.join(" ")))),
    }
}

/// The settings in use: defaults plus /config, or defaults alone if /config is broken.
fn load() -> Result<(Config, Vec<String>), String> {
    let loaded = Config::load(Path::new(DEFAULTS), Some(Path::new(OVERRIDES))).map_err(|e| e.to_string())?;
    let warnings = loaded.warnings.iter().map(|w| format!("{OVERRIDES} is being ignored: {w}")).collect();
    Ok((loaded.config, warnings))
}

fn config_show(only: Option<&str>) -> Result<(), Fail> {
    let (config, warnings) = load()?;
    for w in &warnings {
        println!("; {w}");
    }
    let mut shown = false;
    for sec in config.doc.sections() {
        if only.is_some_and(|o| !sec.name.eq_ignore_ascii_case(o)) {
            continue;
        }
        shown = true;
        println!("[{}]", sec.name);
        let width = sec.entries().iter().map(|e| e.key.len() + 3 + e.value.lines().next().unwrap_or("").len()).max().unwrap_or(0).min(60);
        for e in sec.entries() {
            let mut lines = e.value.lines();
            let first = lines.next().unwrap_or("");
            let head = format!("{} = {}", e.key, first);
            println!("{head:<width$}   ; {}:{}", e.file, e.line);
            for l in lines {
                println!("    {l}");
            }
        }
        println!();
    }
    if !shown {
        if let Some(o) = only {
            return Err(Fail::Error(format!("there is no [{o}] section in the settings")));
        }
    }
    Ok(())
}

fn config_check(file: &Path) -> Result<(), Fail> {
    if !file.exists() {
        println!("{} does not exist, so the built-in settings are used as they are.", file.display());
        return Ok(());
    }
    let loaded = Config::load(Path::new(DEFAULTS), Some(file)).map_err(|e| e.to_string())?;
    match loaded.warnings.first() {
        None => {
            println!("{}: no problems found.", file.display());
            Ok(())
        }
        Some(w) => Err(Fail::Error(format!("{w}\nUntil this is fixed, Transom ignores {} and uses its built-in settings.", file.display()))),
    }
}

fn startup() -> Result<(), Fail> {
    let (config, warnings) = load()?;
    for w in &warnings {
        println!("note: {w}");
    }
    let states = request("list").ok();
    println!("{:<3} {:<16} {:<4} {:<10} {:<28} DESCRIPTION", "#", "ITEM", "ON", "STATE", "SET IN");
    for (n, item) in config.startup.iter().enumerate() {
        let desc = BUILTINS
            .iter()
            .find(|(b, _)| *b == item.name)
            .map(|(_, d)| d.to_string())
            .or_else(|| config.service(&item.name).map(|s| s.description.clone()))
            .unwrap_or_default();
        let state = states
            .as_deref()
            .and_then(|s| s.lines().find(|l| l.split('\t').next().is_some_and(|u| u == item.name || u.starts_with(&format!("{}@", item.name)))))
            .and_then(|l| l.split('\t').nth(1))
            .unwrap_or(if BUILTINS.iter().any(|(b, _)| *b == item.name) { "-" } else { "?" });
        let on = if item.enabled { "yes" } else { "no" };
        let src = format!("{}:{}", item.file, item.line);
        println!("{:<3} {:<16} {:<4} {:<10} {:<28} {desc}", n + 1, item.name, on, state, src);
    }
    if states.is_none() {
        println!("(states unavailable: transom-init didn't answer)");
    }
    Ok(())
}

fn ps() -> Result<(), Fail> {
    let (config, _) = load()?;
    let (mut services, mut kernel, mut unknown, mut total) = (0, 0, 0, 0);
    println!("{:>7} {:<10} {:<44} COMMAND", "PID", "USER", "ORIGIN");
    for p in transom_config::procs::all() {
        let (o, known) = transom_config::procs::origin(&p, &config);
        total += 1;
        if p.kthread {
            kernel += 1;
        } else if o.starts_with("service") {
            services += 1;
        }
        if !known {
            unknown += 1;
        }
        let cmd: String = p.cmd.chars().take(120).collect();
        println!("{:>7} {:<10} {:<44} {cmd}", p.pid, transom_config::user_name(p.uid), o);
    }
    println!("\n{total} processes: {services} in services, {kernel} kernel threads, {unknown} unknown");
    Ok(())
}

/// Sends one request to transom-init and returns the data lines of its reply.
fn request(req: &str) -> Result<String, Fail> {
    transom_config::procs::request(req).map_err(Fail::Error)
}

fn ago(since: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let s = now.saturating_sub(since);
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {}s", s / 60, s % 60),
        3600..86400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {}h", s / 86400, s % 86400 / 3600),
    }
}

fn service_table(data: &str) -> Result<(), Fail> {
    println!("{:<20} {:<10} {:>7} {:>8} {:<9} {:<28} SET IN", "SERVICE", "STATE", "PID", "RESTARTS", "SINCE", "LAST EVENT");
    for line in data.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 7 {
            continue;
        }
        let since = f[4].parse().map(ago).unwrap_or_default();
        println!("{:<20} {:<10} {:>7} {:>8} {:<9} {:<28} {}", f[0], f[1], f[2], f[3], since, f[5], f[6]);
    }
    Ok(())
}

fn show_log(name: &str, lines: usize) -> Result<(), Fail> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_@".contains(c)) {
        return Err(Fail::Usage(format!("'{name}' is not a service name")));
    }
    let candidates = [PathBuf::from(format!("/data/logs/{name}.log")), PathBuf::from(format!("/var/log/transom/{name}.log"))];
    let Some(path) = candidates.iter().find(|p| p.exists()) else {
        return Err(Fail::Error(format!("there is no log for '{name}' (looked in /data/logs and /var/log/transom)")));
    };
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let all: Vec<&str> = text.lines().collect();
    for l in &all[all.len().saturating_sub(lines)..] {
        println!("{l}");
    }
    Ok(())
}

/// Sends a change to transom-authd (with its prompt) and prints the result.
fn change(fields: &[&str]) -> Result<(), Fail> {
    let text = admin::authorise(fields)?;
    if !text.is_empty() {
        println!("{text}");
    }
    Ok(())
}

fn account_add(name: &str, opts: &[&str]) -> Result<(), Fail> {
    let mut role = "standard";
    let mut full = String::new();
    let mut i = 0;
    while i < opts.len() {
        match opts[i] {
            "--admin" => role = "administrator",
            "--limited" => role = "limited",
            "--name" if i + 1 < opts.len() => {
                full = opts[i + 1].to_string();
                i += 1;
            }
            o => return Err(Fail::Usage(format!("unknown option '{o}' for account add"))),
        }
        i += 1;
    }
    let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
    println!("Choose a password for {name} (at least 8 characters).");
    let pw = admin::new_password(&tty)?;
    change(&["account-add", name, role, &full, &pw])
}

/// `transom hardware-report [--measure] [--as-me] [FILE]`: as root when an
/// administrator approves (disk health, kernel messages, missing firmware
/// and power readings need it), saved to FILE as the person asking;
/// refused or cancelled, or with --as-me, it runs as them, leaving those
/// parts out.
fn hardware_report(rest: &[&str], problem: bool) -> Result<(), Fail> {
    use std::os::unix::process::CommandExt;
    let script = "/usr/lib/transom/hardware-report";
    let as_me = rest.contains(&"--as-me");
    let mut args: Vec<&str> = rest.iter().copied().filter(|a| *a != "--as-me").collect();
    if problem {
        if args.contains(&"--measure") {
            return Err(Fail::Usage("a problem report has no --measure (transom hardware-report --measure has)".into()));
        }
        args.insert(0, "--problem");
    }
    let kind = if problem { "problem-report" } else { "hardware-report" };
    if as_me || unsafe { libc::geteuid() } == 0 || args.iter().any(|a| *a == "-h" || *a == "--help") {
        let err = std::process::Command::new(script).args(&args).exec();
        return Err(Fail::Error(format!("hardware-report: {err}")));
    }
    if let Some(bad) = args.iter().find(|a| a.starts_with('-') && **a != "--measure" && **a != "--problem") {
        return Err(Fail::Error(format!("hardware-report: unknown option {bad}")));
    }
    let measure = args.contains(&"--measure");
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().to_string();
    let out = match args.iter().find(|a| !a.starts_with('-')) {
        Some(f) => std::path::PathBuf::from(f),
        None => {
            let now = std::process::Command::new("date").arg("+%Y%m%d-%H%M").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
            std::path::PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join(format!("{kind}-{host}-{now}.txt"))
        }
    };
    // Checked before asking, so an approval isn't wasted on a folder it can't write to.
    std::fs::OpenOptions::new().create(true).append(true).open(&out).map_err(|e| format!("hardware-report: can't write {}: {e}", out.display()))?;
    eprintln!("{}", if problem { "The full report needs an administrator (the system's logs, disk health, kernel messages). Without one, the report leaves those out." } else { "The full report needs an administrator (disk health, kernel messages, missing firmware). Without one, the report leaves those out." });
    let mut fields = vec![kind];
    if measure {
        fields.push("--measure");
        eprintln!("(With --measure, leave the computer alone for a minute or two after approving.)");
    }
    match admin::authorise(&fields) {
        Ok(mut text) => {
            // The person's own session log, which root's report can't name.
            if problem {
                if let Some(log) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::PathBuf::from(d).join("desktop.log")) {
                    if let Ok(t) = std::fs::read_to_string(&log) {
                        let lines: Vec<&str> = t.lines().collect();
                        text.push_str("\n== Desktop session log (last 200 lines) ==\n");
                        for l in &lines[lines.len().saturating_sub(200)..] {
                            text.push_str(l);
                            text.push('\n');
                        }
                    }
                }
            }
            std::fs::write(&out, &text).map_err(|e| format!("hardware-report: can't write {}: {e}", out.display()))?;
            print!("{text}");
            println!("\nSaved to {}", out.display());
            Ok(())
        }
        Err(e) => {
            eprintln!("Not as administrator ({e}): making the report as {}, without the parts only an administrator may read.\n", std::env::var("USER").unwrap_or_else(|_| "you".into()));
            let mut cmd = std::process::Command::new(script);
            if measure {
                cmd.arg("--measure");
            }
            if problem {
                cmd.arg("--problem");
            }
            let err = cmd.arg(&out).exec();
            Err(Fail::Error(format!("hardware-report: {err}")))
        }
    }
}

fn admin_shell() -> Result<(), Fail> {
    let (rows, cols) = transom_config::term::size(0).unwrap_or((24, 80));
    let term = std::env::var("TERM").unwrap_or_else(|_| "linux".into());
    let text = admin::authorise(&["shell", &term, &rows.to_string(), &cols.to_string()])?;
    println!("{text}");
    Ok(())
}

fn list_accounts() -> Result<(), Fail> {
    use transom_config::accounts::{self, Accounts};
    let (acc, problem) = Accounts::load(Path::new(accounts::DEFAULTS), Some(Path::new(accounts::ACCOUNTS))).map_err(|e| e.to_string())?;
    if let Some(p) = problem {
        println!("note: {} has a mistake, so nobody can sign in: {}", accounts::ACCOUNTS, p.error);
    }
    println!("{:<16} {:<20} {:>6}  FULL NAME", "ACCOUNT", "ROLE", "UID");
    for a in &acc.users {
        println!("{:<16} {:<20} {:>6}  {}", a.name, a.role.word(), a.uid, a.full_name);
    }
    if acc.live {
        println!("\nThis is a live session: no user accounts exist yet. Add one with: transom admin account add NAME --admin");
    }
    Ok(())
}

/// Prints a yescrypt hash of a password read from standard input (used when
/// building test disks and by the installer).
fn password_hash() -> Result<(), Fail> {
    let mut pw = String::new();
    std::io::stdin().read_line(&mut pw).map_err(|e| e.to_string())?;
    println!("{}", transom_config::password::hash(pw.trim_end_matches(['\n', '\r']))?);
    Ok(())
}

/// Writes the files generated from system.ini and prepares what the network
/// services need. Run by the 'generate' startup item (as root).
/// `transom nvidia select|load`: the startup items gpu-select and
/// gpu-driver (transom-config's nvidia.rs; docs/hardware.md).
fn nvidia_step(step: &str) -> Result<(), Fail> {
    if unsafe { libc::geteuid() } != 0 {
        return Err(Fail::Error("transom nvidia runs at start-up as root; 'transom gpus' shows what it chose".into()));
    }
    match step {
        "select" => transom_config::nvidia::select().map_err(Fail::Error),
        _ => {
            let (config, _) = load()?;
            transom_config::nvidia::load(config.graphics.nvidia).map_err(Fail::Error)
        }
    }
}

fn generate() -> Result<(), Fail> {
    use std::os::unix::fs::PermissionsExt;
    use transom_config::generate::{self, DIR};
    if unsafe { libc::geteuid() } != 0 {
        return Err(Fail::Error("transom generate runs at start-up as root; use 'transom firewall' or 'transom network' to look".into()));
    }
    let (config, warnings) = load()?;
    for w in &warnings {
        eprintln!("{w}");
    }
    std::fs::create_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?;
    for (name, text) in generate::all(&config) {
        let path = format!("{DIR}/{name}");
        if let Some(parent) = Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));
    }
    // Folders the services expect: (path, owner, mode).
    for (dir, owner, mode) in [
        ("/run/dbus", "root", 0o755),
        ("/var/lib/dbus", "root", 0o755),
        ("/var/lib/dhcpcd", "dhcpcd", 0o750),
        ("/var/lib/chrony", "chrony", 0o750),
        ("/run/chrony", "chrony", 0o750),
        // dhcpcd (sandboxed) may change only its run folder of these.
        ("/run/dhcpcd", "root", 0o755),
        // openresolv's state (R14: dhcpcd and the VPNs share it).
        ("/run/resolvconf", "root", 0o755),
        // Made here because the sandboxed avahi-daemon may change only it.
        ("/run/avahi-daemon", "avahi", 0o755),
        // And these because the sandboxed printing service may change only
        // them (its start script sets their groups and modes).
        ("/config/cups", "root", 0o755),
        ("/var/spool/cups", "root", 0o710),
        ("/var/cache/cups", "root", 0o755),
        ("/run/cups", "root", 0o755),
        ("/run/transom/cups", "root", 0o755),
        // The same for printers connected by USB (ipp-usb). Which port each
        // had is kept in memory only: they are found by name.
        ("/var/ipp-usb", "root", 0o755),
        ("/var/log/ipp-usb", "root", 0o755),
        // The File sharing role (Samba, sandboxed: it may change only these
        // and people's folders).
        ("/config/samba", "root", 0o700),
        ("/var/lib/samba", "root", 0o755),
        ("/var/lib/samba/private", "root", 0o700),
        ("/var/cache/samba", "root", 0o755),
        // Samba's helper processes (winbind's rpcd_*) want their log folder.
        ("/var/log/samba", "root", 0o755),
        ("/run/samba", "root", 0o755),
        // The update check (sandboxed) notes only here.
        ("/config/updates", "root", 0o755),
        ("/run/transom/updates", "root", 0o755),
        // Security (docs/security.md): the lists, changed only by the
        // sandboxed list service under its own account; the guard's state.
        ("/config/security", "root", 0o755),
        ("/config/security/lists", "seclists", 0o755),
        ("/config/wifi", "root", 0o700),
        ("/config/ssh", "root", 0o700),
    ] {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
        if let Some(u) = transom_config::lookup_user(owner) {
            let c = std::ffi::CString::new(dir).unwrap();
            unsafe { libc::chown(c.as_ptr(), u.uid, u.gid) };
        }
    }
    // The Web role (docs/roles.md): its state on the data disk (in memory
    // without one), owned by its account, and its folder: the default one,
    // C:\Users\Public\Website, made for anyone to put files in.
    let data_disk = std::fs::read_to_string("/proc/self/mountinfo").is_ok_and(|m| m.lines().any(|l| l.split(' ').nth(4) == Some("/data")));
    let web_data = if data_disk { generate::WEB_DATA } else { "/var/lib/roles/web" };
    if !data_disk {
        let path = format!("{DIR}/Caddyfile");
        std::fs::write(&path, generate::caddyfile(&config, web_data)).map_err(|e| format!("{path}: {e}"))?;
    }
    let chown = |dir: &str, owner: &str, group: Option<&str>| {
        let (Some(u), c) = (transom_config::lookup_user(owner), std::ffi::CString::new(dir).unwrap()) else { return };
        let gid = group.and_then(transom_config::lookup_group).unwrap_or(u.gid);
        unsafe { libc::chown(c.as_ptr(), u.uid, gid) };
    };
    let _ = std::fs::create_dir_all(web_data);
    let _ = std::fs::set_permissions(web_data, std::fs::Permissions::from_mode(0o700));
    chown(web_data, "web", None);
    if config.web.folder == transom_config::WEB_FOLDER && !Path::new(transom_config::WEB_FOLDER).exists() {
        let _ = std::fs::create_dir_all("/users/Public");
        let _ = std::fs::create_dir_all(transom_config::WEB_FOLDER);
        let _ = std::fs::set_permissions(transom_config::WEB_FOLDER, std::fs::Permissions::from_mode(0o2775));
        chown(transom_config::WEB_FOLDER, "root", Some("users"));
    }
    // Quill Server Pages (docs/qsp.md): the sites' data folder, which only
    // the Web role's account and the people who make the site may change.
    if config.web.pages && Path::new(&config.web.folder).is_dir() {
        let data = format!("{}/App_Data", config.web.folder);
        if !Path::new(&data).exists() {
            let _ = std::fs::create_dir(&data);
            let _ = std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o2770));
            chown(&data, "web", Some("users"));
        }
    }
    // The DNS servers file /etc/resolv.conf points to, made empty if it
    // isn't there: dhcpcd's scripts (sandboxed) may only write into it.
    if !Path::new("/run/transom/resolv.conf").exists() {
        // openresolv's mark (R14): it writes only over a file it made, and
        // dhcpcd and the VPNs give it their DNS servers.
        let _ = std::fs::write("/run/transom/resolv.conf", "# Generated by resolvconf\n");
        let _ = std::fs::set_permissions("/run/transom/resolv.conf", std::fs::Permissions::from_mode(0o644));
    }
    // The time zone: /etc/localtime points here, and this to the zone.
    {
        let zone = format!("/usr/share/zoneinfo/{}", config.system.timezone);
        let zone = if Path::new(&zone).is_file() { zone } else { "/usr/share/zoneinfo/UTC".to_string() };
        let link = format!("{DIR}/localtime");
        let _ = std::fs::remove_file(&link);
        let _ = std::os::unix::fs::symlink(&zone, &link);
    }
    // The live disc offers to install itself (docs/updates.md): its start
    // menu entry exists only there.
    if transom_config::updates::running_slot().is_none() && Path::new("/run/medium/transom/manifest.ini").exists() {
        let dir = "/run/transom/share/applications";
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(
            format!("{dir}/transom-installer.desktop"),
            "[Desktop Entry]\nType=Application\nName=Install Transom\nComment=Put Transom on this computer's disk\nExec=transom-installer\nIcon=transom-installer\nCategories=System;\nKeywords=install;setup;disk;\n",
        );
    }
    // A machine ID that stays the same across starts (on the data disk).
    let id = std::fs::read_to_string("/config/machine-id").ok().map(|s| s.trim().to_string()).filter(|s| s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit()));
    let id = match id {
        Some(i) => i,
        None => {
            let mut b = [0u8; 16];
            std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
            let i: String = b.iter().map(|x| format!("{x:02x}")).collect();
            let _ = std::fs::write("/config/machine-id", format!("{i}\n"));
            i
        }
    };
    for f in ["/run/transom/machine-id", "/var/lib/dbus/machine-id"] {
        std::fs::write(f, format!("{id}\n")).map_err(|e| format!("{f}: {e}"))?;
    }
    // Every user may ping without a setuid program (ICMP sockets).
    let _ = std::fs::write("/proc/sys/net/ipv4/ping_group_range", "0 2147483647");
    println!("wrote {DIR}: {}", generate::all(&config).iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "));
    Ok(())
}

/// `transom update`: the running system and its slots (docs/updates.md).
fn show_update() -> Result<(), Fail> {
    use transom_config::updates;
    let Some(slot) = updates::running_slot() else {
        println!("This is the live disc: updates are for installed systems (transom admin install DISK).");
        return Ok(());
    };
    let env = updates::grubenv_parse(&std::fs::read_to_string(updates::GRUBENV).unwrap_or_default());
    let get = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str()).unwrap_or("");
    for s in ["A", "B"] {
        let m = std::fs::read_to_string(format!("{}/transom/{s}/manifest.ini", updates::MEDIUM)).ok().and_then(|t| updates::Manifest::parse(&t).ok());
        let what = m.map_or("empty".to_string(), |m| format!("Transom {} (serial {})", m.version, m.serial));
        let mut notes = Vec::new();
        if s == slot {
            notes.push("running");
        }
        if get("good_slot") == s || (get("good_slot").is_empty() && s == "A") {
            notes.push(if get("next_slot").is_empty() { "starts next" } else { "comes back if the update can't start" });
        }
        if get("next_slot") == s {
            notes.push("an update: tried at the next restart");
        }
        println!("  slot {s}: {what}{}", if notes.is_empty() { String::new() } else { format!("  ({})", notes.join(", ")) });
    }
    Ok(())
}

/// `transom update check`: is there a newer, properly signed update at
/// [updates] url? With --if-due (the update-check service at start-up),
/// only when the [updates] check interval has passed, and the result is
/// noted for the desktop.
/// Where an update comes from, as authd takes it: an http(s) address as it
/// is, anything else as the real folder. A drive-letter path (E:\transom-update,
/// as File Explorer shows it), a real path, or a file:// address (the form
/// [updates] url takes, so the "update available" note's command works).
fn update_source(source: &str) -> Result<String, Fail> {
    let s = source.trim();
    if s.starts_with("https://") || s.starts_with("http://") {
        return Ok(s.to_string());
    }
    let path = match file_url_path(s) {
        Some(p) => p,
        None if s.contains("://") => return Err(Fail::Error(format!("{s}: an update comes from a folder, an https:// address or a file:// address"))),
        None => s.to_string(),
    };
    let local = transom_config::drives::from_windows(&path, &transom_config::drives::list()).unwrap_or_else(|| std::path::PathBuf::from(&path));
    let full = std::fs::canonicalize(&local).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Fail::Error(format!("{s}: there is no such folder ({} isn't there; 'transom drives' lists the drives)", local.display())),
        _ => Fail::Error(format!("{s}: {e}")),
    })?;
    Ok(full.display().to_string())
}

/// The path in a file:// address (file:///volumes/E/x, file:///E:/x,
/// file://localhost/...), or None for anything else.
fn file_url_path(s: &str) -> Option<String> {
    let rest = s.strip_prefix("file://")?;
    let rest = percent_decode(rest.strip_prefix("localhost").unwrap_or(rest));
    let b = rest.as_bytes();
    Some(if b.len() >= 3 && b[0] == b'/' && b[2] == b':' { rest[1..].to_string() } else { rest })
}

/// %XX escapes decoded, as a file:// address writes spaces (%20) and the like.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The update-check service (R15): looks when [updates] says it is due,
/// while the computer is on, and with `install = auto` has authd install
/// what it found (into the spare slot, ready at the next restart). Wakes
/// once an hour, and ends when a setting changes: started again, it can read
/// the new ones (SettingsStamp).
fn update_service() -> Result<(), Fail> {
    let stamp = transom_config::SettingsStamp::now();
    // A settings file with a mistake is ignored: say so in the log.
    for w in load()?.1 {
        eprintln!("{w}");
    }
    loop {
        if stamp.changed() {
            return Ok(());
        }
        if let Err(Fail::Error(e)) = check_update(true) {
            eprintln!("update check: {e}");
        }
        let auto = load().map(|(c, _)| c.updates.auto).unwrap_or(false);
        if auto && std::path::Path::new(transom_config::updates::AVAILABLE).exists() {
            match update_auto() {
                Ok(m) if !m.is_empty() => println!("{m}"),
                Ok(_) => {}
                Err(e) => eprintln!("installing the update: {e}"),
            }
        }
        if stamp.wait(std::time::Duration::from_secs(3600)) {
            return Ok(());
        }
    }
}

/// Asks authd to install the update found (no prompt: the service is
/// root's, and [updates] install = auto said so).
fn update_auto() -> Result<String, String> {
    use std::io::BufReader;
    use transom_config::proto;
    let conn = std::os::unix::net::UnixStream::connect(proto::SOCKET).map_err(|e| format!("the authorisation service: {e}"))?;
    proto::send(&conn, &["update-auto"]).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(&conn);
    let reply = proto::recv(&mut r).map_err(|e| e.to_string())?.ok_or("authd closed the connection")?;
    match reply.first().map(String::as_str) {
        Some("ok") => Ok(reply.get(1).cloned().unwrap_or_default()),
        _ => Err(reply.get(1).cloned().unwrap_or_else(|| "refused".into())),
    }
}

fn check_update(if_due: bool) -> Result<(), Fail> {
    use transom_config::updates;
    let (config, _) = load()?;
    let Some(slot) = updates::running_slot() else {
        if !if_due {
            println!("This is the live disc: updates are for installed systems.");
        }
        return Ok(());
    };
    let Some(url) = config.updates.url.clone() else {
        if !if_due {
            println!("No [updates] url is set, so there is nowhere to look.");
        }
        return Ok(());
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if if_due {
        let last: u64 = std::fs::read_to_string(updates::LAST_CHECK).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        if config.updates.every_days == 0 || now < last + config.updates.every_days * 86400 {
            return Ok(());
        }
    }
    let fetch = |name: &str| -> Result<String, Fail> {
        let out = std::process::Command::new("/usr/bin/curl")
            .args(["-fsSL", "--proto", "=https,file", "--retry", "6", "--retry-connrefused", "--retry-delay", "10", "--max-time", "120", &format!("{url}/{name}")])
            .output()
            .map_err(|e| Fail::Error(format!("curl: {e}")))?;
        if !out.status.success() {
            return Err(Fail::Error(format!("{url}/{name} couldn't be fetched: {}", String::from_utf8_lossy(&out.stderr).trim())));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let text = fetch("manifest.ini")?;
    let sig = fetch("manifest.sig")?;
    let key = updates::verify(text.as_bytes(), &sig, std::path::Path::new(updates::KEYS)).map_err(Fail::Error)?;
    let new = updates::Manifest::parse(&text).map_err(Fail::Error)?;
    let current = std::fs::read_to_string(format!("{}/transom/{slot}/manifest.ini", updates::MEDIUM)).ok().and_then(|t| updates::Manifest::parse(&t).ok());
    if let Some(c) = &current {
        new.is_for(c).map_err(Fail::Error)?;
    }
    let current = current.map_or(0, |m| m.serial);
    if if_due {
        if let Some(dir) = std::path::Path::new(updates::LAST_CHECK).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(updates::LAST_CHECK, format!("{now}\n"));
    }
    if new.serial > current {
        if config.updates.auto {
            println!("An update is available: Transom {} (serial {}, signed by {key}); it is installed automatically ([updates] install = auto), or now: transom admin update install {url}", new.version, new.serial);
        } else {
            println!("An update is available: Transom {} (serial {}, signed by {key}). Install it: transom admin update install {url}", new.version, new.serial);
        }
        if if_due {
            let _ = std::fs::create_dir_all("/run/transom/updates");
            let _ = std::fs::write(updates::AVAILABLE, format!("version = {}\nserial = {}\nurl = {url}\n", new.version, new.serial));
        }
    } else {
        println!("Transom is up to date (serial {current}).");
        let _ = std::fs::remove_file(updates::AVAILABLE);
    }
    Ok(())
}

fn show_firewall() -> Result<(), Fail> {
    let (config, warnings) = load()?;
    for w in &warnings {
        println!("note: {w}");
    }
    println!("Incoming connections are blocked unless listed here. Outgoing connections are open.\n");
    let ports = transom_config::generate::open_ports(&config);
    if ports.is_empty() {
        println!("Nothing is allowed in.");
    }
    for p in &ports {
        println!("  {:<18} {}{}", p.spec(), p.why, if p.local { " (home network only)" } else { "" });
    }
    for p in transom_config::generate::answer_ports(&config) {
        println!("  {:<18} {} (home network only)", format!("from {}", p.spec()), p.why);
    }
    println!("\n  ping: {}", if config.firewall.ping { "answered ([firewall] ping = yes)" } else { "not answered" });
    println!("\nThe rules in use: {}/firewall.nft", transom_config::generate::DIR);
    Ok(())
}

/// The printers, as Settings' Printers page lists them.
fn show_printers() -> Result<(), Fail> {
    let list = transom_config::printers::list();
    if list.is_empty() {
        println!("No printers: none added, and none found on the network (is [startup] discovery on?).");
        return Ok(());
    }
    for p in &list {
        let kind = if p.added { "added" } else { "found" };
        println!("{}{}  ({kind}) {}", p.name, if p.default { " (default)" } else { "" }, p.status());
        if !p.info.is_empty() && p.info != p.name {
            println!("    {}", p.info);
        }
        if !p.location.is_empty() {
            println!("    Location: {}", p.location);
        }
        println!("    Address: {}", p.address());
    }
    Ok(())
}

fn show_network() -> Result<(), Fail> {
    let (config, _) = load()?;
    println!("Interfaces:");
    let out = std::process::Command::new("/usr/bin/ip").args(["-brief", "address"]).output();
    match out {
        Ok(o) => print!("{}", String::from_utf8_lossy(&o.stdout)),
        Err(e) => println!("  (ip: {e})"),
    }
    let routes = std::process::Command::new("/usr/bin/ip").args(["route", "show", "default"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    println!("\nDefault route: {}", routes.lines().next().unwrap_or("none"));
    let resolv = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    let dns: Vec<&str> = resolv.lines().filter_map(|l| l.strip_prefix("nameserver ")).collect();
    let source = if config.network.dns.is_empty() { "from DHCP" } else { "from [network] dns" };
    println!("DNS servers ({source}): {}", if dns.is_empty() { "none yet".to_string() } else { dns.join(", ") });
    println!("Time servers: {}", config.network.time_servers.join(", "));
    Ok(())
}

/// `transom scripts check FILE [--stdin]` (R13, docs/quill.md): whether a
/// script may run for the person asking, under [scripts]; with --stdin,
/// the text Quill is about to run (checked, not the file on disk). Every
/// run checked is logged by authd. Exit 1 with the reason when it may not.
fn scripts_check(file: &str, stdin: bool) -> Result<(), Fail> {
    use std::io::Read;
    // The text first, whatever the answer: Quill writes all of it.
    let mut given = Vec::new();
    if stdin {
        std::io::stdin().read_to_end(&mut given).map_err(|e| e.to_string())?;
    }
    let s = transom_config::scripts();
    let uid = unsafe { libc::getuid() };
    let applies = uid != 0 && match s.mode {
        transom_config::ScriptMode::Open => false,
        transom_config::ScriptMode::Limited => transom_config::accounts::is_limited(uid),
        transom_config::ScriptMode::Locked => true,
    };
    if !applies {
        return Ok(());
    }
    let disk = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let text = if stdin { given } else { disk.clone() };
    let real = std::fs::canonicalize(file).map_err(|e| format!("{file}: {e}"))?;
    let approved = s.approved_folders.iter().filter_map(|f| std::fs::canonicalize(f).ok()).find(|f| real.starts_with(f));
    let verdict = if approved.is_some() && text == disk {
        Ok(format!("allowed (approved folder {})", approved.unwrap().display()))
    } else {
        let sig = std::fs::read_to_string(format!("{file}.sig")).unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("transom-script-keys-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for (i, k) in s.trusted_keys.iter().enumerate() {
            let _ = std::fs::write(dir.join(format!("key{i}.pub")), format!("{k}\n"));
        }
        let r = transom_config::updates::verify(&text, sig.trim(), &dir);
        let _ = std::fs::remove_dir_all(&dir);
        match r {
            Ok(name) => Ok(format!("allowed (signed by {})", s.trusted_keys.get(name.trim_start_matches("key").parse::<usize>().unwrap_or(0)).map(|k| &k[..16]).unwrap_or("a trusted key"))),
            Err(_) => Err("refused: not signed by a trusted key, nor unchanged in an approved folder".to_string()),
        }
    };
    let (logged, ok) = match &verdict {
        Ok(t) => (t.clone(), true),
        Err(t) => (t.clone(), false),
    };
    let _ = admin::tell(&["script-run", &real.to_string_lossy(), &logged]);
    if ok {
        Ok(())
    } else {
        Err(Fail::Error(format!("{} isn't allowed to run: scripts on this computer must be signed by a trusted publisher or kept in a folder an administrator approved ([scripts] in system.ini). Ask IT.", real.display())))
    }
}

/// `transom net`: the person's network drives.
fn net_list() -> Result<(), Fail> {
    let mine: Vec<_> = transom_config::drives::list().into_iter().filter(|d| d.network.is_some()).collect();
    if mine.is_empty() {
        println!("No network drives (transom net use //server/share).");
    }
    for d in mine {
        println!("{}:  {}", d.letter, d.network.map(|n| n.unc).unwrap_or_default());
    }
    Ok(())
}

/// `transom net use [L:] //server/share [--user NAME]`: a network drive,
/// with the person's domain sign-in (Kerberos) or a name and password.
fn net_use(args: &[&str]) -> Result<(), Fail> {
    let (mut letter, mut unc, mut user) = ("*".to_string(), None, None);
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--user" if i + 1 < args.len() => {
                user = Some(args[i + 1].to_string());
                i += 1;
            }
            a if a.len() == 2 && a.ends_with(':') => letter = a[..1].to_ascii_uppercase(),
            a if a.starts_with("\\\\") || a.starts_with("//") => unc = Some(a.to_string()),
            a => return Err(Fail::Usage(format!("unknown argument '{a}' for net use"))),
        }
        i += 1;
    }
    let unc = unc.ok_or_else(|| Fail::Usage("net use needs a share, like \\\\server\\share".into()))?;
    let (name, domain, pw) = match user {
        Some(u) => {
            let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
            let pw = transom_config::term::prompt(&tty, &format!("Password for {u}: "), false).map_err(|e| e.to_string())?.unwrap_or_default();
            let (d, n) = u.split_once('\\').map_or((String::new(), u.clone()), |(d, n)| (d.to_string(), n.to_string()));
            (n, d, pw.trim_end_matches(['\n', '\r']).to_string())
        }
        None => (String::new(), String::new(), String::new()),
    };
    let l = admin::ask_plain(&["net-mount", &letter, &unc, &name, &domain, &pw])?;
    println!("{l}: is {unc}");
    Ok(())
}

/// A domain administrator's password, asked at the terminal (it goes to
/// authd with the request, never on a command line).
/// `transom vpn`: the VPNs set up here and how each is (R14).
fn vpn_list() -> Result<(), Fail> {
    let text = admin::ask_plain(&["vpn-status"])?;
    if text.trim().is_empty() {
        println!("No VPNs are set up (an administrator adds one: transom admin vpn add NAME --type wireguard --file wg.conf).");
        return Ok(());
    }
    for line in text.lines() {
        let f: Vec<&str> = line.splitn(3, '\t').collect();
        if let [name, kind, state] = f.as_slice() {
            let title = transom_config::vpn::Kind::parse(kind).map(|k| k.title()).unwrap_or(kind);
            println!("{name:<16} {title:<12} {state}");
        }
    }
    Ok(())
}

/// `transom vpn connect NAME [--user U]`: the password is asked for the
/// ones that need one (IKEv2, OpenConnect, an OpenVPN profile that says so).
fn vpn_connect(name: &str, user: Option<&str>) -> Result<(), Fail> {
    let v = transom_config::vpn::list().into_iter().find(|v| v.name.eq_ignore_ascii_case(name)).ok_or_else(|| Fail::Error(format!("there is no VPN called '{name}' (transom vpn lists them)")))?;
    let user = user.map(str::to_string).or_else(|| v.user.clone());
    let needs = v.asks_password() || (v.kind == transom_config::vpn::Kind::OpenVpn && user.is_some());
    let r = if needs {
        let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
        let user = match user {
            Some(u) => u,
            None => transom_config::term::prompt(&tty, "Name: ", true).map_err(|e| e.to_string())?.unwrap_or_default().trim().to_string(),
        };
        let pw = transom_config::term::prompt(&tty, &format!("Password for {user} on {}: ", v.name), false).map_err(|e| e.to_string())?.unwrap_or_default();
        admin::ask_plain(&["vpn-connect", &v.name, &user, pw.trim_end_matches(['\n', '\r'])])
    } else {
        admin::ask_plain(&["vpn-connect", &v.name])
    };
    println!("{}", r?);
    Ok(())
}

/// `transom admin vpn add NAME --type T [--file F] [--server S] [--user U]
/// [--protocol P] [--remote-id R]` (R14).
fn vpn_add(name: &str, args: &[&str]) -> Result<(), Fail> {
    let mut opt = std::collections::HashMap::new();
    let mut i = 0;
    while i < args.len() {
        match (args[i], args.get(i + 1)) {
            (k @ ("--type" | "--file" | "--server" | "--user" | "--protocol" | "--remote-id"), Some(v)) => {
                opt.insert(k.trim_start_matches("--"), v.to_string());
                i += 2;
            }
            (a, _) => return Err(Fail::Usage(format!("unknown argument '{a}' for vpn add"))),
        }
    }
    let kind = opt.get("type").cloned().ok_or_else(|| Fail::Usage("vpn add needs --type (wireguard, openvpn, ikev2 or openconnect)".into()))?;
    let file = match opt.get("file") {
        Some(f) => std::fs::read_to_string(f).map_err(|e| Fail::Error(format!("{f}: {e}")))?,
        None => String::new(),
    };
    let g = |k: &str| opt.get(k).cloned().unwrap_or_default();
    change(&["vpn-add", name, &kind, &g("server"), &g("user"), &g("protocol"), &g("remote-id"), &file])
}

fn domain_password(user: &str) -> Result<String, Fail> {
    let tty = transom_config::term::open_tty().map_err(|e| e.to_string())?;
    match transom_config::term::prompt(&tty, &format!("Domain password for {user}: "), false).map_err(|e| e.to_string())? {
        Some(p) if !p.trim_end_matches(['\n', '\r']).is_empty() => Ok(p.trim_end_matches(['\n', '\r']).to_string()),
        _ => Err(Fail::Error("no password given".into())),
    }
}

/// `transom domain`: the domain, its groups' roles here, and whether
/// domain sign-in (winbind) is reaching a domain controller.
fn domain_status() -> Result<(), Fail> {
    let d = transom_config::domain();
    let Some(name) = d.name.clone().filter(|_| d.joined()) else {
        println!("This computer isn't in a domain (transom admin domain join corp.example.com --user ADMIN).");
        return Ok(());
    };
    println!("Domain:          {name} ({})", d.workgroup.as_deref().unwrap_or(""));
    println!("Administrators:  members of {}", d.administrators.join(", "));
    println!("Standard:        {}", if d.standard.is_empty() { "(no group: set [domain] standard)".to_string() } else { format!("members of {}", d.standard.join(", ")) });
    println!("Limited:         every other domain user");
    println!("Offline sign-in: {}", if d.offline { "yes (the last good password, when no domain controller answers)" } else { "no" });
    let ping = std::process::Command::new("/usr/bin/wbinfo").arg("--ping-dc").output();
    let state = match ping {
        Ok(o) if o.status.success() => "reaching a domain controller".to_string(),
        Ok(o) => format!("no domain controller answers ({})", String::from_utf8_lossy(&o.stdout).lines().chain(String::from_utf8_lossy(&o.stderr).lines()).last().unwrap_or("").trim()),
        Err(e) => format!("winbind's tool isn't there: {e}"),
    };
    println!("Domain sign-in:  {state}");
    Ok(())
}

/// `transom drives approved`: the internal disks approved on this computer
/// (/config/drives.ini [approved]), each as `transom admin drive forget`
/// names it.
fn approved_drives() -> Result<(), Fail> {
    let list = transom_config::drives::approved();
    if list.is_empty() {
        println!("No internal disk is approved yet.");
    }
    for (id, what) in list {
        println!("{id}  {what}");
    }
    Ok(())
}

fn drives() -> Result<(), Fail> {
    println!("{:<6} {:<24} {:<8} {:>10} {:>10}  PATH", "DRIVE", "LABEL", "TYPE", "SIZE", "FREE");
    for d in transom_config::drives::list() {
        let gb = |b: u64| format!("{:.1} GB", b as f64 / 1e9);
        let mut path = d.path.as_ref().map_or("/users, /apps, /config".to_string(), |p| p.display().to_string());
        if d.unlocked {
            path += " (BitLocker, unlocked)";
        }
        if d.readonly {
            path += " (read-only)";
        }
        println!("{:<6} {:<24} {:<8} {:>10} {:>10}  {path}", format!("{}:", d.letter), d.label, if d.letter == 'C' { "ext4" } else { &d.fs }, gb(d.size), gb(d.free));
    }
    // Not mounted: waiting to be opened (transom mount E), or BitLocker.
    for d in transom_config::drives::waiting() {
        let why = if d.approval {
            format!("(a disk not approved yet, {}: transom mount to approve it)", d.disk)
        } else if d.locked {
            "(locked by BitLocker: transom unlock to open it)".into()
        } else {
            "(not opened: transom mount to open it)".into()
        };
        println!("{:<6} {:<24} {:<8} {:>10} {:>10}  {why}", format!("{}:", d.letter), d.label, d.fs, "-", "-");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls() {
        assert_eq!(file_url_path("file:///volumes/D/transom-update").as_deref(), Some("/volumes/D/transom-update"));
        assert_eq!(file_url_path("file:///D:/transom-update").as_deref(), Some("D:/transom-update"));
        assert_eq!(file_url_path("file://localhost/volumes/E/my%20update").as_deref(), Some("/volumes/E/my update"));
        assert_eq!(file_url_path("D:\\transom-update"), None);
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("a%2"), "a%2");
    }
}

/// Quill Server Pages' ready-made sites (in the quill package).
const WEB_TEMPLATES: [(&str, &str); 2] = [
    ("blog", "posts by the blog's writers, newest first, with comments from visitors"),
    ("board", "a bulletin board: topics and replies by members who join"),
];
const WEB_TEMPLATE_DIR: &str = "/usr/lib/quill/pages-templates";

/// `transom web new-site NAME [FOLDER]`: copies a ready-made site into the
/// Web role's folder (or a folder inside it), keeping any file already there.
fn web_new_site(name: &str, folder: Option<&str>) -> Result<(), Fail> {
    if !WEB_TEMPLATES.iter().any(|(n, _)| *n == name) {
        return Err(Fail::Error(format!("there is no ready-made site '{name}': transom web new-site lists them")));
    }
    let (config, _) = load()?;
    let mut dest = std::path::PathBuf::from(&config.web.folder);
    if let Some(f) = folder {
        let rel = f.replace('\\', "/");
        if rel.split('/').any(|p| p == ".." ) || rel.starts_with('/') {
            return Err(Fail::Error(format!("{f}: give a folder inside the site's folder ({})", config.web.folder)));
        }
        dest.push(rel.trim_matches('/'));
    }
    let src = Path::new(WEB_TEMPLATE_DIR).join(name);
    let mut copied = 0;
    let mut kept = Vec::new();
    let entries = std::fs::read_dir(&src).map_err(|e| Fail::Error(format!("{}: {e}", src.display())))?;
    std::fs::create_dir_all(&dest).map_err(|e| Fail::Error(format!("{}: {e}", dest.display())))?;
    for e in entries.flatten() {
        let to = dest.join(e.file_name());
        if to.exists() {
            kept.push(e.file_name().to_string_lossy().to_string());
            continue;
        }
        std::fs::copy(e.path(), &to).map_err(|err| Fail::Error(format!("{}: {err}", to.display())))?;
        copied += 1;
    }
    println!("The {name} site: {copied} files copied into {}.", dest.display());
    if !kept.is_empty() {
        println!("Kept as they were (already there): {}.", kept.join(", "));
    }
    if !config.web.pages || config.starts("web").is_none() {
        println!("Its pages run once the Web role and its pages are on (as an administrator):");
        println!("  transom admin config set startup web yes");
        println!("  transom admin config set roles.web pages yes");
        println!("then restart the computer (docs/qsp.md).");
    } else if folder.is_some() {
        println!("Note: its links lead to the site's top (/), so it works best in the site's folder itself.");
    }
    Ok(())
}

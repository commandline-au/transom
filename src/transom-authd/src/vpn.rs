//! VPN connections for the person at the computer (R14; docs/network.md,
//! VPN): authd runs the VPN client as root for whoever asks (`vpn-connect
//! NAME [USER PASSWORD]`, any signed-in account, as Windows lets any user
//! connect a VPN set up for the computer) and keeps its state in
//! /run/transom/vpn (transom_config::vpn). The DNS servers a VPN gives
//! reach /run/transom/resolv.conf through openresolv, which dhcpcd shares.
//!
//! - WireGuard: `wg-quick up` on the configuration file (the interface is
//!   named after the connection).
//! - OpenVPN: the profile, run as a daemon, connected once its log says so;
//!   its DNS through Transom's vpn-dns script.
//! - OpenConnect: the server, its kind and the password on its input; its
//!   routes and DNS through vpnc-script.
//! - IKEv2: strongSwan's charon (started when first needed), the
//!   connection loaded from a file made here (EAP name and password, the
//!   server's certificate authority if one was given) and initiated.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use transom_config::vpn::{self, Kind, Vpn};

const DNS_SCRIPT: &str = "/usr/lib/transom/vpn-dns";
const VPNC_SCRIPT: &str = "/etc/vpnc/vpnc-script";
const CHARON: &str = "/usr/lib/strongswan/charon";
const VICI: &str = "/run/charon.vici";

fn run_dir() -> PathBuf {
    let d = PathBuf::from(vpn::RUN);
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o755));
    d
}

fn set_state(name: &str, state: &str) {
    let p = run_dir().join(format!("{name}.state"));
    let _ = std::fs::write(&p, format!("{state}\n"));
}

/// A file only root can read (a password for the client).
fn secret_file(path: &Path, text: &str) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

fn output_error(o: &std::process::Output) -> String {
    let text = format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout));
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it failed").trim().to_string()
}

fn find(name: &str) -> Result<Vpn, String> {
    vpn::list().into_iter().find(|v| v.name.eq_ignore_ascii_case(name)).ok_or_else(|| format!("there is no VPN called '{name}' (transom vpn lists them)"))
}

/// Connects; returns how it went, in words.
pub fn connect(name: &str, user: Option<&str>, password: Option<&str>) -> Result<String, String> {
    let v = find(name)?;
    if matches!(v.state(), vpn::State::Connected | vpn::State::Connecting) {
        return Ok(format!("{} is connected already", v.name));
    }
    let user = user.map(str::to_string).or_else(|| v.user.clone());
    if v.kind.asks_password() && (user.is_none() || password.is_none()) {
        return Err(format!("{} needs a name and password", v.name));
    }
    set_state(&v.name, "connecting");
    let r = match v.kind {
        Kind::WireGuard => wireguard_up(&v),
        Kind::OpenVpn => openvpn_up(&v, user.as_deref(), password),
        Kind::OpenConnect => openconnect_up(&v, user.as_deref().unwrap_or_default(), password.unwrap_or_default()),
        Kind::Ikev2 => ikev2_up(&v, user.as_deref().unwrap_or_default(), password.unwrap_or_default()),
    };
    match &r {
        Ok(_) => set_state(&v.name, "connected"),
        Err(e) => set_state(&v.name, &format!("failed: {e}")),
    }
    r.map(|_| format!("{} is connected", v.name))
}

pub fn disconnect(name: &str) -> Result<String, String> {
    let v = find(name)?;
    match v.kind {
        Kind::WireGuard => {
            let _ = Command::new("wg-quick").args(["down"]).arg(v.file()).stdin(Stdio::null()).output();
        }
        Kind::OpenVpn | Kind::OpenConnect => stop_pid(&run_dir().join(format!("{}.pid", v.name))),
        Kind::Ikev2 => {
            let _ = Command::new("swanctl").args(["--terminate", "--ike", &v.name, "--timeout", "10"]).stdin(Stdio::null()).output();
        }
    }
    for ext in ["state", "creds", "swanctl.conf"] {
        let _ = std::fs::remove_file(run_dir().join(format!("{}.{ext}", v.name)));
    }
    Ok(format!("{} is disconnected", v.name))
}

fn stop_pid(pidfile: &Path) {
    if let Some(pid) = std::fs::read_to_string(pidfile).ok().and_then(|t| t.trim().parse::<i32>().ok()) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
        for _ in 0..50 {
            if unsafe { libc::kill(pid, 0) } != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = std::fs::remove_file(pidfile);
}

fn wireguard_up(v: &Vpn) -> Result<(), String> {
    let o = Command::new("wg-quick").arg("up").arg(v.file()).stdin(Stdio::null()).output().map_err(|e| format!("wg-quick: {e}"))?;
    if o.status.success() { Ok(()) } else { Err(output_error(&o)) }
}

fn openvpn_up(v: &Vpn, user: Option<&str>, password: Option<&str>) -> Result<(), String> {
    let dir = run_dir();
    let log = dir.join(format!("{}.log", v.name));
    let _ = std::fs::remove_file(&log);
    let mut c = Command::new("openvpn");
    c.arg("--config").arg(v.file());
    c.args(["--daemon", &format!("transom-vpn-{}", v.name), "--writepid"]).arg(dir.join(format!("{}.pid", v.name)));
    c.arg("--log").arg(&log);
    c.args(["--script-security", "2", "--up", DNS_SCRIPT, "--down", DNS_SCRIPT, "--down-pre", "--auth-nocache"]);
    if let (Some(u), Some(p)) = (user, password) {
        let creds = dir.join(format!("{}.creds", v.name));
        secret_file(&creds, &format!("{u}\n{p}\n"))?;
        c.arg("--auth-user-pass").arg(&creds);
    }
    let o = c.stdin(Stdio::null()).output().map_err(|e| format!("openvpn: {e}"))?;
    if !o.status.success() {
        return Err(output_error(&o));
    }
    // Connected when its log says so (a minute at most).
    let until = Instant::now() + Duration::from_secs(60);
    while Instant::now() < until {
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if text.contains("Initialization Sequence Completed") {
            let _ = std::fs::remove_file(dir.join(format!("{}.creds", v.name)));
            return Ok(());
        }
        if let Some(l) = text.lines().rev().find(|l| l.contains("AUTH_FAILED") || l.contains("Exiting due to fatal error") || l.contains("Options error")) {
            stop_pid(&dir.join(format!("{}.pid", v.name)));
            return Err(if l.contains("AUTH_FAILED") { "the name or password wasn't accepted".into() } else { l.split_once(' ').map(|x| x.1).unwrap_or(l).trim().to_string() });
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    stop_pid(&dir.join(format!("{}.pid", v.name)));
    Err("the server didn't answer within a minute".into())
}

fn openconnect_up(v: &Vpn, user: &str, password: &str) -> Result<(), String> {
    let dir = run_dir();
    let mut c = Command::new("openconnect");
    c.args(["--background", "--non-inter", "--passwd-on-stdin", "--script", VPNC_SCRIPT, "--interface", &v.name]);
    c.arg("--pid-file").arg(dir.join(format!("{}.pid", v.name)));
    c.args(["--protocol", v.protocol.as_deref().unwrap_or("anyconnect"), "--user", user]);
    if v.file().exists() {
        c.arg("--cafile").arg(v.file());
    }
    c.arg(v.server.as_deref().unwrap_or_default());
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("openconnect: {e}"))?;
    if let Some(mut i) = child.stdin.take() {
        let _ = writeln!(i, "{password}");
    }
    // It goes to the background once connected (or ends, failing).
    let o = child.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(output_error(&o)) }
}

/// A value for strongSwan's configuration, quoted.
fn swan_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn ikev2_up(v: &Vpn, user: &str, password: &str) -> Result<(), String> {
    let dir = run_dir();
    // charon, started when first needed (it stays, holding no connection).
    if !Path::new(VICI).exists() {
        let mut c = Command::new(CHARON);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut c, || {
                libc::setsid();
                Ok(())
            });
        }
        c.spawn().map_err(|e| format!("strongSwan: {e}"))?;
        for _ in 0..50 {
            if Path::new(VICI).exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let server = v.server.clone().unwrap_or_default();
    let ca = if v.file().exists() { format!("            cacerts = {}\n", v.file().display()) } else { String::new() };
    let conf = format!(
        "connections {{\n    {n} {{\n        version = 2\n        remote_addrs = {server}\n        vips = 0.0.0.0,::\n        local {{\n            auth = eap-mschapv2\n            eap_id = {user}\n        }}\n        remote {{\n            auth = pubkey\n            id = {rid}\n{ca}        }}\n        children {{\n            {n} {{\n                remote_ts = 0.0.0.0/0,::/0\n            }}\n        }}\n    }}\n}}\nsecrets {{\n    eap-{n} {{\n        id = {user}\n        secret = {secret}\n    }}\n}}\n",
        n = v.name,
        user = swan_quote(user),
        rid = swan_quote(v.remote_id.as_deref().unwrap_or(&server)),
        secret = swan_quote(password),
    );
    let file = dir.join(format!("{}.swanctl.conf", v.name));
    secret_file(&file, &conf)?;
    let load = Command::new("swanctl").args(["--load-all", "--file"]).arg(&file).stdin(Stdio::null()).output().map_err(|e| format!("swanctl: {e}"))?;
    let _ = std::fs::remove_file(&file);
    if !load.status.success() {
        return Err(output_error(&load));
    }
    let o = Command::new("swanctl").args(["--initiate", "--child", &v.name, "--timeout", "30"]).stdin(Stdio::null()).output().map_err(|e| format!("swanctl: {e}"))?;
    if o.status.success() {
        Ok(())
    } else {
        let e = output_error(&o);
        Err(if e.contains("EAP") || e.contains("AUTHENTICATION_FAILED") { "the name or password wasn't accepted".into() } else { e })
    }
}

/// Every connection's state, one per line: `NAME KIND STATE` (for the
/// desktop, which can't read system.ini's secrets folder).
pub fn status() -> String {
    vpn::list()
        .iter()
        .map(|v| {
            let s = match v.state() {
                vpn::State::Off => "off".to_string(),
                vpn::State::Connecting => "connecting".to_string(),
                vpn::State::Connected => "connected".to_string(),
                vpn::State::Failed(why) => format!("failed: {why}"),
            };
            format!("{}\t{}\t{}", v.name, v.kind.name(), s)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

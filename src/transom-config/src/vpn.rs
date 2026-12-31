//! VPN connections (R14; docs/network.md, VPN): `[vpn.NAME]` sections of
//! system.ini (the kind and what isn't secret, so managed mode can set
//! them), with the secret parts in `/config/vpn` (root's alone): a
//! WireGuard configuration, an OpenVPN profile, an IKEv2 server's
//! certificate authority. Anyone signed in at the computer may connect a
//! VPN an administrator set up (authd, `vpn-connect`); adding or removing
//! one needs an administrator. A connection's state is in /run/transom/vpn
//! (NAME.state: `connecting`, `connected` or `failed: why`), for Settings
//! and quick settings.

use std::path::PathBuf;

pub const DIR: &str = "/config/vpn";
pub const RUN: &str = "/run/transom/vpn";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WireGuard,
    OpenVpn,
    Ikev2,
    OpenConnect,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wireguard" => Some(Kind::WireGuard),
            "openvpn" => Some(Kind::OpenVpn),
            "ikev2" => Some(Kind::Ikev2),
            "openconnect" => Some(Kind::OpenConnect),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Kind::WireGuard => "wireguard",
            Kind::OpenVpn => "openvpn",
            Kind::Ikev2 => "ikev2",
            Kind::OpenConnect => "openconnect",
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Kind::WireGuard => "WireGuard",
            Kind::OpenVpn => "OpenVPN",
            Kind::Ikev2 => "IKEv2",
            Kind::OpenConnect => "OpenConnect",
        }
    }

    /// Whether this kind always asks for a name and password (WireGuard's key
    /// is in its file; an OpenVPN profile may or may not need one).
    pub fn asks_password(&self) -> bool {
        matches!(self, Kind::Ikev2 | Kind::OpenConnect)
    }
}

/// OpenConnect's server kinds, by its own names.
pub const OPENCONNECT_PROTOCOLS: &[(&str, &str)] = &[("anyconnect", "Cisco AnyConnect"), ("gp", "Palo Alto GlobalProtect"), ("fortinet", "Fortinet"), ("pulse", "Pulse / Ivanti"), ("nc", "Juniper Network Connect"), ("array", "Array Networks")];

#[derive(Debug, Clone, PartialEq)]
pub struct Vpn {
    pub name: String,
    pub kind: Kind,
    /// The server (IKEv2, OpenConnect); in the file for the others.
    pub server: Option<String>,
    /// The name to sign in with (asked if absent).
    pub user: Option<String>,
    /// OpenConnect's server kind (OPENCONNECT_PROTOCOLS).
    pub protocol: Option<String>,
    /// IKEv2: the server's identity if not its address.
    pub remote_id: Option<String>,
    /// OpenVPN: its profile needs a name and password (set when it's added).
    pub sign_in: bool,
}

/// Whether an OpenVPN profile needs a name and password: it says
/// `auth-user-pass` and has none of its own (a file, or written in it).
pub fn profile_asks(profile: &str) -> bool {
    let has = |words: &[&str]| profile.lines().any(|l| l.split_whitespace().eq(words.iter().copied()));
    has(&["auth-user-pass"]) && !has(&["<auth-user-pass>"])
}

impl Vpn {
    /// Whether connecting asks for a name and password.
    pub fn asks_password(&self) -> bool {
        self.kind.asks_password() || (self.kind == Kind::OpenVpn && (self.sign_in || self.user.is_some()))
    }

    /// The secret file this kind keeps (WireGuard's configuration,
    /// OpenVPN's profile, IKEv2's certificate authority).
    pub fn file(&self) -> PathBuf {
        let ext = match self.kind {
            Kind::WireGuard => "conf",
            Kind::OpenVpn => "ovpn",
            Kind::Ikev2 => "ca.pem",
            Kind::OpenConnect => "cert.pem",
        };
        PathBuf::from(DIR).join(format!("{}.{ext}", self.name))
    }

    /// Its state now: connected, connecting, failed (why), or off.
    pub fn state(&self) -> State {
        state_of(&self.name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Off,
    Connecting,
    Connected,
    Failed(String),
}

pub fn state_of(name: &str) -> State {
    match std::fs::read_to_string(PathBuf::from(RUN).join(format!("{name}.state"))) {
        Ok(t) => {
            let t = t.trim();
            match t {
                "connected" => State::Connected,
                "connecting" => State::Connecting,
                _ => State::Failed(t.strip_prefix("failed:").unwrap_or(t).trim().to_string()),
            }
        }
        Err(_) => State::Off,
    }
}

/// A connection's name: letters, digits, - and _, at most 15 (it becomes
/// a network interface's name).
pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 15 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The VPNs set up on this computer.
pub fn list() -> Vec<Vpn> {
    crate::Config::load(std::path::Path::new(crate::DEFAULTS), Some(std::path::Path::new(crate::OVERRIDES))).map(|l| l.config.vpns).unwrap_or_default()
}

pub(crate) fn section(name: &str, sec: &transom_ini::Section) -> Result<Vpn, crate::Error> {
    crate::only_keys(sec, &["type", "server", "user", "protocol", "remote_id", "sign_in"])?;
    if !valid_name(name) {
        return Err(sec.error(format!("[vpn.{name}]: a VPN's name is letters, digits, - and _, at most 15")));
    }
    let text = |k: &str| sec.value(k).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let kind = match sec.get("type") {
        Some(e) => Kind::parse(&e.value).ok_or_else(|| e.error("type is wireguard, openvpn, ikev2 or openconnect"))?,
        None => return Err(sec.error(format!("[vpn.{name}] needs type (wireguard, openvpn, ikev2 or openconnect)"))),
    };
    let v = Vpn { name: name.to_string(), kind, server: text("server"), user: text("user"), protocol: text("protocol"), remote_id: text("remote_id"), sign_in: sec.get("sign_in").map(|e| e.as_bool()).transpose()?.unwrap_or(false) };
    if matches!(kind, Kind::Ikev2 | Kind::OpenConnect) && v.server.is_none() {
        return Err(sec.error(format!("[vpn.{name}] needs server")));
    }
    if let (Kind::OpenConnect, Some(p)) = (kind, &v.protocol) {
        if !OPENCONNECT_PROTOCOLS.iter().any(|(n, _)| n == p) {
            return Err(sec.get("protocol").unwrap().error("protocol is anyconnect, gp, fortinet, pulse, nc or array"));
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_sections() {
        let doc = transom_ini::Document::parse("[vpn.office]\ntype = openconnect\nserver = vpn.example.com\nprotocol = gp\n\n[vpn.home]\ntype = wireguard\n", "t").unwrap();
        let v = section("office", doc.section("vpn.office").unwrap()).unwrap();
        assert_eq!((v.kind, v.protocol.as_deref()), (Kind::OpenConnect, Some("gp")));
        assert_eq!(section("home", doc.section("vpn.home").unwrap()).unwrap().file(), PathBuf::from("/config/vpn/home.conf"));
        let bad = transom_ini::Document::parse("[vpn.x]\ntype = ikev2\n", "t").unwrap();
        assert!(section("x", bad.section("vpn.x").unwrap()).is_err());
        let ovpn = transom_ini::Document::parse("[vpn.x]\ntype = openvpn\n[vpn.y]\ntype = openvpn\nsign_in = yes\n[vpn.z]\ntype = openvpn\nuser = sam\n", "t").unwrap();
        let asks = |n: &str| section(n, ovpn.section(&format!("vpn.{n}")).unwrap()).unwrap().asks_password();
        assert_eq!([asks("x"), asks("y"), asks("z")], [false, true, true]);
        assert!(profile_asks("client\nremote vpn.example.com\nauth-user-pass\n"));
        assert!(!profile_asks("client\n#auth-user-pass\nauth-user-pass /etc/creds\n"));
        assert!(!profile_asks("auth-user-pass\n<auth-user-pass>\nsam\nsecret\n</auth-user-pass>\n"));
        assert!(!valid_name("a name with spaces") && !valid_name("averyverylongname1"));
    }
}

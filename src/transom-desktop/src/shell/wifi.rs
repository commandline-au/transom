//! Wi-Fi networks for quick settings and Settings' Wi-Fi page: the radio,
//! the networks in range, joining (with the password asked in the panel),
//! hidden and enterprise networks, leaving and forgetting them, and the
//! saved networks, through iwd on the system bus. Every account may use iwd
//! (the network group, docs/network.md), so none of this asks for
//! authorisation; an enterprise network's settings, which iwd needs in a
//! file of its own, are written by transom-authd (`wifi-save`, no password
//! at the computer).

use std::collections::HashMap;
use std::sync::Mutex;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const IWD: &str = "net.connman.iwd";
const AGENT: &str = "/org/transom/wifi_agent";

#[derive(Debug, Clone, PartialEq)]
pub struct Net {
    pub path: String,
    pub name: String,
    /// iwd's type: open, psk, 8021x or wep.
    pub kind: String,
    pub connected: bool,
    /// The saved network's object, when it has been joined before.
    pub known: Option<String>,
    /// 1 (weak) to 4 bars.
    pub bars: i32,
}

impl Net {
    pub fn secured(&self) -> bool {
        self.kind != "open"
    }
    /// Joining it needs a password typed now.
    pub fn needs_password(&self) -> bool {
        self.known.is_none() && (self.kind == "psk" || self.kind == "wep")
    }
    /// WPA2-Enterprise (802.1X): a user name and password.
    pub fn enterprise(&self) -> bool {
        self.kind == "8021x"
    }
}

/// A saved network (iwd's KnownNetwork), in range or not.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub path: String,
    pub name: String,
    /// open, psk or 8021x.
    pub kind: String,
    pub hidden: bool,
    pub autoconnect: bool,
    /// ISO 8601, as iwd gives it; empty if never joined.
    pub last: String,
}

/// The Wi-Fi adapter: its object, whether its radio is on, and its station
/// (present while it is on, in the usual client mode).
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub device: String,
    pub powered: bool,
    pub station: Option<String>,
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn objects(conn: &Connection) -> Option<Objects> {
    let reply = conn.call_method(Some(IWD), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).ok()?;
    reply.body().deserialize().ok()
}

fn string(props: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    props.get(k).and_then(|v| String::try_from(v.clone()).ok())
}

fn boolean(props: &HashMap<String, OwnedValue>, k: &str) -> bool {
    props.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

fn path(props: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    props.get(k).and_then(|v| OwnedObjectPath::try_from(v.clone()).ok()).map(|p| p.to_string())
}

/// The first Wi-Fi adapter, or None when the computer has none (or iwd
/// isn't running).
pub fn adapter(conn: &Connection) -> Option<Adapter> {
    let objs = objects(conn)?;
    let mut found: Vec<(&OwnedObjectPath, &HashMap<String, HashMap<String, OwnedValue>>)> = objs.iter().filter(|(_, ifs)| ifs.contains_key("net.connman.iwd.Device")).collect();
    // A radio in client mode first (another may be an access point).
    found.sort_by_key(|(p, ifs)| (!ifs.contains_key("net.connman.iwd.Station"), p.to_string()));
    let (p, ifs) = found.first()?;
    let dev = &ifs["net.connman.iwd.Device"];
    Some(Adapter { device: p.to_string(), powered: boolean(dev, "Powered"), station: ifs.contains_key("net.connman.iwd.Station").then(|| p.to_string()) })
}

/// Signal strength (iwd gives 100 × dBm) as bars, as Windows draws them.
pub fn bars(strength: i16) -> i32 {
    match strength as i32 / 100 {
        s if s >= -60 => 4,
        s if s >= -67 => 3,
        s if s >= -75 => 2,
        _ => 1,
    }
}

/// The networks in range: the joined one first, then by signal (iwd's
/// order); hidden networks (no name) are left out.
pub fn networks(conn: &Connection, station: &str) -> Vec<Net> {
    let Some(objs) = objects(conn) else { return Vec::new() };
    let Ok(reply) = conn.call_method(Some(IWD), station, Some("net.connman.iwd.Station"), "GetOrderedNetworks", &()) else { return Vec::new() };
    let ordered: Vec<(OwnedObjectPath, i16)> = reply.body().deserialize().unwrap_or_default();
    let mut out: Vec<Net> = ordered
        .iter()
        .filter_map(|(p, strength)| {
            let n = objs.get(p)?.get("net.connman.iwd.Network")?;
            let name = string(n, "Name").filter(|s| !s.is_empty())?;
            Some(Net { path: p.to_string(), name, kind: string(n, "Type").unwrap_or_default(), connected: boolean(n, "Connected"), known: path(n, "KnownNetwork"), bars: bars(*strength) })
        })
        .collect();
    out.sort_by_key(|n| !n.connected);
    out
}

/// Every saved network, by name.
pub fn known(conn: &Connection) -> Vec<Known> {
    let Some(objs) = objects(conn) else { return Vec::new() };
    let mut v: Vec<Known> = objs
        .iter()
        .filter_map(|(p, ifs)| {
            let k = ifs.get("net.connman.iwd.KnownNetwork")?;
            Some(Known {
                path: p.to_string(),
                name: string(k, "Name")?,
                kind: string(k, "Type").unwrap_or_default(),
                hidden: boolean(k, "Hidden"),
                autoconnect: boolean(k, "AutoConnect"),
                last: string(k, "LastConnectedTime").unwrap_or_default(),
            })
        })
        .collect();
    v.sort_by_key(|k| k.name.to_lowercase());
    v
}

pub fn set_autoconnect(conn: &Connection, known: &str, on: bool) -> Result<(), String> {
    conn.call_method(Some(IWD), known, Some("org.freedesktop.DBus.Properties"), "Set", &("net.connman.iwd.KnownNetwork", "AutoConnect", zbus::zvariant::Value::from(on)))
        .map(|_| ())
        .map_err(|e| plain(&e.to_string()))
}

pub fn forget_known(conn: &Connection, known: &str) -> Result<(), String> {
    conn.call_method(Some(IWD), known, Some("net.connman.iwd.KnownNetwork"), "Forget", &()).map(|_| ()).map_err(|e| plain(&e.to_string()))
}

/// Saves a network's settings through transom-authd (no password asked at
/// the computer); iwd reads the file at once.
pub fn save(p: &transom_config::wifi::Profile) -> Result<(), String> {
    p.check()?;
    let yn = |b: bool| if b { "yes" } else { "no" };
    crate::installer::request(&["wifi-save", &p.name, p.security.as_str(), yn(p.hidden), yn(p.autoconnect), &p.identity, &p.password, &p.domain]).map(|_| ())
}

/// The saved network of this name and kind, waiting up to `secs` for iwd
/// to read a file just written.
fn wait_known(conn: &Connection, name: &str, kind: &str, secs: u64) -> Option<Known> {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        if let Some(k) = known(conn).into_iter().find(|k| k.name == name && k.kind == kind) {
            return Some(k);
        }
        if std::time::Instant::now() > until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Whether the station is connected to the network of this name, waiting
/// up to `secs` while it is still trying (given up sooner once it has been
/// idle for 4 s).
fn wait_connected(conn: &Connection, station: &str, name: &str, secs: u64) -> bool {
    let start = std::time::Instant::now();
    loop {
        let objs = objects(conn).unwrap_or_default();
        let st = OwnedObjectPath::try_from(station).ok().and_then(|p| objs.get(&p)?.get("net.connman.iwd.Station").cloned());
        let state = st.as_ref().and_then(|s| string(s, "State")).unwrap_or_default();
        let net = st.as_ref().and_then(|s| path(s, "ConnectedNetwork")).and_then(|p| objs.get(&OwnedObjectPath::try_from(p.as_str()).ok()?)?.get("net.connman.iwd.Network").and_then(|n| string(n, "Name")));
        if state == "connected" && net.as_deref() == Some(name) {
            return true;
        }
        let waited = start.elapsed().as_secs();
        if waited >= secs || (waited >= 4 && state == "disconnected") {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
}

/// Joins an enterprise network in range, or a hidden network (any kind):
/// an enterprise network's settings are saved first (iwd needs them in a
/// file); a hidden one is asked for by name. A network saved here that
/// then can't be joined is forgotten again, so the next try asks afresh.
pub fn join_new(conn: &Connection, station: &str, p: &transom_config::wifi::Profile, visible: Option<&Net>) -> Result<(), String> {
    p.check()?;
    let kind = p.security.extension();
    let saved = if p.security.enterprise() {
        save(p)?;
        Some(wait_known(conn, &p.name, kind, 5).ok_or("the network was saved, but Wi-Fi didn't take it")?)
    } else {
        None
    };
    let r = match visible {
        Some(n) => {
            *PASSWORD.lock().unwrap() = (p.security == transom_config::wifi::Security::Psk).then(|| p.password.clone());
            let r = conn.call_method(Some(IWD), n.path.as_str(), Some("net.connman.iwd.Network"), "Connect", &()).map(|_| ());
            *PASSWORD.lock().unwrap() = None;
            r
        }
        None => {
            *PASSWORD.lock().unwrap() = (p.security == transom_config::wifi::Security::Psk).then(|| p.password.clone());
            let r = conn.call_method(Some(IWD), station, Some("net.connman.iwd.Station"), "ConnectHiddenNetwork", &(p.name.as_str(),)).map(|_| ());
            *PASSWORD.lock().unwrap() = None;
            r
        }
    };
    // iwd may already be joining a network saved to connect by itself.
    let r = match r {
        Err(e) if e.to_string().contains("InProgress") || e.to_string().contains("Busy") || e.to_string().contains("AlreadyConnected") => {
            if wait_connected(conn, station, &p.name, 25) { Ok(()) } else { Err("net.connman.iwd.Failed".to_string()) }
        }
        Err(e) => Err(e.to_string()),
        Ok(()) => Ok(()),
    };
    if r.is_err() {
        if let Some(k) = saved {
            let _ = forget_known(conn, &k.path);
        }
    }
    r.map_err(|e| plain(&e))
}

/// Joins a network just saved, if it is in range: iwd would join it by
/// itself, but only at its next look round, which can be minutes away (its
/// looks grow further apart while nothing changes). A visible one is
/// joined as listed; a hidden one by name (iwd knows it has seen hidden
/// access points). Out of range: nothing (it is joined when it comes).
pub fn join_saved(conn: &Connection, p: &transom_config::wifi::Profile) -> Result<bool, String> {
    let Some(station) = adapter(conn).and_then(|a| a.station) else { return Ok(false) };
    let kind = p.security.extension();
    if let Some(n) = networks(conn, &station).into_iter().find(|n| n.name == p.name && n.kind == kind) {
        if n.connected {
            return Ok(true);
        }
        return match conn.call_method(Some(IWD), n.path.as_str(), Some("net.connman.iwd.Network"), "Connect", &()) {
            Ok(_) => Ok(true),
            // Already joining it by itself (an enterprise network is, as
            // soon as its file is there).
            Err(e) if ["InProgress", "Busy", "AlreadyConnected"].iter().any(|k| e.to_string().contains(k)) => Ok(true),
            Err(e) => Err(plain(&e.to_string())),
        };
    }
    if !p.hidden {
        return Ok(false);
    }
    match conn.call_method(Some(IWD), station.as_str(), Some("net.connman.iwd.Station"), "ConnectHiddenNetwork", &(p.name.as_str(),)) {
        Ok(_) => Ok(true),
        Err(e) if e.to_string().contains("NotFound") => Ok(false),
        Err(e) => Err(plain(&e.to_string())),
    }
}

/// Asks the adapter to look for networks now (it also looks by itself
/// every so often). Busy adapters refuse, which doesn't matter.
pub fn scan(conn: &Connection, station: &str) {
    let _ = conn.call_method(Some(IWD), station, Some("net.connman.iwd.Station"), "Scan", &());
}

pub fn set_powered(conn: &Connection, device: &str, on: bool) -> Result<(), String> {
    conn.call_method(Some(IWD), device, Some("org.freedesktop.DBus.Properties"), "Set", &("net.connman.iwd.Device", "Powered", zbus::zvariant::Value::from(on)))
        .map(|_| ())
        .map_err(|e| plain(&e.to_string()))
}

/// iwd's errors, in words.
fn plain(e: &str) -> String {
    if e.contains("NotHidden") {
        "that network isn't hidden: choose it in the list".into()
    } else if e.contains("ServiceSetOverlap") {
        "more than one hidden network answered: try again in a moment".into()
    } else if e.contains("InvalidFormat") {
        "the password must be 8 to 63 characters".into()
    } else if e.contains("NotSupported") {
        "this kind of network isn't supported".into()
    } else if e.contains("Aborted") || e.contains("Canceled") {
        "cancelled".into()
    } else if e.contains("Failed") || e.contains("NotConfigured") {
        "couldn't join: check the password (and user name), or move nearer the router".into()
    } else if e.contains("Busy") || e.contains("InProgress") {
        "busy: try again in a moment".into()
    } else if e.contains("NotAvailable") || e.contains("NotFound") {
        "the network is out of range (a hidden network: check its name)".into()
    } else {
        e.rsplit(": ").next().unwrap_or(e).to_string()
    }
}

/// The password for the network being joined, handed to iwd when it asks.
static PASSWORD: Mutex<Option<String>> = Mutex::new(None);

/// Joins a network (blocking: iwd answers once it has joined or failed).
pub fn connect(conn: &Connection, net: &Net, password: Option<String>) -> Result<(), String> {
    *PASSWORD.lock().unwrap() = password;
    let r = conn.call_method(Some(IWD), net.path.as_str(), Some("net.connman.iwd.Network"), "Connect", &()).map(|_| ()).map_err(|e| plain(&e.to_string()));
    *PASSWORD.lock().unwrap() = None;
    r
}

pub fn disconnect(conn: &Connection, station: &str) -> Result<(), String> {
    conn.call_method(Some(IWD), station, Some("net.connman.iwd.Station"), "Disconnect", &()).map(|_| ()).map_err(|e| plain(&e.to_string()))
}

/// Forgets a saved network: its password, and joining it by itself.
pub fn forget(conn: &Connection, net: &Net) -> Result<(), String> {
    let Some(known) = &net.known else { return Ok(()) };
    conn.call_method(Some(IWD), known.as_str(), Some("net.connman.iwd.KnownNetwork"), "Forget", &()).map(|_| ()).map_err(|e| plain(&e.to_string()))
}

struct Agent;

fn canceled() -> zbus::fdo::Error {
    zbus::fdo::Error::Failed("net.connman.iwd.Agent.Error.Canceled".into())
}

#[zbus::interface(name = "net.connman.iwd.Agent")]
impl Agent {
    fn release(&self) {}

    /// The password typed in the panel for the network being joined.
    fn request_passphrase(&self, _network: OwnedObjectPath) -> Result<String, zbus::fdo::Error> {
        PASSWORD.lock().unwrap().take().ok_or_else(canceled)
    }

    fn request_private_key_passphrase(&self, _network: OwnedObjectPath) -> Result<String, zbus::fdo::Error> {
        Err(canceled())
    }

    fn request_user_name_and_password(&self, _network: OwnedObjectPath) -> Result<(String, String), zbus::fdo::Error> {
        Err(canceled())
    }

    fn request_user_password(&self, _network: OwnedObjectPath, _user: String) -> Result<String, zbus::fdo::Error> {
        Err(canceled())
    }

    fn cancel(&self, _reason: String) {
        *PASSWORD.lock().unwrap() = None;
    }
}

/// Connects to the system bus and registers the password agent; the
/// connection is kept by the shell for the other calls.
pub fn start() -> Option<Connection> {
    let conn = zbus::blocking::connection::Builder::system().ok()?.serve_at(AGENT, Agent).ok()?.build().ok()?;
    if let Ok(p) = zbus::zvariant::ObjectPath::try_from(AGENT) {
        let _ = conn.call_method(Some(IWD), "/net/connman/iwd", Some("net.connman.iwd.AgentManager"), "RegisterAgent", &(p,));
    }
    Some(conn)
}

#[cfg(test)]
mod tests {
    #[test]
    fn signal_bars() {
        assert_eq!(super::bars(-4500), 4);
        assert_eq!(super::bars(-6500), 3);
        assert_eq!(super::bars(-7200), 2);
        assert_eq!(super::bars(-8800), 1);
    }

    #[test]
    fn errors_in_words() {
        assert_eq!(super::plain("net.connman.iwd.Failed: Operation failed"), "couldn't join: check the password (and user name), or move nearer the router");
        assert_eq!(super::plain("net.connman.iwd.NotHidden: Not hidden"), "that network isn't hidden: choose it in the list");
        assert_eq!(super::plain("net.connman.iwd.InvalidFormat: Argument format is invalid"), "the password must be 8 to 63 characters");
    }
}

//! Bluetooth devices for quick settings: listing, finding, pairing,
//! connecting and forgetting them through BlueZ on the system bus, and the
//! pairing agent that asks the person to check a code.

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

const AGENT: &str = "/org/transom/bluetooth_agent";

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    /// BlueZ's icon name: audio-headset, input-gaming, input-keyboard ...
    pub kind: String,
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

fn objects(conn: &Connection) -> Option<Objects> {
    let reply = conn.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).ok()?;
    reply.body().deserialize().ok()
}

/// The adapter's devices: connected first, then paired, then the others
/// found nearby; unnamed ones (which nobody could pick out) are left out.
pub fn devices(conn: &Connection, adapter: &str) -> Vec<Device> {
    let Some(objs) = objects(conn) else { return Vec::new() };
    let mut out: Vec<Device> = objs
        .iter()
        .filter(|(p, _)| p.as_str().starts_with(&format!("{adapter}/")))
        .filter_map(|(p, ifs)| {
            let d = ifs.get("org.bluez.Device1")?;
            let s = |k: &str| d.get(k).and_then(|v| String::try_from(v.clone()).ok());
            let b = |k: &str| d.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false);
            let name = s("Alias").or_else(|| s("Name"))?;
            // BlueZ makes the alias from the address when there's no name.
            if name.len() == 17 && name.chars().filter(|c| *c == '-' || *c == ':').count() == 5 {
                return None;
            }
            Some(Device { path: p.to_string(), name, paired: b("Paired"), connected: b("Connected"), kind: s("Icon").unwrap_or_default() })
        })
        .collect();
    out.sort_by(|a, b| (!a.connected, !a.paired, a.name.to_lowercase()).cmp(&(!b.connected, !b.paired, b.name.to_lowercase())));
    out
}

fn call(conn: &Connection, path: &str, iface: &str, method: &str) -> Result<(), String> {
    conn.call_method(Some("org.bluez"), path, Some(iface), method, &()).map(|_| ()).map_err(|e| plain(&e.to_string()))
}

/// BlueZ's errors, in words.
fn plain(e: &str) -> String {
    if e.contains("AuthenticationFailed") || e.contains("AuthenticationRejected") {
        "pairing was refused".into()
    } else if e.contains("AuthenticationCanceled") {
        "pairing was cancelled".into()
    } else if e.contains("ConnectionAttemptFailed") || e.contains("page-timeout") || e.contains("Host is down") {
        "the device didn't answer; check it is on and nearby".into()
    } else if e.contains("AlreadyExists") {
        "it is already paired".into()
    } else {
        e.rsplit(": ").next().unwrap_or(e).to_string()
    }
}

pub fn discover(conn: &Connection, adapter: &str, on: bool) {
    let _ = call(conn, adapter, "org.bluez.Adapter1", if on { "StartDiscovery" } else { "StopDiscovery" });
}

/// Pairs (once), trusts and connects; or disconnects a connected device.
pub fn activate(conn: &Connection, d: &Device) -> Result<(), String> {
    if d.connected {
        return call(conn, &d.path, "org.bluez.Device1", "Disconnect");
    }
    if !d.paired {
        call(conn, &d.path, "org.bluez.Device1", "Pair")?;
        // Trusted: it may reconnect by itself later (headsets, controllers).
        let _ = conn.call_method(Some("org.bluez"), d.path.as_str(), Some("org.freedesktop.DBus.Properties"), "Set", &("org.bluez.Device1", "Trusted", zbus::zvariant::Value::from(true)));
    }
    call(conn, &d.path, "org.bluez.Device1", "Connect")
}

pub fn forget(conn: &Connection, adapter: &str, d: &Device) -> Result<(), String> {
    let path = zbus::zvariant::ObjectPath::try_from(d.path.as_str()).map_err(|e| e.to_string())?;
    conn.call_method(Some("org.bluez"), adapter, Some("org.bluez.Adapter1"), "RemoveDevice", &(path,)).map(|_| ()).map_err(|e| plain(&e.to_string()))
}

/// The answer to a pairing question, from the shell's panel.
static ANSWER: Mutex<Option<mpsc::Sender<bool>>> = Mutex::new(None);

pub fn answer(yes: bool) {
    if let Some(tx) = ANSWER.lock().unwrap().take() {
        let _ = tx.send(yes);
    }
}

/// Asks the person (through the shell) and waits up to 30 seconds.
fn ask(device: &str, question: String) -> bool {
    let (tx, rx) = mpsc::channel();
    *ANSWER.lock().unwrap() = Some(tx);
    let device = device.to_string();
    let _ = slint::invoke_from_event_loop(move || super::bluetooth_question(&device, &question));
    let yes = rx.recv_timeout(Duration::from_secs(30)).unwrap_or(false);
    let _ = slint::invoke_from_event_loop(|| super::bluetooth_question("", &String::new()));
    yes
}

/// Shows a message for the device being paired without waiting for an answer.
fn tell(device: &str, text: String) {
    let device = device.to_string();
    std::thread::spawn(move || {
        ask(&device, text);
    });
}

struct Agent;

fn rejected() -> zbus::fdo::Error {
    zbus::fdo::Error::Failed("org.bluez.Error.Rejected".into())
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}

    /// Old (Bluetooth 2.0) devices without a keypad use a fixed PIN, nearly
    /// always 0000.
    fn request_pin_code(&self, _device: OwnedObjectPath) -> String {
        "0000".into()
    }

    fn display_pin_code(&self, device: OwnedObjectPath, pincode: String) {
        tell(device.as_str(), format!("Type {pincode} on the device, then press Enter on it."));
    }

    fn request_passkey(&self, _device: OwnedObjectPath) -> Result<u32, zbus::fdo::Error> {
        Err(rejected())
    }

    fn display_passkey(&self, device: OwnedObjectPath, passkey: u32, _entered: u16) {
        tell(device.as_str(), format!("Type {passkey:06} on the device, then press Enter on it."));
    }

    fn request_confirmation(&self, device: OwnedObjectPath, passkey: u32) -> Result<(), zbus::fdo::Error> {
        if ask(device.as_str(), format!("Does the device show {passkey:06}?")) { Ok(()) } else { Err(rejected()) }
    }

    fn request_authorization(&self, device: OwnedObjectPath) -> Result<(), zbus::fdo::Error> {
        if ask(device.as_str(), "Allow this device to pair?".into()) { Ok(()) } else { Err(rejected()) }
    }

    fn authorize_service(&self, _device: OwnedObjectPath, _uuid: String) {}

    fn cancel(&self) {
        answer(false);
    }
}

/// The connection the pairing agent lives on, kept for as long as the shell
/// runs (BlueZ forgets an agent whose connection closes).
static AGENT_CONN: std::sync::OnceLock<Connection> = std::sync::OnceLock::new();

/// Registers the pairing agent on a connection of its own, and returns
/// another for the shell's calls. One connection for both froze the panel:
/// while a pairing question waits for its answer (up to 30 s) the agent's
/// method holds that connection's message handling, so the panel's own
/// calls on it waited too, and the question's Yes couldn't be pressed
/// (found on the HP dv6).
pub fn start() -> Option<Connection> {
    if AGENT_CONN.get().is_none() {
        let conn = zbus::blocking::connection::Builder::system().ok()?.serve_at(AGENT, Agent).ok()?.build().ok()?;
        let path = zbus::zvariant::ObjectPath::try_from(AGENT).ok()?;
        let r = conn.call_method(Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"), "RegisterAgent", &(path.clone(), "DisplayYesNo"));
        if r.is_ok() {
            let _ = conn.call_method(Some("org.bluez"), "/org/bluez", Some("org.bluez.AgentManager1"), "RequestDefaultAgent", &(path,));
        }
        let _ = AGENT_CONN.set(conn);
    }
    Connection::system().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn errors_in_words() {
        assert_eq!(super::plain("org.bluez.Error.Failed: br-connection-page-timeout"), "the device didn't answer; check it is on and nearby");
        assert_eq!(super::plain("org.bluez.Error.AuthenticationFailed: Authentication Failed"), "pairing was refused");
        assert_eq!(super::plain("org.bluez.Error.InProgress: Operation already in progress"), "Operation already in progress");
    }
}

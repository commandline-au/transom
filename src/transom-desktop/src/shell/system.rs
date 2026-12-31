//! The computer's state shown in quick settings and the tray: battery,
//! brightness and power mode (from transom-powerd), the volume (PipeWire,
//! through wpctl), flight mode (the kernel's radio switches) and Bluetooth
//! (BlueZ, on the system bus).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

const POWER: &str = "/run/transom/power.sock";

/// transom-powerd's status line, parsed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Power {
    pub ac: Option<bool>,
    pub battery: Option<u32>,
    /// charging, discharging, full, not-charging
    pub state: String,
    pub minutes_left: Option<u32>,
    pub brightness: Option<u32>,
    pub profile: String,
    /// The power mode changes something on this computer.
    pub has_modes: bool,
}

pub fn parse_status(line: &str) -> Power {
    let mut p = Power::default();
    for w in line.split(' ') {
        let Some((k, v)) = w.split_once('=') else { continue };
        match k {
            "ac" => p.ac = matches!(v, "yes" | "no").then(|| v == "yes"),
            "battery" => p.battery = v.parse().ok(),
            "state" if v != "none" => p.state = v.to_string(),
            "left" => p.minutes_left = v.parse().ok(),
            "brightness" => p.brightness = v.parse().ok(),
            "profile" => p.profile = v.to_string(),
            "control" => p.has_modes = v != "none",
            _ => {}
        }
    }
    p
}

impl Power {
    /// "Battery 85% (charging)", "Battery 40%, about 2 h 10 min left", or "".
    pub fn battery_text(&self) -> String {
        let Some(b) = self.battery else { return String::new() };
        match (self.state.as_str(), self.minutes_left) {
            ("charging", Some(m)) => format!("Battery {b}% (charging, full in {})", span(m)),
            ("charging", None) => format!("Battery {b}% (charging)"),
            ("full", _) => format!("Battery {b}% (full)"),
            ("not-charging", _) if self.ac == Some(true) => format!("Battery {b}% (plugged in, not charging)"),
            ("discharging", Some(m)) => format!("Battery {b}%, about {} left", span(m)),
            _ => format!("Battery {b}%"),
        }
    }
}

fn span(m: u32) -> String {
    if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") }
}

/// Follows the power service in the background: each status change and
/// event (`battery-low 9` ...) is handed to the shell. Reconnects if the
/// service restarts.
pub fn watch_power() {
    std::thread::spawn(|| {
        loop {
            if let Ok(mut s) = UnixStream::connect(POWER) {
                if writeln!(s, "watch").is_ok() {
                    for line in BufReader::new(s).lines() {
                        let Ok(line) = line else { break };
                        if line.starts_with("status ") {
                            let p = parse_status(&line);
                            let _ = slint::invoke_from_event_loop(move || super::power_changed(p));
                        } else {
                            let _ = slint::invoke_from_event_loop(move || super::power_event(&line));
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });
}

/// One request to the power service; the reply is a status line or an error.
pub fn power_request(line: &str) -> Result<Power, String> {
    let mut s = UnixStream::connect(POWER).map_err(|_| "the power service isn't running".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    writeln!(s, "{line}").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).map_err(|e| e.to_string())?;
    match reply.trim().strip_prefix("error ") {
        Some(e) => Err(e.to_string()),
        None => Ok(parse_status(reply.trim())),
    }
}

/// The default speaker's volume (percent) and whether it is muted; None
/// without a sound server or a speaker.
pub fn volume() -> Option<(u32, bool)> {
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SINK@"]).output().ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout))
}

/// wpctl's "Volume: 0.40 [MUTED]".
pub fn parse_volume(text: &str) -> Option<(u32, bool)> {
    let v: f32 = text.strip_prefix("Volume:")?.split_whitespace().next()?.parse().ok()?;
    Some(((v * 100.0).round() as u32, text.contains("[MUTED]")))
}

/// "50" (percent), "5%+", "5%-" (steps), never above 100%.
pub fn set_volume(how: &str) {
    let arg = if how.ends_with('+') || how.ends_with('-') { how.to_string() } else { format!("{how}%") };
    let _ = Command::new("wpctl").args(["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &arg]).status();
    // Changing the volume unmutes, as on Windows.
    if !how.ends_with('-') {
        let _ = Command::new("wpctl").args(["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]).status();
    }
}

/// A place sound can come out: its number, its name, and whether it does.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub id: u32,
    pub name: String,
    pub chosen: bool,
}

pub fn outputs() -> Vec<Output> {
    Command::new("wpctl").arg("status").output().map(|o| parse_outputs(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
}

/// The Sinks under Audio in `wpctl status`:
/// " │  *   52. Built-in Audio Analog Stereo        [vol: 0.40]".
pub fn parse_outputs(text: &str) -> Vec<Output> {
    let bare = |l: &str| l.trim_start_matches(|c: char| c.is_whitespace() || "│├└─".contains(c)).to_string();
    text.lines()
        .skip_while(|l| l.trim() != "Audio")
        .skip_while(|l| !bare(l).starts_with("Sinks:"))
        .skip(1)
        .map(bare)
        .take_while(|l| !l.is_empty())
        .filter_map(|l| {
            let chosen = l.starts_with('*');
            let (id, name) = l.trim_start_matches(['*', ' ']).split_once(". ")?;
            Some(Output { id: id.parse().ok()?, name: name.split(" [vol:").next()?.trim().to_string(), chosen })
        })
        .collect()
}

/// WirePlumber keeps the choice, and goes back to it whenever it's there.
pub fn set_output(id: u32) {
    let _ = Command::new("wpctl").args(["set-default", &id.to_string()]).status();
}

pub fn toggle_mute(source: bool) {
    let dev = if source { "@DEFAULT_AUDIO_SOURCE@" } else { "@DEFAULT_AUDIO_SINK@" };
    let _ = Command::new("wpctl").args(["set-mute", dev, "toggle"]).status();
}

pub fn mic_muted() -> Option<bool> {
    let out = Command::new("wpctl").args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"]).output().ok()?;
    parse_volume(&String::from_utf8_lossy(&out.stdout)).map(|(_, m)| m)
}

/// Flight mode: on when every radio is switched off in software; None
/// without any radio.
pub fn flight_mode() -> Option<bool> {
    let entries = std::fs::read_dir("/sys/class/rfkill").ok()?;
    let soft: Vec<bool> = entries.flatten().map(|e| std::fs::read_to_string(e.path().join("soft")).is_ok_and(|s| s.trim() == "1")).collect();
    (!soft.is_empty()).then(|| soft.iter().all(|s| *s))
}

/// Switches every radio (Wi-Fi, Bluetooth, mobile) off or on, through
/// /dev/rfkill (the person at the computer may use it).
pub fn set_flight_mode(on: bool) -> std::io::Result<()> {
    // struct rfkill_event: idx u32, type u8 (0 = all), op u8 (3 = change
    // all), soft u8, hard u8.
    let mut ev = [0u8; 8];
    ev[5] = 3;
    ev[6] = on as u8;
    std::fs::OpenOptions::new().write(true).open("/dev/rfkill")?.write_all(&ev)
}

/// The first Bluetooth adapter's object path and whether it is on.
pub fn bluetooth() -> Option<(String, bool)> {
    let conn = zbus::blocking::Connection::system().ok()?;
    let reply = conn.call_method(Some("org.bluez"), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).ok()?;
    type Objects = std::collections::HashMap<zbus::zvariant::OwnedObjectPath, std::collections::HashMap<String, std::collections::HashMap<String, zbus::zvariant::OwnedValue>>>;
    let objects: Objects = reply.body().deserialize().ok()?;
    let mut paths: Vec<_> = objects.iter().filter_map(|(p, ifs)| ifs.get("org.bluez.Adapter1").map(|a| (p.to_string(), a.get("Powered").and_then(|v| bool::try_from(v).ok()).unwrap_or(false)))).collect();
    paths.sort();
    paths.into_iter().next()
}

pub fn set_bluetooth(path: &str, on: bool) -> Result<(), String> {
    let conn = zbus::blocking::Connection::system().map_err(|e| e.to_string())?;
    conn.call_method(Some("org.bluez"), path, Some("org.freedesktop.DBus.Properties"), "Set", &("org.bluez.Adapter1", "Powered", zbus::zvariant::Value::from(on)))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_line() {
        let p = parse_status("status ac=no battery=42 state=discharging left=130 brightness=60 profile=balanced control=cpu sleep=yes hibernate=no lid=open");
        assert_eq!((p.ac, p.battery, p.minutes_left, p.brightness, p.has_modes), (Some(false), Some(42), Some(130), Some(60), true));
        assert_eq!(p.battery_text(), "Battery 42%, about 2 h 10 min left");
        let p = parse_status("status ac=none battery=none state=none left=- brightness=none profile=balanced control=none sleep=yes hibernate=no lid=none");
        assert_eq!((p.ac, p.battery, p.brightness, p.has_modes), (None, None, None, false));
        assert_eq!(p.battery_text(), "");
    }

    #[test]
    fn sound_outputs() {
        let text = "PipeWire 'pipewire-0' [1.4.9, live@transom, cookie:1]\n └─ Clients:\n        33. WirePlumber\n\nAudio\n ├─ Devices:\n │      42. Built-in Audio                      [alsa]\n │  \n ├─ Sinks:\n │  *   52. Built-in Audio Analog Stereo        [vol: 0.40]\n │      61. HDA NVidia Digital Stereo (HDMI)    [vol: 1.00 MUTED]\n │  \n ├─ Sources:\n │  *   53. Built-in Microphone                 [vol: 1.00]\n │  \n └─ Streams:\n\nVideo\n ├─ Sinks:\n │      70. Not sound\n";
        let o = |id, name: &str, chosen| Output { id, name: name.into(), chosen };
        assert_eq!(parse_outputs(text), [o(52, "Built-in Audio Analog Stereo", true), o(61, "HDA NVidia Digital Stereo (HDMI)", false)]);
        assert!(parse_outputs("").is_empty());
    }

    #[test]
    fn wpctl_output() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(parse_volume(""), None);
    }
}

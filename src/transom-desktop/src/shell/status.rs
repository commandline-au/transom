//! The network state shown in the tray, read from /sys (the battery comes
//! from transom-powerd, system.rs).

use std::path::Path;

pub struct Status {
    /// "wired", "wifi" or "offline".
    pub network: &'static str,
    pub network_text: String,
}

pub fn read() -> Status {
    let mut wired = false;
    let mut wifi = false;
    if let Ok(rd) = std::fs::read_dir("/sys/class/net") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == "lo" {
                continue;
            }
            let p = e.path();
            let up = std::fs::read_to_string(p.join("operstate")).is_ok_and(|s| s.trim() == "up");
            if !up {
                continue;
            }
            if p.join("wireless").exists() || p.join("phy80211").exists() {
                wifi = true;
            } else if !Path::new(&format!("/sys/class/net/{name}/bridge")).exists() {
                wired = true;
            }
        }
    }
    // Ethernet first: with both connected, it is the one in use (its route
    // comes first: network.md), so it's the one shown. The tray showed Wi-Fi
    // whenever Wi-Fi was up, as if Ethernet had stopped (the Dell M4700).
    let (network, network_text) = if wired && wifi {
        ("wired", "Connected (Ethernet; Wi-Fi also connected)".to_string())
    } else if wired {
        ("wired", "Connected (Ethernet)".to_string())
    } else if wifi {
        ("wifi", "Connected (Wi-Fi)".to_string())
    } else {
        ("offline", "Not connected".to_string())
    };
    Status { network, network_text }
}

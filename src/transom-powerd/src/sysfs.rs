//! What the kernel says about batteries, mains power, screen backlights,
//! sleep states and processor power control, under /sys. Every function
//! takes the sysfs root so the unit tests can use a made-up tree.

use std::fs;
use std::path::{Path, PathBuf};
use transom_config::power::Profile;

fn read(p: &Path) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn num(p: &Path) -> Option<u64> {
    read(p)?.parse().ok()
}

/// Mains power and the computer's own batteries (not a mouse's or a
/// controller's: those have scope "Device").
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Supply {
    /// None: the computer reports no mains adapter (most desktops).
    pub ac: Option<bool>,
    /// Combined charge in percent, if there is a battery.
    pub percent: Option<u32>,
    /// "charging", "discharging", "full" or "not-charging".
    pub state: String,
    /// Estimated minutes until empty (discharging) or full (charging).
    pub minutes: Option<u32>,
}

impl Supply {
    pub fn on_battery(&self) -> bool {
        match self.ac {
            Some(ac) => !ac && self.percent.is_some(),
            None => self.state == "discharging",
        }
    }
}

pub fn supply(root: &Path) -> Supply {
    let mut s = Supply::default();
    let Ok(entries) = fs::read_dir(root.join("class/power_supply")) else { return s };
    let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    names.sort();
    let (mut now, mut full, mut rate) = (0f64, 0f64, 0f64);
    let mut caps = Vec::new();
    let mut states = Vec::new();
    for p in names {
        let kind = read(&p.join("type")).unwrap_or_default();
        let online = num(&p.join("online")).map(|v| v != 0);
        match kind.as_str() {
            "Mains" | "USB" if kind == "Mains" || read(&p.join("scope")).as_deref() != Some("Device") => {
                if let Some(o) = online {
                    s.ac = Some(s.ac.unwrap_or(false) || o);
                }
            }
            "Battery" if read(&p.join("scope")).as_deref() != Some("Device") => {
                if num(&p.join("present")) == Some(0) {
                    continue;
                }
                // Energy (µWh, µW) or charge (µAh, µA): either gives the time left.
                let get = |a: &str, b: &str| num(&p.join(a)).or_else(|| num(&p.join(b))).map(|v| v as f64);
                if let (Some(n), Some(f)) = (get("energy_now", "charge_now"), get("energy_full", "charge_full")) {
                    now += n;
                    full += f;
                    rate += get("power_now", "current_now").unwrap_or(0.0).abs();
                }
                if let Some(c) = num(&p.join("capacity")) {
                    caps.push(c.min(100) as u32);
                }
                states.push(read(&p.join("status")).unwrap_or_default().to_ascii_lowercase().replace(' ', "-"));
            }
            _ => {}
        }
    }
    if caps.is_empty() && full == 0.0 {
        return s;
    }
    s.percent = Some(if full > 0.0 { ((now / full) * 100.0).round().min(100.0) as u32 } else { caps.iter().sum::<u32>() / caps.len() as u32 });
    s.state = if states.iter().any(|st| st == "discharging") {
        "discharging".into()
    } else if states.iter().any(|st| st == "charging") {
        "charging".into()
    } else if states.iter().all(|st| st == "full") {
        "full".into()
    } else {
        "not-charging".into()
    };
    if rate > 0.0 {
        let hours = match s.state.as_str() {
            "discharging" => Some(now / rate),
            "charging" => Some((full - now).max(0.0) / rate),
            _ => None,
        };
        s.minutes = hours.map(|h| (h * 60.0).round() as u32).filter(|m| *m < 48 * 60);
    }
    s
}

/// The screen backlight to use: the firmware's interface if there is one,
/// then the platform's, then the graphics driver's own (as systemd picks).
pub fn backlight(root: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(root.join("class/backlight")).ok()?;
    let mut all: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    all.sort();
    let rank = |p: &PathBuf| match read(&p.join("type")).as_deref() {
        Some("firmware") => 0,
        Some("platform") => 1,
        _ => 2,
    };
    all.into_iter().min_by_key(rank)
}

/// Brightness in percent of the maximum. A level of 0 means nobody has set
/// it yet (Transom never sets 0) and the driver didn't read the panel's own
/// level: amdgpu on the Dell M4700 said 0 with the screen at full. The
/// panel's actual level is used then, or full when that is no better (it
/// said 65536 of 65535), so the first brightness key doesn't jump to
/// nearly black.
pub fn brightness(dev: &Path) -> Option<u32> {
    let max = num(&dev.join("max_brightness"))?.max(1);
    let mut level = num(&dev.join("brightness"))?;
    if level == 0 {
        level = num(&dev.join("actual_brightness")).filter(|a| *a > 0 && *a <= max).unwrap_or(max);
    }
    Some(((level * 100 + max / 2) / max) as u32)
}

/// Sets brightness in percent. Never fully off: some panels turn their
/// backlight off at 0, which looks like a broken screen.
pub fn set_brightness(dev: &Path, percent: u32) -> std::io::Result<u32> {
    let max = num(&dev.join("max_brightness")).unwrap_or(100).max(1);
    let p = percent.clamp(1, 100) as u64;
    let raw = (p * max).div_ceil(100).max(1);
    fs::write(dev.join("brightness"), raw.to_string())?;
    Ok(p as u32)
}

/// Which sleep states the computer offers.
pub fn can_sleep(root: &Path) -> bool {
    read(&root.join("power/state")).is_some_and(|s| s.split(' ').any(|w| w == "mem" || w == "freeze"))
}

/// Hibernation also needs swap space set up for resuming (the installer
/// does that); without it the memory image would have nowhere to go.
pub fn can_hibernate(root: &Path) -> bool {
    read(&root.join("power/state")).is_some_and(|s| s.split(' ').any(|w| w == "disk"))
        && read(&root.join("power/resume")).is_some_and(|r| r != "0:0" && !r.is_empty())
}

/// What a power mode can actually change on this computer.
pub fn profile_controls(root: &Path) -> Vec<&'static str> {
    let mut v = Vec::new();
    if root.join("firmware/acpi/platform_profile").exists() {
        v.push("platform");
    }
    if cpu_dirs(root).iter().any(|d| d.join("energy_performance_preference").exists() || d.join("scaling_governor").exists()) {
        v.push("cpu");
    }
    v
}

fn cpu_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(e) = fs::read_dir(root.join("devices/system/cpu")) else { return Vec::new() };
    let mut v: Vec<PathBuf> = e
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().strip_prefix("cpu").is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())))
        .map(|e| e.path().join("cpufreq"))
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    v
}

/// Applies a power mode: the firmware's platform profile (fans, power
/// limits) where the laptop has one, and the processor's energy preference
/// (intel_pstate, amd-pstate) or, on older processors, its frequency
/// governor. Returns what was changed.
pub fn apply_profile(root: &Path, profile: Profile) -> Vec<String> {
    let mut done = Vec::new();
    let pp = root.join("firmware/acpi/platform_profile");
    if pp.exists() {
        let choices = read(&root.join("firmware/acpi/platform_profile_choices")).unwrap_or_default();
        let want: &[&str] = match profile {
            Profile::PowerSaver => &["low-power", "quiet", "cool"],
            Profile::Balanced => &["balanced"],
            Profile::Performance => &["performance", "balanced-performance"],
        };
        if let Some(w) = want.iter().find(|w| choices.split(' ').any(|c| c == **w)) {
            if fs::write(&pp, w).is_ok() {
                done.push(format!("platform profile {w}"));
            }
        }
    }
    let mut cpu = None;
    for d in cpu_dirs(root) {
        let epp = d.join("energy_performance_preference");
        if epp.exists() {
            let avail = read(&d.join("energy_performance_available_preferences")).unwrap_or_default();
            let w = match profile {
                Profile::PowerSaver => "power",
                Profile::Balanced => "balance_performance",
                Profile::Performance => "performance",
            };
            // "performance" is only accepted under the powersave governor.
            let _ = fs::write(d.join("scaling_governor"), "powersave");
            if avail.split(' ').any(|a| a == w) && fs::write(&epp, w).is_ok() {
                cpu = Some(format!("processor preference {w}"));
            }
        } else if d.join("scaling_governor").exists() {
            let avail = read(&d.join("scaling_available_governors")).unwrap_or_default();
            let has = |g: &str| avail.split(' ').any(|a| a == g);
            let w = match profile {
                Profile::Performance if has("performance") => "performance",
                _ if has("schedutil") => "schedutil",
                _ if has("ondemand") => "ondemand",
                _ => continue,
            };
            if fs::write(d.join("scaling_governor"), w).is_ok() {
                cpu = Some(format!("processor governor {w}"));
            }
        }
    }
    done.extend(cpu);
    done
}

/// Whether a screen other than the built-in one is connected (the lid then
/// follows `lid_docked`).
pub fn external_screen(root: &Path) -> bool {
    let Ok(e) = fs::read_dir(root.join("class/drm")) else { return false };
    e.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        let Some((_, conn)) = n.split_once('-') else { return false };
        let internal = ["eDP", "LVDS", "DSI"].iter().any(|i| conn.starts_with(i));
        !internal && read(&e.path().join("status")).as_deref() == Some("connected")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("powerd-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (p, v) in files {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, v).unwrap();
        }
        root
    }

    #[test]
    fn battery_and_ac() {
        let r = tree("battery", &[
            ("class/power_supply/AC/type", "Mains\n"),
            ("class/power_supply/AC/online", "0\n"),
            ("class/power_supply/BAT0/type", "Battery\n"),
            ("class/power_supply/BAT0/status", "Discharging\n"),
            ("class/power_supply/BAT0/capacity", "50\n"),
            ("class/power_supply/BAT0/energy_now", "20000000\n"),
            ("class/power_supply/BAT0/energy_full", "40000000\n"),
            ("class/power_supply/BAT0/power_now", "10000000\n"),
            ("class/power_supply/hidpp_battery_0/type", "Battery\n"),
            ("class/power_supply/hidpp_battery_0/scope", "Device\n"),
            ("class/power_supply/hidpp_battery_0/capacity", "5\n"),
        ]);
        let s = supply(&r);
        assert_eq!((s.ac, s.percent, s.state.as_str(), s.minutes), (Some(false), Some(50), "discharging", Some(120)));
        assert!(s.on_battery());
        fs::write(r.join("class/power_supply/AC/online"), "1").unwrap();
        fs::write(r.join("class/power_supply/BAT0/status"), "Charging").unwrap();
        let s = supply(&r);
        assert_eq!((s.ac, s.state.as_str(), s.minutes), (Some(true), "charging", Some(120)));
        assert!(!s.on_battery());
        let _ = fs::remove_dir_all(r);
    }

    #[test]
    fn desktop_has_no_battery() {
        let r = tree("desktop", &[("class/power_supply/.keep", "")]);
        let s = supply(&r);
        assert_eq!((s.ac, s.percent), (None, None));
        assert!(!s.on_battery());
        let _ = fs::remove_dir_all(r);
    }

    #[test]
    fn backlight_choice_and_levels() {
        let r = tree("backlight", &[
            ("class/backlight/intel_backlight/type", "raw\n"),
            ("class/backlight/intel_backlight/max_brightness", "1000\n"),
            ("class/backlight/intel_backlight/brightness", "500\n"),
            ("class/backlight/acpi_video0/type", "firmware\n"),
            ("class/backlight/acpi_video0/max_brightness", "15\n"),
            ("class/backlight/acpi_video0/brightness", "15\n"),
        ]);
        let b = backlight(&r).unwrap();
        assert!(b.ends_with("acpi_video0"));
        assert_eq!(brightness(&b), Some(100));
        assert_eq!(set_brightness(&b, 0).unwrap(), 1);
        assert_eq!(fs::read_to_string(b.join("brightness")).unwrap(), "1");
        set_brightness(&b, 50).unwrap();
        assert_eq!(fs::read_to_string(b.join("brightness")).unwrap(), "8");
        let _ = fs::remove_dir_all(r);
        // Never set, and the driver doesn't know the panel's level (amdgpu
        // on the Dell M4700): full, not 0%; a real actual level is used.
        let r = tree("backlight-unset", &[
            ("class/backlight/amdgpu_bl0/type", "raw
"),
            ("class/backlight/amdgpu_bl0/max_brightness", "65535
"),
            ("class/backlight/amdgpu_bl0/brightness", "0
"),
            ("class/backlight/amdgpu_bl0/actual_brightness", "65536
"),
        ]);
        let b = backlight(&r).unwrap();
        assert_eq!(brightness(&b), Some(100));
        fs::write(b.join("actual_brightness"), "32768
").unwrap();
        assert_eq!(brightness(&b), Some(50));
        let _ = fs::remove_dir_all(r);
    }

    #[test]
    fn profiles() {
        let r = tree("profiles", &[
            ("firmware/acpi/platform_profile", "balanced\n"),
            ("firmware/acpi/platform_profile_choices", "quiet balanced performance\n"),
            ("devices/system/cpu/cpu0/cpufreq/energy_performance_preference", "default\n"),
            ("devices/system/cpu/cpu0/cpufreq/energy_performance_available_preferences", "default performance balance_performance balance_power power\n"),
            ("devices/system/cpu/cpu0/cpufreq/scaling_governor", "powersave\n"),
            ("devices/system/cpu/cpu1/cpufreq/scaling_governor", "ondemand\n"),
            ("devices/system/cpu/cpu1/cpufreq/scaling_available_governors", "performance schedutil\n"),
            ("power/state", "freeze mem disk\n"),
            ("power/resume", "0:0\n"),
        ]);
        assert_eq!(profile_controls(&r), vec!["platform", "cpu"]);
        let done = apply_profile(&r, Profile::PowerSaver);
        assert_eq!(done[0], "platform profile quiet");
        assert_eq!(fs::read_to_string(r.join("devices/system/cpu/cpu0/cpufreq/energy_performance_preference")).unwrap(), "power");
        assert_eq!(fs::read_to_string(r.join("devices/system/cpu/cpu1/cpufreq/scaling_governor")).unwrap(), "schedutil");
        apply_profile(&r, Profile::Performance);
        assert_eq!(fs::read_to_string(r.join("devices/system/cpu/cpu1/cpufreq/scaling_governor")).unwrap(), "performance");
        assert!(can_sleep(&r));
        assert!(!can_hibernate(&r));
        let _ = fs::remove_dir_all(r);
    }
}

//! `[power]`: what the power button and the lid do, when the screen goes
//! off and the computer sleeps, battery warnings, and the power mode
//! (docs/hardware.md, Power). Read by transom-powerd and the compositor.

use crate::only_keys;
use std::time::Duration;
use transom_ini::{Document, Entry, Error, Section};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Sleep,
    Hibernate,
    Shutdown,
    Lock,
    Nothing,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Action::Sleep => "sleep",
            Action::Hibernate => "hibernate",
            Action::Shutdown => "shutdown",
            Action::Lock => "lock",
            Action::Nothing => "nothing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    PowerSaver,
    Balanced,
    Performance,
}

impl Profile {
    pub fn word(self) -> &'static str {
        match self {
            Profile::PowerSaver => "power-saver",
            Profile::Balanced => "balanced",
            Profile::Performance => "performance",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        match s.trim().to_ascii_lowercase().as_str() {
            "power-saver" => Some(Profile::PowerSaver),
            "balanced" => Some(Profile::Balanced),
            "performance" => Some(Profile::Performance),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Power {
    pub power_button: Action,
    pub lid: Action,
    pub lid_on_ac: Action,
    /// With another screen connected (a laptop on a desk).
    pub lid_docked: Action,
    /// None = never.
    pub screen_off_after: Option<Duration>,
    pub screen_off_after_on_battery: Option<Duration>,
    pub sleep_after: Option<Duration>,
    pub sleep_after_on_battery: Option<Duration>,
    /// Percentages.
    pub low_battery: u32,
    pub critical_battery: u32,
    pub critical_action: Action,
    pub profile: Profile,
    pub profile_on_battery: Profile,
}

const KEYS: [&str; 13] = [
    "power_button", "lid", "lid_on_ac", "lid_docked", "screen_off_after", "screen_off_after_on_battery", "sleep_after",
    "sleep_after_on_battery", "low_battery", "critical_battery", "critical_action", "profile", "profile_on_battery",
];

fn action(e: Option<&Entry>, default: Action, allowed: &[Action]) -> Result<Action, Error> {
    let Some(e) = e else { return Ok(default) };
    let v = e.value.trim().to_ascii_lowercase();
    allowed
        .iter()
        .copied()
        .find(|a| a.word() == v)
        .ok_or_else(|| e.error(format!("{} must be one of: {}", e.key, allowed.iter().map(|a| a.word()).collect::<Vec<_>>().join(", "))))
}

/// A time, or `never`/`0` for none.
fn after(e: Option<&Entry>, default: Option<Duration>) -> Result<Option<Duration>, Error> {
    let Some(e) = e else { return Ok(default) };
    let v = e.value.trim();
    if v.eq_ignore_ascii_case("never") || v == "0" {
        return Ok(None);
    }
    let d = e.as_duration()?;
    if d < Duration::from_secs(30) {
        return Err(e.error(format!("{} must be at least 30s, or never", e.key)));
    }
    Ok(Some(d))
}

fn percent(e: Option<&Entry>, default: u32) -> Result<u32, Error> {
    let Some(e) = e else { return Ok(default) };
    let n = e.value.trim().trim_end_matches('%').trim().parse::<u32>().map_err(|_| e.error(format!("{} must be a percentage, like 10%", e.key)))?;
    if n > 50 {
        return Err(e.error(format!("{} must be 50% or less", e.key)));
    }
    Ok(n)
}

fn profile(e: Option<&Entry>, default: Profile) -> Result<Profile, Error> {
    let Some(e) = e else { return Ok(default) };
    Profile::parse(&e.value).ok_or_else(|| e.error(format!("{} must be power-saver, balanced or performance", e.key)))
}

pub fn power(doc: &Document) -> Result<Power, Error> {
    let empty = Section::empty();
    let s = doc.section("power").unwrap_or(&empty);
    only_keys(s, &KEYS)?;
    use Action::*;
    let lid = action(s.get("lid"), Sleep, &[Sleep, Hibernate, Shutdown, Lock, Nothing])?;
    let prof = profile(s.get("profile"), Profile::Balanced)?;
    let p = Power {
        power_button: action(s.get("power_button"), Sleep, &[Sleep, Hibernate, Shutdown, Nothing])?,
        lid,
        lid_on_ac: action(s.get("lid_on_ac"), lid, &[Sleep, Hibernate, Shutdown, Lock, Nothing])?,
        lid_docked: action(s.get("lid_docked"), Nothing, &[Sleep, Hibernate, Shutdown, Lock, Nothing])?,
        screen_off_after: after(s.get("screen_off_after"), Some(Duration::from_secs(600)))?,
        screen_off_after_on_battery: after(s.get("screen_off_after_on_battery"), Some(Duration::from_secs(300)))?,
        sleep_after: after(s.get("sleep_after"), Some(Duration::from_secs(1800)))?,
        sleep_after_on_battery: after(s.get("sleep_after_on_battery"), Some(Duration::from_secs(900)))?,
        low_battery: percent(s.get("low_battery"), 10)?,
        critical_battery: percent(s.get("critical_battery"), 5)?,
        critical_action: action(s.get("critical_action"), Hibernate, &[Sleep, Hibernate, Shutdown])?,
        profile: prof,
        profile_on_battery: profile(s.get("profile_on_battery"), prof)?,
    };
    if p.critical_battery >= p.low_battery && p.low_battery > 0 {
        let e = s.get("critical_battery").or(s.get("low_battery")).unwrap();
        return Err(e.error("critical_battery must be lower than low_battery"));
    }
    Ok(p)
}

/// The power service's socket (transom-powerd).
pub const SOCKET: &str = "/run/transom/power.sock";

/// Keeps the computer from going to sleep for being idle while the returned
/// connection is held (dropping it lets go): a copy in progress, as
/// Windows' copies do. The screen still turns off. None if the power
/// service isn't there or refuses (someone not signed in at the computer).
pub fn stay_awake(why: &str) -> Option<std::os::unix::net::UnixStream> {
    use std::io::{BufRead, Write};
    let mut s = std::os::unix::net::UnixStream::connect(SOCKET).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    writeln!(s, "stay-awake {}", why.replace('\n', " ")).ok()?;
    let mut reply = String::new();
    std::io::BufReader::new(&s).read_line(&mut reply).ok()?;
    (reply.trim() == "ok").then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Power, Error> {
        power(&Document::parse(text, "test.ini").unwrap())
    }

    #[test]
    fn defaults_and_errors() {
        let p = parse("").unwrap();
        assert_eq!((p.power_button, p.lid, p.lid_on_ac, p.lid_docked), (Action::Sleep, Action::Sleep, Action::Sleep, Action::Nothing));
        assert_eq!(p.sleep_after_on_battery, Some(Duration::from_secs(900)));
        assert_eq!((p.low_battery, p.critical_battery, p.profile_on_battery), (10, 5, Profile::Balanced));
        let p = parse("[power]\nlid = lock\nsleep_after = never\nprofile = performance\nlow_battery = 20%\n").unwrap();
        assert_eq!((p.lid_on_ac, p.sleep_after, p.profile_on_battery, p.low_battery), (Action::Lock, None, Profile::Performance, 20));
        assert!(parse("[power]\npower_button = lock\n").is_err());
        assert!(parse("[power]\nscreen_off_after = 5s\n").is_err());
        assert!(parse("[power]\ncritical_battery = 15\n").is_err());
        assert!(parse("[power]\nbrightness = 5\n").is_err());
    }
}

//! Night light (R15): a warmer screen in the evening, through each screen's
//! gamma ramps, as Windows' Night light.
//!
//! The person's settings (`$HOME/Settings/desktop.ini`, `[desktop]`):
//! `night_light = off | on | sunset | hours` (sunset: from sunset to
//! sunrise where the time zone's main city is, from tzdata's zone1970.tab;
//! hours: `night_light_from` to `night_light_to`, 21:00 and 07:00 unless
//! set), and `night_light_strength`, 0 to 100 (50 unless set). The
//! compositor wakes once at the next change, not every minute.

use crate::state::{AnvilState, Backend};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Off,
    On,
    Sunset,
    Hours(u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub strength: u32,
}

fn minutes(v: &str) -> Option<u32> {
    let (h, m) = v.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn parse(text: &str) -> Settings {
    let mut get = std::collections::HashMap::new();
    let mut in_desktop = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_desktop = l.eq_ignore_ascii_case("[desktop]");
            continue;
        }
        if !in_desktop || l.starts_with(';') || l.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let v = v.split(" ;").next().unwrap_or(v);
            get.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let from = get.get("night_light_from").and_then(|v| minutes(v)).unwrap_or(21 * 60);
    let to = get.get("night_light_to").and_then(|v| minutes(v)).unwrap_or(7 * 60);
    let mode = match get.get("night_light").map(|v| v.to_ascii_lowercase()).as_deref() {
        Some("on" | "yes") => Mode::On,
        Some("sunset") => Mode::Sunset,
        Some("hours" | "schedule") => Mode::Hours(from, to),
        _ => Mode::Off,
    };
    let strength = get.get("night_light_strength").and_then(|v| v.parse().ok()).unwrap_or(50u32).min(100);
    Settings { mode, strength }
}

/// The colour temperature for a strength: 0 is 6500 K (no change), 100 is
/// 2700 K (Windows' strongest is about that warm).
pub fn kelvin(strength: u32) -> u32 {
    6500 - strength.min(100) * 38
}

/// Red, green and blue multipliers (0..1) for a colour temperature, from
/// Tanner Helland's fit of the black-body colours, against 6500 K.
pub fn factors(k: u32) -> (f64, f64, f64) {
    let t = k as f64 / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2) };
    let g = if t <= 66.0 { 99.470_802_586_1 * t.ln() - 161.119_568_166_1 } else { 288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2) };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    let c = |v: f64| (v / 255.0).clamp(0.0, 1.0);
    (c(r), c(g), c(b))
}

/// The gamma ramps (red, green, blue) of `size` steps for a temperature.
pub fn ramps(k: Option<u32>, size: usize) -> (Vec<u16>, Vec<u16>, Vec<u16>) {
    let (fr, fg, fb) = k.map(factors).unwrap_or((1.0, 1.0, 1.0));
    let step = |i: usize, f: f64| ((i as f64 / (size.max(2) - 1) as f64) * 65535.0 * f).round().clamp(0.0, 65535.0) as u16;
    ((0..size).map(|i| step(i, fr)).collect(), (0..size).map(|i| step(i, fg)).collect(), (0..size).map(|i| step(i, fb)).collect())
}

/// Sunrise and sunset in minutes after local midnight (NOAA's equations),
/// or None near the poles on days the sun doesn't rise or set.
pub fn sun_times(lat: f64, lon: f64, day_of_year: u32, utc_offset_min: i32) -> Option<(f64, f64)> {
    let g = 2.0 * std::f64::consts::PI / 365.0 * (day_of_year as f64 - 1.0);
    let eqtime = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    let decl = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin() - 0.002697 * (3.0 * g).cos() + 0.00148 * (3.0 * g).sin();
    let lat = lat.to_radians();
    let cos_ha = (90.833f64.to_radians().cos()) / (lat.cos() * decl.cos()) - lat.tan() * decl.tan();
    if !(-1.0..=1.0).contains(&cos_ha) {
        return None;
    }
    let ha = cos_ha.acos().to_degrees();
    let rise = 720.0 - 4.0 * (lon + ha) - eqtime + utc_offset_min as f64;
    let set = 720.0 - 4.0 * (lon - ha) - eqtime + utc_offset_min as f64;
    Some((rise.rem_euclid(1440.0), set.rem_euclid(1440.0)))
}

/// "-3352+15113" (zone1970.tab) as degrees.
fn coords(s: &str) -> Option<(f64, f64)> {
    let split = s[1..].find(['+', '-'])? + 1;
    let (lat, lon) = s.split_at(split);
    let deg = |v: &str, d: usize| -> Option<f64> {
        let sign = if v.starts_with('-') { -1.0 } else { 1.0 };
        let v = &v[1..];
        let whole: f64 = v.get(..d)?.parse().ok()?;
        let min: f64 = v.get(d..d + 2)?.parse().ok()?;
        let sec: f64 = v.get(d + 2..d + 4).and_then(|x| x.parse().ok()).unwrap_or(0.0);
        Some(sign * (whole + min / 60.0 + sec / 3600.0))
    };
    Some((deg(lat, 2)?, deg(lon, 3)?))
}

/// Where the time zone's main city is (the time zone set in Settings).
fn zone_place() -> Option<(f64, f64)> {
    let link = std::fs::read_link("/etc/localtime").ok()?;
    let name = link.to_string_lossy().split("zoneinfo/").nth(1)?.to_string();
    let tab = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab").ok()?;
    tab.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.get(2) == Some(&name.as_str())).then(|| coords(f[1])).flatten()
    })
}

/// Local minutes after midnight, day of the year (1-366) and the offset
/// from UTC in minutes.
fn local_now() -> (u32, u32, i32) {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    ((tm.tm_hour * 60 + tm.tm_min) as u32, tm.tm_yday as u32 + 1, (tm.tm_gmtoff / 60) as i32)
}

/// Whether a minute of the day is within from..to (which may pass midnight).
fn within(now: u32, from: u32, to: u32) -> bool {
    if from <= to { now >= from && now < to } else { now >= from || now < to }
}

/// Whether night light is on now, and the minutes until that changes.
pub fn state(s: &Settings, now: u32, day: u32, offset: i32, place: Option<(f64, f64)>) -> (bool, Option<u32>) {
    let (from, to) = match s.mode {
        Mode::Off => return (false, None),
        Mode::On => return (true, None),
        Mode::Hours(f, t) => (f, t),
        // Sunset to sunrise; without a place (or near the poles), the
        // hours' defaults.
        Mode::Sunset => match place.and_then(|(lat, lon)| sun_times(lat, lon, day, offset)) {
            Some((rise, set)) => (set.round() as u32 % 1440, rise.round() as u32 % 1440),
            None => (21 * 60, 7 * 60),
        },
    };
    let on = within(now, from, to);
    let next = if on { to } else { from };
    let wait = (next + 1440 - now) % 1440;
    (on, Some(wait.max(1)))
}

#[derive(Debug, Default)]
pub struct NightState {
    /// The temperature applied now (None: none).
    pub applied: Option<u32>,
    /// Bumped at each look, so an old timer does nothing.
    pub generation: u64,
}

impl<B: Backend + 'static> AnvilState<B> {
    /// Looks at the settings and the time, applies night light if that
    /// changed (or `force`: a screen came, the session came back), and
    /// sets a timer for the next change.
    pub fn night_update(&mut self, force: bool) {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
        let s = parse(&std::fs::read_to_string(home.join("Settings/desktop.ini")).unwrap_or_default());
        let (now, day, offset) = local_now();
        let place = if s.mode == Mode::Sunset { zone_place() } else { None };
        let (on, wait) = state(&s, now, day, offset, place);
        let want = on.then(|| kelvin(s.strength)).filter(|k| *k < 6500);
        if force || want != self.night.applied {
            if want != self.night.applied {
                match want {
                    Some(k) => tracing::info!("night light: on, {k} K"),
                    None => tracing::info!("night light: off"),
                }
            }
            self.night.applied = want;
            self.backend_data.set_night_light(want);
        }
        self.night.generation += 1;
        let generation = self.night.generation;
        if let Some(min) = wait {
            let _ = self.handle.insert_source(Timer::from_duration(Duration::from_secs(min as u64 * 60 + 5)), move |_, _, state| {
                if state.night.generation == generation {
                    state.night_update(false);
                }
                TimeoutAction::Drop
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read() {
        let s = parse("[desktop]\nnight_light = hours\nnight_light_from = 20:30\nnight_light_to = 6:00\nnight_light_strength = 80\n");
        assert_eq!(s.mode, Mode::Hours(20 * 60 + 30, 6 * 60));
        assert_eq!(s.strength, 80);
        assert_eq!(parse("").mode, Mode::Off);
        assert_eq!(parse("[other]\nnight_light = on\n").mode, Mode::Off);
        assert_eq!(parse("[desktop]\nnight_light = on\n").strength, 50);
    }

    #[test]
    fn warmer_with_strength() {
        assert_eq!(kelvin(0), 6500);
        assert_eq!(kelvin(100), 2700);
        let (r, g, b) = factors(kelvin(50));
        assert!(r > 0.99 && g < r && b < g, "{r} {g} {b}");
        let (r0, g0, b0) = factors(6500);
        assert!(r0 > 0.99 && g0 > 0.95 && b0 > 0.95);
        let (red, _, blue) = ramps(Some(3000), 256);
        assert_eq!(red[255], 65535);
        assert!(blue[255] < 40000);
        assert_eq!(ramps(None, 4).2, vec![0, 21845, 43690, 65535]);
    }

    #[test]
    fn hours_passing_midnight() {
        let s = Settings { mode: Mode::Hours(21 * 60, 7 * 60), strength: 50 };
        assert_eq!(state(&s, 22 * 60, 1, 0, None), (true, Some(9 * 60)));
        assert_eq!(state(&s, 12 * 60, 1, 0, None), (false, Some(9 * 60)));
        assert_eq!(state(&s, 6 * 60 + 59, 1, 0, None), (true, Some(1)));
    }

    #[test]
    fn sydney_sunset() {
        let (lat, lon) = coords("-3352+15113").unwrap();
        assert!((lat + 33.866).abs() < 0.01 && (lon - 151.216).abs() < 0.01);
        // 21 December, UTC+11: sunrise about 5:41, sunset about 20:05.
        let (rise, set) = sun_times(lat, lon, 355, 660).unwrap();
        assert!((rise - (5.0 * 60.0 + 41.0)).abs() < 6.0, "{rise}");
        assert!((set - (20.0 * 60.0 + 5.0)).abs() < 6.0, "{set}");
        // Near the pole in midsummer the sun doesn't set.
        assert_eq!(sun_times(78.2, 15.6, 172, 120), None);
    }
}

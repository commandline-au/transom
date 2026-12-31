//! The Clock's file (R16): `~/Settings/clock.ini`, its alarms, timers and
//! world clock cities. The Clock app writes it; the desktop shell reads it
//! and rings alarms and timers while the app is closed, and writes back what
//! it did (a once-alarm turned off, a timer that rang).
//!
//! Two programs write the file, so every change is a read-modify-write of
//! only the keys that changed, under a lock (a file in `$XDG_RUNTIME_DIR`,
//! not in Settings, so taking it doesn't wake every program watching that
//! folder), and the file is written beside and renamed, so a reader never
//! sees half of it. Comments and anything else in the file stay as they
//! were (transom-ini's edit keeps them).

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use transom_ini::edit;

/// The built-in sounds, as the file names them.
pub const SOUNDS: [&str; 4] = ["chimes", "beeps", "bell", "gentle"];

/// The snooze lengths offered, in minutes (0: no snooze).
pub const SNOOZES: [u32; 5] = [0, 5, 10, 15, 20];

/// The days as the file writes them, Monday first (as `Alarm::days`).
pub const DAY_KEYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

const HEADER: &str = "; Clock: alarms, timers and the world clock (written by the Clock app; the\n; desktop shell rings the alarms and timers).\n";

/// One alarm: `[alarm.<id>]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Alarm {
    /// The section's id (`[alarm.3]` is "3").
    pub id: String,
    pub name: String,
    /// The local time it rings, 24-hour.
    pub hour: u32,
    pub minute: u32,
    /// The days it repeats on, Monday first (`days[0]` Monday ... `days[6]`
    /// Sunday). None set: it rings once, at the time's next occurrence.
    pub days: [bool; 7],
    /// One of `SOUNDS`.
    pub sound: String,
    /// Minutes a snooze lasts; 0 offers no snooze.
    pub snooze: u32,
    pub on: bool,
}

/// One timer: `[timer.<id>]`. Running, it has `ends`; paused, `left`;
/// neither, it is stopped at its full length.
#[derive(Debug, Clone, PartialEq)]
pub struct Timer {
    pub id: String,
    pub name: String,
    /// Its length in seconds.
    pub seconds: u64,
    /// While running: when it rings (Unix seconds, UTC).
    pub ends: Option<u64>,
    /// While paused: the seconds left.
    pub left: Option<u64>,
}

/// Everything in `clock.ini`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClockFile {
    /// `[clock] wake_on_battery`: alarms may wake a laptop on battery.
    pub wake_on_battery: bool,
    pub alarms: Vec<Alarm>,
    pub timers: Vec<Timer>,
    /// `[world] cities`: zone names such as `Europe/London`, in order.
    pub cities: Vec<String>,
}

impl Alarm {
    /// A new alarm as the app offers it: 07:00, once, chimes, 10 minutes'
    /// snooze, on.
    pub fn new(id: &str) -> Alarm {
        Alarm { id: id.to_string(), name: "Alarm".into(), hour: 7, minute: 0, days: [false; 7], sound: "chimes".into(), snooze: 10, on: true }
    }

    /// Rings once (no repeat days): the shell turns it off after it rings.
    pub fn once(&self) -> bool {
        !self.days.iter().any(|d| *d)
    }

    /// `07:00`, as the file has it.
    pub fn time_text(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// `mon tue wed`, as the file has it.
    pub fn days_text(&self) -> String {
        DAY_KEYS.iter().zip(self.days).filter(|(_, on)| *on).map(|(k, _)| *k).collect::<Vec<_>>().join(" ")
    }
}

impl Timer {
    pub fn new(id: &str, name: &str, seconds: u64) -> Timer {
        Timer { id: id.to_string(), name: name.to_string(), seconds, ends: None, left: None }
    }

    pub fn running(&self) -> bool {
        self.ends.is_some()
    }

    pub fn paused(&self) -> bool {
        self.ends.is_none() && self.left.is_some()
    }

    /// Seconds left at `now` (fractions kept, for a smooth countdown); 0 once
    /// it is due.
    pub fn remaining(&self, now: SystemTime) -> f64 {
        match (self.ends, self.left) {
            (Some(e), _) => {
                let now = now.duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
                (e as f64 - now).max(0.0)
            }
            (None, Some(l)) => l as f64,
            (None, None) => self.seconds as f64,
        }
    }
}

impl ClockFile {
    pub fn alarm(&self, id: &str) -> Option<&Alarm> {
        self.alarms.iter().find(|a| a.id == id)
    }

    pub fn timer(&self, id: &str) -> Option<&Timer> {
        self.timers.iter().find(|t| t.id == id)
    }

    /// An id no alarm has yet: one more than the highest number used.
    pub fn new_alarm_id(&self) -> String {
        next_id(self.alarms.iter().map(|a| a.id.as_str()))
    }

    pub fn new_timer_id(&self) -> String {
        next_id(self.timers.iter().map(|t| t.id.as_str()))
    }

    /// The alarm that rings next (of those on), and when.
    pub fn next_alarm(&self, now: SystemTime) -> Option<(&Alarm, SystemTime)> {
        self.alarms.iter().filter_map(|a| Some((a, next_ring(a, now)?))).min_by_key(|(_, t)| *t)
    }
}

fn next_id<'a>(ids: impl Iterator<Item = &'a str>) -> String {
    (ids.filter_map(|i| i.parse::<u64>().ok()).max().unwrap_or(0) + 1).to_string()
}

#[cfg(test)]
thread_local! {
    /// The tests' own file (each test runs on its own thread).
    static TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// `~/Settings/clock.ini`.
pub fn path() -> PathBuf {
    #[cfg(test)]
    if let Some(p) = TEST_PATH.with(|p| p.borrow().clone()) {
        return p;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join("Settings").join("clock.ini")
}

/// Reads the file; a missing or unreadable file reads as empty.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn load() -> ClockFile {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

fn yes(v: Option<&str>, default: bool) -> bool {
    match v.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if ["yes", "true", "on", "1"].contains(&v.as_str()) => true,
        Some(v) if ["no", "false", "off", "0"].contains(&v.as_str()) => false,
        _ => default,
    }
}

/// `07:00` as (7, 0).
pub fn parse_time(v: &str) -> Option<(u32, u32)> {
    let (h, m) = v.trim().split_once(':')?;
    let (h, m) = (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// Parses the file's text. Settings that can't be read take their defaults
/// (a broken alarm still shows, so it can be fixed or deleted); a file that
/// isn't valid INI reads as empty.
pub fn parse(text: &str) -> ClockFile {
    let Ok(doc) = transom_ini::Document::parse(text, "clock.ini") else { return ClockFile::default() };
    let mut f = ClockFile { wake_on_battery: yes(doc.value("clock", "wake_on_battery"), false), ..ClockFile::default() };
    for (id, s) in doc.sections_under("alarm") {
        let mut a = Alarm::new(id);
        a.name = s.value("name").map(str::trim).unwrap_or("").to_string();
        if let Some((h, m)) = s.value("time").and_then(parse_time) {
            (a.hour, a.minute) = (h, m);
        }
        a.days = [false; 7];
        for d in s.value("days").unwrap_or("").split([' ', ',', '\t']) {
            let d = d.trim().to_ascii_lowercase();
            if let Some(i) = DAY_KEYS.iter().position(|k| d.starts_with(k)) {
                a.days[i] = true;
            }
        }
        let sound = s.value("sound").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
        a.sound = if SOUNDS.contains(&sound.as_str()) { sound } else { "chimes".into() };
        a.snooze = s.value("snooze").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        a.on = yes(s.value("on"), true);
        f.alarms.push(a);
    }
    for (id, s) in doc.sections_under("timer") {
        let mut t = Timer::new(id, s.value("name").map(str::trim).unwrap_or(""), s.value("seconds").and_then(|v| v.trim().parse().ok()).unwrap_or(0));
        t.ends = s.value("ends").and_then(|v| v.trim().parse().ok());
        t.left = s.value("left").and_then(|v| v.trim().parse().ok());
        f.timers.push(t);
    }
    if let Some(e) = doc.get("world", "cities") {
        f.cities = e.as_list();
    }
    f
}

/// A name as one tidy line (the file has one line per value).
fn clean(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

fn alarm_section(id: &str) -> String {
    format!("alarm.{id}")
}

fn timer_section(id: &str) -> String {
    format!("timer.{id}")
}

/// Sets an alarm's every setting in `text` (its section made if new).
fn put_alarm(text: &str, a: &Alarm) -> Result<String, String> {
    let s = alarm_section(&a.id);
    let mut t = edit::set(text, &s, "name", &clean(&a.name))?;
    t = edit::set(&t, &s, "time", &a.time_text())?;
    t = edit::set(&t, &s, "days", &a.days_text())?;
    t = edit::set(&t, &s, "sound", &a.sound)?;
    t = edit::set(&t, &s, "snooze", &a.snooze.to_string())?;
    edit::set(&t, &s, "on", if a.on { "yes" } else { "no" })
}

/// Sets a timer's settings in `text`; `ends` and `left` are removed when
/// not in force.
fn put_timer(text: &str, tm: &Timer) -> Result<String, String> {
    let s = timer_section(&tm.id);
    let mut t = edit::set(text, &s, "name", &clean(&tm.name))?;
    t = edit::set(&t, &s, "seconds", &tm.seconds.to_string())?;
    t = match tm.ends {
        Some(e) => edit::set(&t, &s, "ends", &e.to_string())?,
        None => edit::unset(&t, &s, "ends")?,
    };
    match tm.left {
        Some(l) if tm.ends.is_none() => edit::set(&t, &s, "left", &l.to_string()),
        _ => edit::unset(&t, &s, "left"),
    }
}

fn section_exists(text: &str, section: &str) -> bool {
    transom_ini::Document::parse(text, "clock.ini").is_ok_and(|d| d.section(section).is_some())
}

/// Changes the file under the lock: `f` gets its text now (the header
/// comment alone when it doesn't exist yet) and gives the new text.
fn modify(f: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    let p = path();
    let _lock = Lock::take();
    let old = std::fs::read_to_string(&p).ok();
    let base = old.clone().unwrap_or_else(|| HEADER.to_string());
    let new = f(&base)?;
    if old.as_deref() == Some(new.as_str()) {
        return Ok(());
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Written beside and renamed, so a program reading it never sees half a file.
    let tmp = p.with_extension("ini.new");
    std::fs::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The writers' lock (flock on a file in the runtime folder), held until
/// dropped. When it can't be had, changes go ahead unlocked: a rare clash
/// is better than an alarm that can't be saved.
struct Lock(Option<std::fs::File>);

impl Lock {
    fn take() -> Lock {
        use std::os::fd::AsRawFd;
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        #[cfg(test)]
        let dir = path().parent().map(PathBuf::from).unwrap_or(dir);
        let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("transom-clock.lock")).ok();
        if let Some(f) = &file {
            unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
        }
        Lock(file)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        if let Some(f) = &self.0 {
            unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN) };
        }
    }
}

/// Writes the whole of `file`: every alarm, timer and city, removing alarm
/// and timer sections it doesn't have. Comments stay. Prefer the narrower
/// calls below, which change only what changed, when another program may
/// have written in between.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn save(file: &ClockFile) -> Result<(), String> {
    modify(|text| {
        let mut t = edit::set(text, "clock", "wake_on_battery", if file.wake_on_battery { "yes" } else { "no" })?;
        let old = parse(&t);
        for a in old.alarms.iter().filter(|a| file.alarm(&a.id).is_none()) {
            t = edit::remove_section(&t, &alarm_section(&a.id))?;
        }
        for tm in old.timers.iter().filter(|tm| file.timer(&tm.id).is_none()) {
            t = edit::remove_section(&t, &timer_section(&tm.id))?;
        }
        for a in &file.alarms {
            t = put_alarm(&t, a)?;
        }
        for tm in &file.timers {
            t = put_timer(&t, tm)?;
        }
        edit::set(&t, "world", "cities", &file.cities.join(", "))
    })
}

/// Adds an alarm, or replaces every setting of an existing one.
pub fn save_alarm(a: &Alarm) -> Result<(), String> {
    modify(|text| put_alarm(text, a))
}

pub fn remove_alarm(id: &str) -> Result<(), String> {
    modify(|text| edit::remove_section(text, &alarm_section(id)))
}

/// Turns an alarm on or off (only its `on` changes). Nothing happens if it
/// has been deleted meanwhile.
pub fn set_alarm_on(id: &str, on: bool) -> Result<(), String> {
    modify(|text| if section_exists(text, &alarm_section(id)) { edit::set(text, &alarm_section(id), "on", if on { "yes" } else { "no" }) } else { Ok(text.to_string()) })
}

/// For the shell: a once-alarm has rung, so it is turned off.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn set_alarm_off(id: &str) -> Result<(), String> {
    set_alarm_on(id, false)
}

/// Adds a timer or replaces its settings (`ends` and `left` as given).
pub fn save_timer(t: &Timer) -> Result<(), String> {
    modify(|text| put_timer(text, t))
}

pub fn remove_timer(id: &str) -> Result<(), String> {
    modify(|text| edit::remove_section(text, &timer_section(id)))
}

/// Starts, pauses or resets a timer: only its `ends` and `left` change.
/// Nothing happens if it has been removed meanwhile.
pub fn set_timer_state(id: &str, ends: Option<u64>, left: Option<u64>) -> Result<(), String> {
    modify(|text| {
        let s = timer_section(id);
        if !section_exists(text, &s) {
            return Ok(text.to_string());
        }
        let t = match ends {
            Some(e) => edit::set(text, &s, "ends", &e.to_string())?,
            None => edit::unset(text, &s, "ends")?,
        };
        match left {
            Some(l) if ends.is_none() => edit::set(&t, &s, "left", &l.to_string()),
            _ => edit::unset(&t, &s, "left"),
        }
    })
}

/// For the shell: a timer has rung, so it stops, back at its full length.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn timer_rang(id: &str) -> Result<(), String> {
    set_timer_state(id, None, None)
}

/// The world clock's cities, in order.
pub fn set_cities(zones: &[String]) -> Result<(), String> {
    modify(|text| edit::set(text, "world", "cities", &zones.join(", ")))
}

pub fn set_wake_on_battery(on: bool) -> Result<(), String> {
    modify(|text| edit::set(text, "clock", "wake_on_battery", if on { "yes" } else { "no" }))
}

/// Local time as the C library has it (the session's time zone, summer
/// time included); a trait so the tests can use a zone of their own.
trait Local {
    /// (year, month, day, weekday with Monday 0) at `t`.
    fn date(&self, t: i64) -> (i32, u32, u32, u32);
    /// (year, month, day, hour, minute) of `t`.
    fn wall(&self, t: i64) -> (i32, u32, u32, u32, u32);
    /// Candidate moments for a local wall time: when the clock shows it
    /// (one, or two when summer time ends), or, in the hour skipped when
    /// summer time starts, the time it maps forward to.
    fn moments(&self, y: i32, m: u32, d: u32, h: u32, min: u32) -> Vec<i64>;
}

struct Libc;

impl Libc {
    fn tm(t: i64) -> libc::tm {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let secs = t as libc::time_t;
        unsafe { libc::localtime_r(&secs, &mut tm) };
        tm
    }
}

impl Local for Libc {
    fn date(&self, t: i64) -> (i32, u32, u32, u32) {
        let tm = Libc::tm(t);
        (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, (tm.tm_wday as u32 + 6) % 7)
    }

    fn wall(&self, t: i64) -> (i32, u32, u32, u32, u32) {
        let tm = Libc::tm(t);
        (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32)
    }

    fn moments(&self, y: i32, m: u32, d: u32, h: u32, min: u32) -> Vec<i64> {
        // mktime asked for standard and for summer time, then with neither
        // given (which maps a skipped time forward).
        [0, 1, -1]
            .iter()
            .filter_map(|&isdst| {
                let mut tm: libc::tm = unsafe { std::mem::zeroed() };
                tm.tm_year = y - 1900;
                tm.tm_mon = m as i32 - 1;
                tm.tm_mday = d as i32;
                tm.tm_hour = h as i32;
                tm.tm_min = min as i32;
                tm.tm_isdst = isdst;
                let t = unsafe { libc::mktime(&mut tm) };
                (t != -1).then_some(t as i64)
            })
            .collect()
    }
}

/// When an alarm rings next, strictly after `now`: today or a later day it
/// repeats on (any day for a once-alarm), at its local time. Daylight saving
/// is followed: a time skipped when the clocks go forward rings at the time
/// it maps to (02:30 becomes 03:30); a time that happens twice when they go
/// back rings at the first. None for an alarm that is off.
pub fn next_ring(alarm: &Alarm, now: SystemTime) -> Option<SystemTime> {
    next_ring_in(&Libc, alarm, now)
}

fn next_ring_in(local: &dyn Local, alarm: &Alarm, now: SystemTime) -> Option<SystemTime> {
    if !alarm.on || alarm.hour > 23 || alarm.minute > 59 {
        return None;
    }
    let now_s = now.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let (y, m, d, _) = local.date(now_s);
    let today = crate::clock::tz::days_from_civil(y, m, d);
    // Eight days covers a weekly alarm whose time today has passed.
    for i in 0..=8 {
        let day = today + i;
        let (y, m, d) = crate::clock::tz::civil_from_days(day);
        // 1970-01-01 was a Thursday: Monday-first weekday 3.
        let wd = (day + 3).rem_euclid(7) as usize;
        if !alarm.once() && !alarm.days[wd] {
            continue;
        }
        let mut found = local.moments(y, m, d, alarm.hour, alarm.minute);
        found.sort();
        found.dedup();
        // The first moment the clock really shows that time; otherwise (in
        // a skipped hour) the time it maps to, if it is still that day.
        let exact = found.iter().copied().find(|&t| local.wall(t) == (y, m, d, alarm.hour, alarm.minute));
        let t = exact.or_else(|| found.iter().copied().filter(|&t| local.date(t).0 == y && local.date(t).1 == m && local.date(t).2 == d).max());
        if let Some(t) = t.filter(|&t| t > now_s) {
            return Some(UNIX_EPOCH + Duration::from_secs(t as u64));
        }
    }
    None
}

/// "7 h 12 min", "12 min", "less than a minute": how long until something,
/// rounded up to the minute (as Windows' Clock says "Rings in ...").
pub fn until_text(secs: u64) -> String {
    let mins = secs.div_ceil(60);
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    if secs < 60 {
        return "less than a minute".into();
    }
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(if d == 1 { "1 day".to_string() } else { format!("{d} days") });
    }
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 {
        parts.push(format!("{m} min"));
    }
    parts.join(" ")
}

/// How an alarm's days read: "Only once", "Every day", "Weekdays",
/// "Weekends", or "Mon, Wed, Fri".
pub fn days_label(days: &[bool; 7]) -> String {
    const SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    match days {
        [false, false, false, false, false, false, false] => "Only once".into(),
        [true, true, true, true, true, true, true] => "Every day".into(),
        [true, true, true, true, true, false, false] => "Weekdays".into(),
        [false, false, false, false, false, true, true] => "Weekends".into(),
        _ => SHORT.iter().zip(days).filter(|(_, on)| **on).map(|(s, _)| *s).collect::<Vec<_>>().join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::tz::{civil_from_days, days_from_civil};

    /// A zone for the tests: UTC+10, or +11 in "summer" from 1 October 02:00
    /// standard time (to 03:00) to 1 April 03:00 summer time (back to 02:00),
    /// much as Sydney's (with fixed dates, so tests are easy to read).
    struct TestZone;

    impl TestZone {
        fn offset(t: i64) -> i64 {
            let (y, ..) = civil_from_days((t + 10 * 3600).div_euclid(86400));
            let start = days_from_civil(y, 10, 1) * 86400 + 2 * 3600 - 10 * 3600;
            let end = days_from_civil(y, 4, 1) * 86400 + 3 * 3600 - 11 * 3600;
            if t >= start || t < end { 11 * 3600 } else { 10 * 3600 }
        }
    }

    impl Local for TestZone {
        fn date(&self, t: i64) -> (i32, u32, u32, u32) {
            let day = (t + Self::offset(t)).div_euclid(86400);
            let (y, m, d) = civil_from_days(day);
            (y, m, d, (day + 3).rem_euclid(7) as u32)
        }

        fn wall(&self, t: i64) -> (i32, u32, u32, u32, u32) {
            let l = t + Self::offset(t);
            let (y, m, d) = civil_from_days(l.div_euclid(86400));
            let s = l.rem_euclid(86400);
            (y, m, d, (s / 3600) as u32, (s / 60 % 60) as u32)
        }

        fn moments(&self, y: i32, m: u32, d: u32, h: u32, min: u32) -> Vec<i64> {
            let wall = days_from_civil(y, m, d) * 86400 + (h * 3600 + min * 60) as i64;
            // As mktime: read as standard and as summer time.
            vec![wall - 10 * 3600, wall - 11 * 3600]
        }
    }

    /// Unix time of a wall time in the test zone (the first if it happens twice).
    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> SystemTime {
        let mut ms = TestZone.moments(y, m, d, h, min);
        ms.sort();
        let t = ms.into_iter().find(|&t| TestZone.wall(t) == (y, m, d, h, min)).unwrap();
        UNIX_EPOCH + Duration::from_secs(t as u64)
    }

    fn alarm(h: u32, m: u32, days: &str) -> Alarm {
        let mut a = Alarm::new("1");
        (a.hour, a.minute) = (h, m);
        for (i, k) in DAY_KEYS.iter().enumerate() {
            a.days[i] = days.split_whitespace().any(|d| d == *k);
        }
        a
    }

    fn next(a: &Alarm, now: SystemTime) -> Option<(i32, u32, u32, u32, u32)> {
        next_ring_in(&TestZone, a, now).map(|t| TestZone.wall(t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64))
    }

    #[test]
    fn once_rings_at_the_next_occurrence() {
        // Wednesday 15 July 2026.
        let a = alarm(7, 0, "");
        assert_eq!(next(&a, local(2026, 7, 15, 6, 0)), Some((2026, 7, 15, 7, 0)));
        assert_eq!(next(&a, local(2026, 7, 15, 7, 0)), Some((2026, 7, 16, 7, 0)), "strictly after now");
        assert_eq!(next(&a, local(2026, 7, 15, 23, 0)), Some((2026, 7, 16, 7, 0)));
        let mut off = a.clone();
        off.on = false;
        assert_eq!(next(&off, local(2026, 7, 15, 6, 0)), None);
    }

    #[test]
    fn repeat_days() {
        // 15 July 2026 is a Wednesday.
        assert_eq!(TestZone.date(local(2026, 7, 15, 12, 0).duration_since(UNIX_EPOCH).unwrap().as_secs() as i64).3, 2);
        let weekdays = alarm(6, 30, "mon tue wed thu fri");
        // Friday evening: Monday morning next.
        assert_eq!(next(&weekdays, local(2026, 7, 17, 20, 0)), Some((2026, 7, 20, 6, 30)));
        // Wednesday before the time: today.
        assert_eq!(next(&weekdays, local(2026, 7, 15, 6, 29)), Some((2026, 7, 15, 6, 30)));
        // Only Wednesdays, after today's: a week on.
        let wed = alarm(6, 30, "wed");
        assert_eq!(next(&wed, local(2026, 7, 15, 6, 31)), Some((2026, 7, 22, 6, 30)));
        let sun = alarm(9, 0, "sun");
        assert_eq!(next(&sun, local(2026, 7, 15, 12, 0)), Some((2026, 7, 19, 9, 0)));
    }

    #[test]
    fn midnight_wrap() {
        let a = alarm(0, 0, "");
        assert_eq!(next(&a, local(2026, 7, 15, 23, 59)), Some((2026, 7, 16, 0, 0)));
        // The end of a month and a year.
        assert_eq!(next(&a, local(2026, 12, 31, 23, 30)), Some((2027, 1, 1, 0, 0)));
        let late = alarm(23, 59, "sat");
        assert_eq!(next(&late, local(2026, 7, 18, 23, 59)), Some((2026, 7, 25, 23, 59)));
        // A Monday alarm on Sunday night rings just after midnight.
        let mon = alarm(0, 5, "mon");
        assert_eq!(next(&mon, local(2026, 7, 19, 23, 0)), Some((2026, 7, 20, 0, 5)));
    }

    #[test]
    fn daylight_saving() {
        // Clocks go forward at 02:00 on 1 October: 02:30 doesn't happen,
        // so it rings at 03:30.
        let a = alarm(2, 30, "");
        assert_eq!(next(&a, local(2026, 9, 30, 22, 0)), Some((2026, 10, 1, 3, 30)));
        // 07:00 the morning after the change is still 07:00 by the clock.
        let b = alarm(7, 0, "");
        let rang = next_ring_in(&TestZone, &b, local(2026, 9, 30, 22, 0)).unwrap();
        assert_eq!(TestZone.wall(rang.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64), (2026, 10, 1, 7, 0));
        // Eight hours, not nine: the clock lost one.
        assert_eq!(rang.duration_since(local(2026, 9, 30, 22, 0)).unwrap().as_secs(), 8 * 3600);
        // Clocks go back at 03:00 on 1 April: 02:30 happens twice; the
        // first rings.
        let c = alarm(2, 30, "");
        let first = next_ring_in(&TestZone, &c, local(2026, 3, 31, 22, 0)).unwrap();
        assert_eq!(first, local(2026, 4, 1, 2, 30));
        assert_eq!(first.duration_since(local(2026, 3, 31, 22, 0)).unwrap().as_secs(), 4 * 3600 + 1800);
    }

    #[test]
    fn the_c_librarys_zone() {
        // Whatever this computer's zone: the alarm rings later, within a
        // week and a day, at 07:00 by the local clock.
        let a = alarm(7, 0, "tue");
        let now = SystemTime::now();
        let t = next_ring(&a, now).unwrap();
        assert!(t > now && t.duration_since(now).unwrap().as_secs() <= 8 * 86400);
        let (_, _, _, h, m) = Libc.wall(t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64);
        assert_eq!((h, m), (7, 0));
        assert_eq!(Libc.date(t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64).3, 1);
    }

    #[test]
    fn file_round_trip() {
        let text = "; mine\n[clock]\nwake_on_battery = yes\n[alarm.1]\nname = Wake up\ntime = 07:00\ndays = mon tue wed thu fri\nsound = bell\nsnooze = 10\non = yes\n[alarm.2]\nname = Once\ntime = 25:00\ndays =\nsound = trumpet\non = no\n[timer.1]\nname = Tea\nseconds = 300\nends = 1797400000\n[timer.2]\nname = Eggs\nseconds = 420\nleft = 120\n[world]\ncities = Europe/London, America/New_York\n";
        let f = parse(text);
        assert!(f.wake_on_battery);
        assert_eq!(f.alarms.len(), 2);
        let a = &f.alarms[0];
        assert_eq!((a.name.as_str(), a.hour, a.minute, a.sound.as_str(), a.snooze, a.on), ("Wake up", 7, 0, "bell", 10, true));
        assert_eq!(a.days, [true, true, true, true, true, false, false]);
        assert_eq!(a.days_text(), "mon tue wed thu fri");
        let b = &f.alarms[1];
        assert!(b.once() && !b.on);
        assert_eq!((b.hour, b.sound.as_str()), (7, "chimes"), "bad values take defaults");
        assert!(f.timers[0].running() && !f.timers[0].paused());
        assert!(f.timers[1].paused());
        assert_eq!(f.timers[1].remaining(SystemTime::now()), 120.0);
        assert_eq!(f.cities, ["Europe/London", "America/New_York"]);
        assert_eq!(f.new_alarm_id(), "3");
        // Written back, it reads the same, and the comment stays.
        let mut t = text.to_string();
        for a in &f.alarms {
            t = put_alarm(&t, a).unwrap();
        }
        for tm in &f.timers {
            t = put_timer(&t, tm).unwrap();
        }
        let again = parse(&t);
        assert_eq!(again.alarms[0], f.alarms[0]);
        assert_eq!(again.timers, f.timers);
        assert!(t.starts_with("; mine\n"));
    }

    #[test]
    fn days_and_durations_read_well() {
        assert_eq!(days_label(&[false; 7]), "Only once");
        assert_eq!(days_label(&[true; 7]), "Every day");
        assert_eq!(days_label(&[true, true, true, true, true, false, false]), "Weekdays");
        assert_eq!(days_label(&[true, false, true, false, true, false, false]), "Mon, Wed, Fri");
        assert_eq!(until_text(7 * 3600 + 11 * 60 + 5), "7 h 12 min");
        assert_eq!(until_text(3600), "1 h");
        assert_eq!(until_text(30), "less than a minute");
        assert_eq!(until_text(86400 + 60), "1 day 1 min");
    }

    #[test]
    fn changes_keep_what_others_wrote() {
        // A file of its own, so the person's is never touched.
        let dir = std::env::temp_dir().join(format!("transom-clock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        TEST_PATH.with(|p| *p.borrow_mut() = Some(dir.join("Settings").join("clock.ini")));
        let mut a = Alarm::new("1");
        a.name = "Wake\nup".into();
        save_alarm(&a).unwrap();
        save_timer(&Timer { ends: Some(1_797_400_000), ..Timer::new("1", "Tea", 300) }).unwrap();
        let text = std::fs::read_to_string(path()).unwrap();
        assert!(text.starts_with("; Clock: alarms"), "a new file gets the header");
        // The shell turns the alarm off and stops the timer ...
        set_alarm_off("1").unwrap();
        timer_rang("1").unwrap();
        // ... while the app changes only a city.
        set_cities(&["Europe/London".into()]).unwrap();
        let f = load();
        assert_eq!(f.alarms[0].name, "Wake up");
        assert!(!f.alarms[0].on);
        assert_eq!(f.timers[0].ends, None);
        assert_eq!(f.timers[0].seconds, 300);
        assert_eq!(f.cities, ["Europe/London"]);
        // Pausing keeps only `left`; a removed timer isn't brought back.
        set_timer_state("1", None, Some(42)).unwrap();
        assert_eq!(load().timers[0].left, Some(42));
        remove_timer("1").unwrap();
        timer_rang("1").unwrap();
        set_alarm_off("9").unwrap();
        assert!(load().timers.is_empty());
        assert!(load().alarm("9").is_none());
        // The whole file: an alarm left out is removed.
        let mut f = load();
        f.alarms.clear();
        f.wake_on_battery = true;
        save(&f).unwrap();
        let f = load();
        assert!(f.alarms.is_empty() && f.wake_on_battery);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

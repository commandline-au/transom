//! Time zones for the world clock (R16): a small reader for the system's
//! zoneinfo files (TZif, RFC 8536), so the time in London or New York can be
//! shown without changing the process's own time zone (the C library has
//! only one, set through `TZ`, which every thread shares).
//!
//! Version 2 and 3 files carry a 64-bit section after the old 32-bit one;
//! that is the one read. Times after the last transition follow the POSIX
//! TZ string at the file's end (zoneinfo built "slim", as Arch's is, keeps
//! only a few transitions and leaves the rest to that rule).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const ZONEINFO: &str = "/usr/share/zoneinfo";

/// A parsed zone: its transitions, the offsets they lead to, and the rule
/// for times after the last of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    /// Transition times (Unix seconds, UTC), ascending.
    times: Vec<i64>,
    /// For each transition, the index of the offset in force from then on.
    kinds: Vec<u8>,
    /// Offsets in seconds east of UTC, with whether each is summer time.
    offsets: Vec<(i32, bool)>,
    /// The footer's POSIX TZ rule, if the file has a usable one.
    rule: Option<Rule>,
}

/// A POSIX TZ string such as `AEST-10AEDT,M10.1.0,M4.1.0/3`.
#[derive(Debug, Clone, PartialEq)]
struct Rule {
    /// Standard time's offset, seconds east of UTC.
    std: i32,
    /// Summer time's offset and when it starts and ends, if it has one.
    dst: Option<(i32, Day, i32, Day, i32)>,
}

/// The day a summer time rule changes on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Day {
    /// `Jn`: day 1 to 365, 29 February never counted.
    Julian(u32),
    /// `n`: day 0 to 365, 29 February counted.
    Zero(u32),
    /// `Mm.w.d`: month, week (5 = the last), weekday (0 = Sunday).
    Month(u32, u32, u32),
}

/// The offset from UTC (seconds east) of a zone such as `Europe/London` at
/// a moment, transitions and summer time included. None when the zone's
/// file can't be read.
// For the desktop shell and its clock widget (not used by the app itself).
#[allow(dead_code)]
pub fn offset(zone: &str, at: SystemTime) -> Option<i32> {
    Some(Zone::load(zone)?.offset_at(at))
}

impl Zone {
    /// Reads `/usr/share/zoneinfo/<zone>`. Names are checked first, so a
    /// name from a settings file can't reach outside the zoneinfo folder.
    pub fn load(zone: &str) -> Option<Zone> {
        if zone.is_empty() || zone.starts_with('/') || zone.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
            return None;
        }
        let data = std::fs::read(Path::new(ZONEINFO).join(zone)).ok()?;
        Zone::parse(&data)
    }

    /// Parses a TZif file's bytes.
    pub fn parse(data: &[u8]) -> Option<Zone> {
        let (v1, version) = header(data)?;
        let v1_len = v1.data_len(4);
        if version >= b'2' {
            let rest = data.get(44 + v1_len..)?;
            let (v2, _) = header(rest)?;
            let body = rest.get(44..)?;
            let mut zone = v2.read(body, 8)?;
            let footer = body.get(v2.data_len(8)..).unwrap_or(&[]);
            zone.rule = parse_footer(footer);
            Some(zone)
        } else {
            v1.read(data.get(44..)?, 4)
        }
    }

    /// The offset (seconds east of UTC) in force at `at`.
    pub fn offset_at(&self, at: SystemTime) -> i32 {
        let t = unix(at);
        self.offset_at_unix(t)
    }

    fn offset_at_unix(&self, t: i64) -> i32 {
        match self.times.iter().rposition(|&tt| tt <= t) {
            // After the last transition the footer's rule speaks, if any.
            Some(i) if i + 1 == self.times.len() && self.rule.is_some() => self.rule.as_ref().map(|r| r.offset(t)).unwrap_or(0),
            Some(i) => self.offsets.get(self.kinds[i] as usize).map(|o| o.0).unwrap_or(0),
            None if self.times.is_empty() && self.rule.is_some() => self.rule.as_ref().map(|r| r.offset(t)).unwrap_or(0),
            // Before the first transition: the first offset (RFC 8536 3.2).
            None => self.offsets.first().map(|o| o.0).unwrap_or(0),
        }
    }
}

/// Seconds since 1970 (negative before).
fn unix(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// A TZif header's counts.
struct Counts {
    isut: usize,
    isstd: usize,
    leap: usize,
    time: usize,
    kind: usize,
    chars: usize,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The header's counts and version byte (0, '2', '3', '4').
fn header(data: &[u8]) -> Option<(Counts, u8)> {
    if data.get(..4)? != b"TZif" {
        return None;
    }
    let version = *data.get(4)?;
    let n = |i: usize| be32(data, 20 + i * 4).map(|v| v as usize);
    Some((Counts { isut: n(0)?, isstd: n(1)?, leap: n(2)?, time: n(3)?, kind: n(4)?, chars: n(5)? }, version))
}

impl Counts {
    /// The data block's length with `size`-byte times (4 in version 1, 8 after).
    fn data_len(&self, size: usize) -> usize {
        self.time * size + self.time + self.kind * 6 + self.chars + self.leap * (size + 4) + self.isstd + self.isut
    }

    fn read(&self, body: &[u8], size: usize) -> Option<Zone> {
        if body.len() < self.data_len(size) || self.kind == 0 {
            return None;
        }
        let mut times = Vec::with_capacity(self.time);
        for i in 0..self.time {
            let at = i * size;
            let t = if size == 8 { i64::from_be_bytes(body[at..at + 8].try_into().ok()?) } else { i32::from_be_bytes(body[at..at + 4].try_into().ok()?) as i64 };
            times.push(t);
        }
        let kinds_at = self.time * size;
        let kinds: Vec<u8> = body[kinds_at..kinds_at + self.time].to_vec();
        if kinds.iter().any(|&k| k as usize >= self.kind) {
            return None;
        }
        let offsets_at = kinds_at + self.time;
        let offsets = (0..self.kind)
            .map(|i| {
                let at = offsets_at + i * 6;
                (i32::from_be_bytes(body[at..at + 4].try_into().unwrap()), body[at + 4] != 0)
            })
            .collect();
        Some(Zone { times, kinds, offsets, rule: None })
    }
}

/// The footer: `\n<TZ string>\n`.
fn parse_footer(footer: &[u8]) -> Option<Rule> {
    let text = std::str::from_utf8(footer).ok()?;
    let line = text.strip_prefix('\n')?.split('\n').next()?;
    if line.is_empty() {
        return None;
    }
    parse_rule(line)
}

/// Parses a POSIX TZ string (with version 3's hours beyond 24 and negative
/// times). None when it can't be read; the last transition's offset is
/// used then.
fn parse_rule(s: &str) -> Option<Rule> {
    let mut p = Parser { s: s.as_bytes(), at: 0 };
    p.name()?;
    // POSIX offsets are west of UTC (AEST-10 is ten hours east).
    let std = -p.time()?;
    if p.done() {
        return Some(Rule { std, dst: None });
    }
    p.name()?;
    let dst_off = if p.peek().is_some_and(|c| c == b'+' || c == b'-' || c.is_ascii_digit()) { -p.time()? } else { std + 3600 };
    // No rules given: the US rules, as the C library assumes.
    let (start, start_t, end, end_t) = if p.done() {
        (Day::Month(3, 2, 0), 7200, Day::Month(11, 1, 0), 7200)
    } else {
        p.eat(b',')?;
        let start = p.day()?;
        let start_t = if p.peek() == Some(b'/') { p.at += 1; p.time()? } else { 7200 };
        p.eat(b',')?;
        let end = p.day()?;
        let end_t = if p.peek() == Some(b'/') { p.at += 1; p.time()? } else { 7200 };
        (start, start_t, end, end_t)
    };
    if !p.done() {
        return None;
    }
    Some(Rule { std, dst: Some((dst_off, start, start_t, end, end_t)) })
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at >= self.s.len()
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        (self.peek()? == c).then(|| self.at += 1)
    }

    /// A zone abbreviation: letters (AEST), or anything in <> (<+0545>).
    fn name(&mut self) -> Option<()> {
        if self.peek()? == b'<' {
            let end = self.s[self.at..].iter().position(|&c| c == b'>')?;
            self.at += end + 1;
            return Some(());
        }
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.at += 1;
        }
        (self.at - start >= 3).then_some(())
    }

    fn number(&mut self) -> Option<i32> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        std::str::from_utf8(&self.s[start..self.at]).ok()?.parse().ok()
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn time(&mut self) -> Option<i32> {
        let sign = match self.peek()? {
            b'-' => {
                self.at += 1;
                -1
            }
            b'+' => {
                self.at += 1;
                1
            }
            _ => 1,
        };
        let mut secs = self.number()? * 3600;
        if self.peek() == Some(b':') {
            self.at += 1;
            secs += self.number()? * 60;
            if self.peek() == Some(b':') {
                self.at += 1;
                secs += self.number()?;
            }
        }
        Some(sign * secs)
    }

    fn day(&mut self) -> Option<Day> {
        match self.peek()? {
            b'J' => {
                self.at += 1;
                let n = self.number()? as u32;
                (1..=365).contains(&n).then_some(Day::Julian(n))
            }
            b'M' => {
                self.at += 1;
                let m = self.number()? as u32;
                self.eat(b'.')?;
                let w = self.number()? as u32;
                self.eat(b'.')?;
                let d = self.number()? as u32;
                ((1..=12).contains(&m) && (1..=5).contains(&w) && d <= 6).then_some(Day::Month(m, w, d))
            }
            _ => {
                let n = self.number()? as u32;
                (n <= 365).then_some(Day::Zero(n))
            }
        }
    }
}

impl Rule {
    fn offset(&self, t: i64) -> i32 {
        let Some((dst, start, start_t, end, end_t)) = self.dst else { return self.std };
        // The changes around t, from the year before to the year after, so
        // rules that cross the new year (the southern hemisphere's summer,
        // or summer time all year written as J1/0,J365/25) come out right.
        let (year, ..) = civil_from_days(t.div_euclid(86400));
        let mut changes: Vec<(i64, bool)> = Vec::with_capacity(6);
        for y in year - 1..=year + 1 {
            // Starts are in standard time; ends in summer time.
            changes.push((days_of(y, start) * 86400 + start_t as i64 - self.std as i64, true));
            changes.push((days_of(y, end) * 86400 + end_t as i64 - dst as i64, false));
        }
        changes.sort_by_key(|c| c.0);
        match changes.iter().rev().find(|c| c.0 <= t) {
            Some((_, true)) => dst,
            _ => self.std,
        }
    }
}

/// The day a rule names in year `y`, as days since 1970-01-01.
fn days_of(y: i32, day: Day) -> i64 {
    let jan1 = days_from_civil(y, 1, 1);
    match day {
        Day::Julian(n) => {
            let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
            jan1 + n as i64 - 1 + if leap && n >= 60 { 1 } else { 0 }
        }
        Day::Zero(n) => jan1 + n as i64,
        Day::Month(m, w, d) => {
            let first = days_from_civil(y, m, 1);
            // 1970-01-01 was a Thursday (4).
            let first_wd = (first + 4).rem_euclid(7) as u32;
            let mut day = 1 + (d + 7 - first_wd) % 7 + (w - 1) * 7;
            let len = crate::time::days_in_month(y, m);
            while day > len {
                day -= 7;
            }
            first + day as i64 - 1
        }
    }
}

/// Days since 1970-01-01 for a date (Howard Hinnant's algorithm).
pub(crate) fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The date of a day since 1970-01-01: (year, month, day).
pub(crate) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// The world clock's cities: every zone in tzdata's `zone1970.tab`, as
/// (zone, the city's name, its country code), sorted by city. The city is
/// the zone's last part with spaces (America/Argentina/Buenos_Aires is
/// "Buenos Aires"). Empty when the file isn't there.
pub fn cities() -> Vec<(String, String, String)> {
    parse_tab(&std::fs::read_to_string(Path::new(ZONEINFO).join("zone1970.tab")).unwrap_or_default())
}

/// A zone's city name: `Europe/London` is "London".
pub fn city_of(zone: &str) -> String {
    zone.rsplit('/').next().unwrap_or(zone).replace('_', " ")
}

fn parse_tab(text: &str) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let zone = f.get(2)?.trim();
            let country = f[0].split(',').next().unwrap_or("").trim();
            Some((zone.to_string(), city_of(zone), country.to_string()))
        })
        .collect();
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()).then_with(|| a.0.cmp(&b.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(y: i32, m: u32, d: u32, h: u32) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs((days_from_civil(y, m, d) * 86400 + h as i64 * 3600) as u64)
    }

    /// A version 2 file: the same transitions in both sections, and a footer.
    fn tzif(times: &[i64], kinds: &[u8], offsets: &[(i32, bool)], footer: &str) -> Vec<u8> {
        let chars = b"STD\0DST\0";
        let block = |size: usize| {
            let mut h = Vec::new();
            h.extend_from_slice(b"TZif2");
            h.extend_from_slice(&[0u8; 15]);
            for n in [0u32, 0, 0, times.len() as u32, offsets.len() as u32, chars.len() as u32] {
                h.extend_from_slice(&n.to_be_bytes());
            }
            for &t in times {
                if size == 8 {
                    h.extend_from_slice(&t.to_be_bytes());
                } else {
                    h.extend_from_slice(&(t as i32).to_be_bytes());
                }
            }
            h.extend_from_slice(kinds);
            for (i, &(off, dst)) in offsets.iter().enumerate() {
                h.extend_from_slice(&off.to_be_bytes());
                h.push(dst as u8);
                h.push(if dst { 4 } else { 0 });
                let _ = i;
            }
            h.extend_from_slice(chars);
            h
        };
        let mut data = block(4);
        data.extend(block(8));
        data.push(b'\n');
        data.extend_from_slice(footer.as_bytes());
        data.push(b'\n');
        data
    }

    #[test]
    fn dates_round_trip() {
        for z in [-800_000i64, -1, 0, 1, 19_000, 20_000, 2_932_896] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn transitions_then_the_footer() {
        // A made-up zone: +1 h, then +2 h from 2000, and Central European
        // rules after the last transition (2001).
        let t2000 = unix(at(2000, 1, 1, 0));
        let t2001 = unix(at(2001, 1, 1, 0));
        let data = tzif(&[t2000, t2001], &[1, 0], &[(3600, false), (7200, true)], "CET-1CEST,M3.5.0,M10.5.0/3");
        let z = Zone::parse(&data).unwrap();
        assert_eq!(z.offset_at(at(1999, 6, 1, 0)), 3600, "before the first: the first offset");
        assert_eq!(z.offset_at(at(2000, 6, 1, 0)), 7200);
        // 2030: winter +1, summer +2 (from the rule).
        assert_eq!(z.offset_at(at(2030, 1, 15, 12)), 3600);
        assert_eq!(z.offset_at(at(2030, 7, 15, 12)), 7200);
        // The last Sunday of March 2030 is the 31st; the change is 01:00 UTC.
        assert_eq!(z.offset_at(at(2030, 3, 31, 0) + Duration::from_secs(3599)), 3600);
        assert_eq!(z.offset_at(at(2030, 3, 31, 1)), 7200);
        // It ends on the last Sunday of October (27th) at 01:00 UTC.
        assert_eq!(z.offset_at(at(2030, 10, 27, 0) + Duration::from_secs(3599)), 7200);
        assert_eq!(z.offset_at(at(2030, 10, 27, 1)), 3600);
    }

    #[test]
    fn southern_rule_and_odd_strings() {
        let r = parse_rule("AEST-10AEDT,M10.1.0,M4.1.0/3").unwrap();
        assert_eq!(r.offset(unix(at(2031, 1, 10, 0))), 11 * 3600);
        assert_eq!(r.offset(unix(at(2031, 7, 10, 0))), 10 * 3600);
        // Quoted names, minutes, no summer time.
        assert_eq!(parse_rule("<+0545>-5:45").unwrap().offset(0), 5 * 3600 + 45 * 60);
        assert_eq!(parse_rule("EST5").unwrap().offset(0), -5 * 3600);
        // Summer time all year (version 3's J1/0,J365/25).
        let r = parse_rule("EST5EDT,0/0,J365/25").unwrap();
        assert_eq!(r.offset(unix(at(2031, 1, 1, 2))), -4 * 3600);
        assert_eq!(r.offset(unix(at(2031, 7, 1, 2))), -4 * 3600);
        // A negative time (version 3).
        assert!(parse_rule("<-03>3<-02>,M3.5.0/-2,M10.5.0/-1").is_some());
        assert!(parse_rule("nonsense,").is_none());
    }

    #[test]
    fn bad_files_and_names() {
        assert!(Zone::parse(b"TZif2 short").is_none());
        assert!(Zone::parse(b"not a zone").is_none());
        assert!(Zone::load("../etc/passwd").is_none());
        assert!(Zone::load("/etc/passwd").is_none());
    }

    #[test]
    fn the_systems_zones_if_present() {
        if !Path::new(ZONEINFO).join("Australia/Sydney").exists() {
            eprintln!("no zoneinfo here; skipped");
            return;
        }
        assert_eq!(offset("Australia/Sydney", at(2026, 1, 15, 0)), Some(11 * 3600));
        assert_eq!(offset("Australia/Sydney", at(2026, 7, 15, 0)), Some(10 * 3600));
        // Far beyond the file's transitions: the footer's rule.
        assert_eq!(offset("Australia/Sydney", at(2061, 1, 15, 0)), Some(11 * 3600));
        assert_eq!(offset("Europe/London", at(2026, 7, 1, 12)), Some(3600));
        assert_eq!(offset("Europe/London", at(2026, 12, 1, 12)), Some(0));
        assert_eq!(offset("America/New_York", at(2026, 12, 1, 12)), Some(-5 * 3600));
        assert_eq!(offset("Asia/Kolkata", at(2026, 12, 1, 12)), Some(5 * 3600 + 1800));
        assert_eq!(offset("Asia/Kathmandu", at(2026, 12, 1, 12)), Some(5 * 3600 + 2700));
        let c = cities();
        assert!(c.iter().any(|(z, city, cc)| z == "Europe/London" && city == "London" && cc == "GB"));
    }

    #[test]
    fn city_list() {
        let tab = "# comment\nGB,GG,IM,JE\t+513030-0000731\tEurope/London\nAR\t-3436-05825\tAmerica/Argentina/Buenos_Aires\tBuenos Aires (BA, CF)\nAU\t-3352+15113\tAustralia/Sydney\tNew South Wales (most areas)\n";
        let c = parse_tab(tab);
        assert_eq!(c[0], ("America/Argentina/Buenos_Aires".into(), "Buenos Aires".into(), "AR".into()));
        assert_eq!(c[1], ("Europe/London".into(), "London".into(), "GB".into()));
        assert_eq!(c[2].1, "Sydney");
    }
}

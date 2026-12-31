//! The region (R15, docs/system-ini.md): how dates, times and numbers are
//! written, for the English-speaking countries Transom's first release is
//! for. `[system] region = AU | NZ | GB | IE | US | CA | ZA | IN`, or
//! `auto` (the default): the time zone's country (tzdata's zone1970.tab),
//! Australia when it isn't one of these. Sessions get its locale
//! (`LANG=en_AU.UTF-8` ...), so Windows programs (Wine) follow it too.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub code: &'static str,
    pub name: &'static str,
    /// The C library's locale (built into the image: glibc's recipe).
    pub locale: &'static str,
    /// Short date: d = day, m = month, y = year, in order, and the separator.
    pub order: [char; 3],
    pub sep: char,
    /// The day and month with a leading zero.
    pub pad: bool,
    /// 24-hour clock, or 12-hour with these words for morning and afternoon.
    pub ampm: Option<(&'static str, &'static str)>,
    pub decimal: char,
    pub group: char,
    /// Indian grouping (12,34,567): threes, then twos.
    pub lakh: bool,
}

pub const REGIONS: [Region; 8] = [
    Region { code: "AU", name: "Australia", locale: "en_AU.UTF-8", order: ['d', 'm', 'y'], sep: '/', pad: true, ampm: Some(("am", "pm")), decimal: '.', group: ',', lakh: false },
    Region { code: "NZ", name: "New Zealand", locale: "en_NZ.UTF-8", order: ['d', 'm', 'y'], sep: '/', pad: true, ampm: Some(("am", "pm")), decimal: '.', group: ',', lakh: false },
    Region { code: "GB", name: "United Kingdom", locale: "en_GB.UTF-8", order: ['d', 'm', 'y'], sep: '/', pad: true, ampm: None, decimal: '.', group: ',', lakh: false },
    Region { code: "IE", name: "Ireland", locale: "en_IE.UTF-8", order: ['d', 'm', 'y'], sep: '/', pad: true, ampm: None, decimal: '.', group: ',', lakh: false },
    Region { code: "US", name: "United States", locale: "en_US.UTF-8", order: ['m', 'd', 'y'], sep: '/', pad: false, ampm: Some(("AM", "PM")), decimal: '.', group: ',', lakh: false },
    Region { code: "CA", name: "Canada", locale: "en_CA.UTF-8", order: ['y', 'm', 'd'], sep: '-', pad: true, ampm: Some(("a.m.", "p.m.")), decimal: '.', group: ',', lakh: false },
    Region { code: "ZA", name: "South Africa", locale: "en_ZA.UTF-8", order: ['y', 'm', 'd'], sep: '/', pad: true, ampm: None, decimal: ',', group: ' ', lakh: false },
    Region { code: "IN", name: "India", locale: "en_IN.UTF-8", order: ['d', 'm', 'y'], sep: '-', pad: true, ampm: None, decimal: '.', group: ',', lakh: true },
];

pub fn by_code(code: &str) -> Option<Region> {
    let c = code.trim().to_ascii_uppercase();
    let c = if c == "UK" { "GB".to_string() } else { c };
    REGIONS.iter().find(|r| r.code == c).copied()
}

/// The country of a time zone (Australia/Sydney: AU), from zone1970.tab's
/// text (a zone may list several countries; the first is its own).
pub fn country_of_zone(tab: &str, zone: &str) -> Option<String> {
    tab.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        (f.get(2) == Some(&zone)).then(|| f[0].split(',').next().unwrap_or("").to_string())
    })
}

/// The region in force: `[system] region`, or from the time zone.
pub fn current() -> Region {
    let text = std::fs::read_to_string(crate::OVERRIDES).unwrap_or_default();
    let mut in_system = false;
    let mut set = None;
    let mut zone = None;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_system = l.eq_ignore_ascii_case("[system]");
            continue;
        }
        if !in_system {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            let v = v.split(" ;").next().unwrap_or(v).trim().to_string();
            match k.trim() {
                "region" => set = Some(v),
                "timezone" => zone = Some(v),
                _ => {}
            }
        }
    }
    if let Some(r) = set.as_deref().and_then(by_code) {
        return r;
    }
    let zone = zone.or_else(|| std::fs::read_link("/etc/localtime").ok().and_then(|p| p.to_string_lossy().split("zoneinfo/").nth(1).map(str::to_string)));
    let tab = std::fs::read_to_string("/usr/share/zoneinfo/zone1970.tab").unwrap_or_default();
    zone.and_then(|z| country_of_zone(&tab, &z)).and_then(|c| by_code(&c)).unwrap_or(REGIONS[0])
}

impl Region {
    pub fn date(&self, y: i32, m: u32, d: u32) -> String {
        let part = |c: char| match c {
            'd' if self.pad => format!("{d:02}"),
            'd' => d.to_string(),
            'm' if self.pad => format!("{m:02}"),
            'm' => m.to_string(),
            _ => y.to_string(),
        };
        let s = self.sep.to_string();
        self.order.iter().map(|c| part(*c)).collect::<Vec<_>>().join(&s)
    }

    /// The date in words: 16 December 2026 (December 16, 2026 in the
    /// United States and Canada).
    pub fn long_date(&self, y: i32, m: u32, d: u32) -> String {
        const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let month = MONTHS[(m.clamp(1, 12) - 1) as usize];
        match self.code {
            "US" | "CA" => format!("{month} {d}, {y}"),
            _ => format!("{d} {month} {y}"),
        }
    }

    pub fn clock(&self, h: u32, m: u32) -> String {
        match self.ampm {
            Some((am, pm)) => {
                let h12 = if h % 12 == 0 { 12 } else { h % 12 };
                format!("{h12}:{m:02} {}", if h < 12 { am } else { pm })
            }
            None => format!("{h:02}:{m:02}"),
        }
    }

    /// A number's digits (as `1234567.5`) grouped as the region writes them.
    pub fn number(&self, plain: &str) -> String {
        let (sign, rest) = plain.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", plain));
        let (int, frac) = rest.split_once('.').map(|(i, f)| (i, Some(f))).unwrap_or((rest, None));
        let digits: Vec<char> = int.chars().collect();
        let mut out = String::new();
        for (i, c) in digits.iter().enumerate() {
            let left = digits.len() - i;
            let mark = if self.lakh { left == 3 || (left > 3 && (left - 3) % 2 == 0) } else { left % 3 == 0 };
            if i > 0 && mark {
                out.push(self.group);
            }
            out.push(*c);
        }
        match frac {
            Some(f) => format!("{sign}{out}{}{f}", self.decimal),
            None => format!("{sign}{out}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_times() {
        let r = |c: &str| by_code(c).unwrap();
        assert_eq!(r("AU").date(2026, 12, 4), "04/12/2026");
        assert_eq!(r("US").date(2026, 12, 4), "12/4/2026");
        assert_eq!(r("CA").date(2026, 12, 4), "2026-12-04");
        assert_eq!(r("ZA").date(2026, 12, 4), "2026/12/04");
        assert_eq!(r("IN").date(2026, 12, 4), "04-12-2026");
        assert_eq!(r("uk").date(2026, 12, 4), "04/12/2026");
        assert_eq!(r("AU").long_date(2026, 12, 16), "16 December 2026");
        assert_eq!(r("US").long_date(2026, 12, 4), "December 4, 2026");
        assert_eq!(r("CA").long_date(2026, 1, 9), "January 9, 2026");
        assert_eq!(r("AU").clock(15, 42), "3:42 pm");
        assert_eq!(r("US").clock(0, 5), "12:05 AM");
        assert_eq!(r("CA").clock(9, 0), "9:00 a.m.");
        assert_eq!(r("GB").clock(15, 42), "15:42");
    }

    #[test]
    fn numbers() {
        let r = |c: &str| by_code(c).unwrap();
        assert_eq!(r("AU").number("1234567.5"), "1,234,567.5");
        assert_eq!(r("ZA").number("1234567.5"), "1 234 567,5");
        assert_eq!(r("IN").number("1234567.5"), "12,34,567.5");
        assert_eq!(r("IN").number("-123"), "-123");
        assert_eq!(r("US").number("999"), "999");
    }

    #[test]
    fn from_the_time_zone() {
        let tab = "# comment\nAU\t-3352+15113\tAustralia/Sydney\nGB,GG,IM,JE\t+513030-0000731\tEurope/London\n";
        assert_eq!(country_of_zone(tab, "Europe/London").as_deref(), Some("GB"));
        assert_eq!(country_of_zone(tab, "Australia/Sydney").as_deref(), Some("AU"));
        assert_eq!(country_of_zone(tab, "Asia/Tokyo"), None);
    }
}

//! The weather widget's forecast (R16): from MET Norway's Locationforecast
//! (api.met.no, the Norwegian Meteorological Institute; free for any use,
//! no account, credited in the widget). Only the place's coordinates,
//! rounded to 0.01 degree (about a kilometre), and the program's name
//! ("Transom", as MET's terms ask a program to say who it is) are sent.
//! The place is chosen from a city list kept on the computer
//! (/usr/share/transom/cities.tsv, from GeoNames, CC BY 4.0); to begin
//! with, the computer's time zone's city.

use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const CITIES: &str = "/usr/share/transom/cities.tsv";
/// MET asks for no more than one request a place every so often; its
/// answers say when they expire, and the widget asks again no sooner
/// than this.
pub const EVERY: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub region: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    pub zone: String,
}

impl Place {
    /// "Geelong, Victoria, AU".
    pub fn label(&self) -> String {
        [self.name.as_str(), self.region.as_str(), self.country.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ")
    }

    pub fn parse_line(l: &str) -> Option<Place> {
        if l.starts_with('#') {
            return None;
        }
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 6 {
            return None;
        }
        Some(Place { name: f[0].into(), region: f[1].into(), country: f[2].into(), lat: f[3].parse().ok()?, lon: f[4].parse().ok()?, zone: f[5].trim().into() })
    }
}

fn all() -> &'static Vec<Place> {
    static ALL: std::sync::OnceLock<Vec<Place>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| std::fs::read_to_string(CITIES).unwrap_or_default().lines().filter_map(Place::parse_line).collect())
}

/// Places matching what was typed: names starting with it first, then
/// containing it, each most people first (the file's order); at most `n`.
pub fn search(typed: &str, n: usize) -> Vec<Place> {
    search_in(all(), typed, n)
}

fn search_in(list: &[Place], typed: &str, n: usize) -> Vec<Place> {
    let t = typed.trim().to_lowercase();
    if t.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Place> = list.iter().filter(|p| p.name.to_lowercase().starts_with(&t)).take(n).cloned().collect();
    if out.len() < n {
        out.extend(list.iter().filter(|p| !p.name.to_lowercase().starts_with(&t) && p.label().to_lowercase().contains(&t)).take(n - out.len()).cloned());
    }
    out
}

/// The computer's time zone's biggest city: the place to begin with.
pub fn default_place() -> Option<Place> {
    let zone = std::fs::read_link("/etc/localtime").ok().and_then(|p| p.to_string_lossy().split("zoneinfo/").nth(1).map(str::to_string))?;
    let city = zone.rsplit('/').next().unwrap_or("").replace('_', " ");
    all().iter().find(|p| p.zone == zone && p.name == city).or_else(|| all().iter().find(|p| p.zone == zone)).cloned()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    /// Days from today at the place (0 today).
    pub offset: i64,
    pub high: f64,
    pub low: f64,
    pub symbol: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forecast {
    pub temp: f64,
    pub symbol: String,
    pub days: Vec<Day>,
    /// When it was fetched.
    pub at: u64,
}

/// Asks MET for a place's forecast (run on a thread of its own; curl does
/// the HTTPS).
pub fn fetch(lat: f64, lon: f64, offset_of: impl Fn(u64) -> i64) -> Result<Forecast, String> {
    let url = format!("https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={lat:.2}&lon={lon:.2}");
    let out = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "20", "-H", &format!("User-Agent: Transom/{}", env!("CARGO_PKG_VERSION")), &url])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr);
        return Err(if e.contains("resolve") || e.contains("connect") { "No internet connection".into() } else { e.trim().trim_start_matches("curl: ").to_string() });
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("MET's answer: {e}"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    parse(&v, now, offset_of).ok_or_else(|| "MET's answer had no forecast".into())
}

/// Seconds since 1970 from "2026-12-16T03:00:00Z".
pub fn parse_time(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let n = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, s) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + s).ok()
}

/// The forecast from MET's answer: now (the first entry), and today and
/// the next three days at the place (`offset_of`: its UTC offset at a
/// time, seconds), each day's highest and lowest temperature and its
/// symbol around midday.
pub fn parse(v: &Value, now: u64, offset_of: impl Fn(u64) -> i64) -> Option<Forecast> {
    let series = v.pointer("/properties/timeseries")?.as_array()?;
    let first = series.first()?;
    let temp = first.pointer("/data/instant/details/air_temperature")?.as_f64()?;
    let symbol_of = |e: &Value| {
        ["/data/next_1_hours/summary/symbol_code", "/data/next_6_hours/summary/symbol_code", "/data/next_12_hours/summary/symbol_code"].iter().find_map(|p| e.pointer(p).and_then(Value::as_str)).unwrap_or("").to_string()
    };
    let today = (now as i64 + offset_of(now)).div_euclid(86400);
    let mut days: Vec<Day> = Vec::new();
    let mut midday_gap: Vec<i64> = Vec::new();
    for e in series {
        let Some(t) = e.get("time").and_then(Value::as_str).and_then(parse_time) else { continue };
        let Some(temp) = e.pointer("/data/instant/details/air_temperature").and_then(Value::as_f64) else { continue };
        let local = t as i64 + offset_of(t);
        let day = local.div_euclid(86400) - today;
        if !(0..4).contains(&day) {
            continue;
        }
        let i = match days.iter().position(|d| d.offset == day) {
            Some(i) => i,
            None => {
                days.push(Day { offset: day, high: temp, low: temp, symbol: String::new() });
                midday_gap.push(i64::MAX);
                days.len() - 1
            }
        };
        days[i].high = days[i].high.max(temp);
        days[i].low = days[i].low.min(temp);
        let gap = (local.rem_euclid(86400) - 13 * 3600).abs();
        let sym = symbol_of(e);
        if !sym.is_empty() && gap < midday_gap[i] {
            midday_gap[i] = gap;
            days[i].symbol = sym;
        }
    }
    Some(Forecast { temp, symbol: symbol_of(first), days, at: now })
}

/// The widget's glyph for a MET symbol code (WxGlyphs in widgets.slint).
pub fn icon(symbol: &str) -> &'static str {
    let night = symbol.ends_with("_night") || symbol.ends_with("_polartwilight");
    let base = symbol.split('_').next().unwrap_or("");
    if base.contains("thunder") {
        "thunder"
    } else if base.contains("sleet") {
        "sleet"
    } else if base.contains("snow") {
        "snow"
    } else if base.contains("rain") {
        "rain"
    } else if base == "fog" {
        "fog"
    } else if base == "clearsky" {
        if night { "moon" } else { "sun" }
    } else if base == "fair" || base == "partlycloudy" {
        if night { "partly-night" } else { "partly-day" }
    } else {
        "cloud"
    }
}

/// A few words for a MET symbol code ("Light rain showers").
pub fn words(symbol: &str) -> String {
    let base = symbol.split('_').next().unwrap_or("");
    let mut s = match base {
        "clearsky" => "Clear".to_string(),
        "fair" => "Fair".into(),
        "partlycloudy" => "Partly cloudy".into(),
        "cloudy" => "Cloudy".into(),
        "fog" => "Fog".into(),
        "" => String::new(),
        other => {
            let mut w = other.to_string();
            for (a, b) in [("andthunder", " and thunder"), ("showers", " showers"), ("light", "light "), ("heavy", "heavy ")] {
                w = w.replace(a, b);
            }
            w.trim().to_string()
        }
    };
    if let Some(c) = s.get(0..1) {
        s = c.to_uppercase() + &s[1..];
    }
    s
}

/// A temperature in the region's unit, rounded: °F in the United States.
pub fn temperature(c: f64, fahrenheit: bool) -> String {
    let v = if fahrenheit { c * 9.0 / 5.0 + 32.0 } else { c };
    let r = v.round();
    format!("{}°", if r == 0.0 { 0.0 } else { r })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn met() -> Value {
        // As MET answers (trimmed): three hours on 16 Dec and two on 17 Dec, UTC.
        serde_json::json!({ "properties": { "timeseries": [
            { "time": "2026-12-16T00:00:00Z", "data": { "instant": { "details": { "air_temperature": 18.4 } }, "next_1_hours": { "summary": { "symbol_code": "partlycloudy_day" } } } },
            { "time": "2026-12-16T02:00:00Z", "data": { "instant": { "details": { "air_temperature": 24.9 } }, "next_1_hours": { "summary": { "symbol_code": "clearsky_day" } } } },
            { "time": "2026-12-16T05:00:00Z", "data": { "instant": { "details": { "air_temperature": 21.0 } }, "next_6_hours": { "summary": { "symbol_code": "rain" } } } },
            { "time": "2026-12-17T02:00:00Z", "data": { "instant": { "details": { "air_temperature": 30.2 } }, "next_6_hours": { "summary": { "symbol_code": "lightrainshowersandthunder_day" } } } },
            { "time": "2026-12-17T08:00:00Z", "data": { "instant": { "details": { "air_temperature": 16.0 } } } }
        ] } })
    }

    #[test]
    fn days_at_the_place() {
        let now = parse_time("2026-12-16T00:30:00Z").unwrap();
        // Melbourne in summer: UTC+11, so 13:00 there is 02:00 UTC.
        let f = parse(&met(), now, |_| 11 * 3600).unwrap();
        assert_eq!(f.temp, 18.4);
        assert_eq!(f.symbol, "partlycloudy_day");
        assert_eq!(f.days.len(), 2);
        assert_eq!((f.days[0].high, f.days[0].low, f.days[0].symbol.as_str()), (24.9, 18.4, "clearsky_day"));
        assert_eq!((f.days[1].high, f.days[1].low, f.days[1].symbol.as_str()), (30.2, 16.0, "lightrainshowersandthunder_day"));
        // At UTC the same hours fall on other days.
        let f = parse(&met(), now, |_| 0).unwrap();
        assert_eq!(f.days[0].high, 24.9);
        assert_eq!(f.days[1].low, 16.0);
    }

    #[test]
    fn times_and_words() {
        assert_eq!(parse_time("1970-01-02T00:00:01Z"), Some(86401));
        assert_eq!(parse_time("2026-12-16T03:00:00Z"), Some(1797390000));
        assert_eq!(icon("clearsky_night"), "moon");
        assert_eq!(icon("fair_day"), "partly-day");
        assert_eq!(icon("heavysleetshowers_day"), "sleet");
        assert_eq!(icon("lightrainandthunder"), "thunder");
        assert_eq!(icon("cloudy"), "cloud");
        assert_eq!(words("lightrainshowersandthunder_day"), "Light rain showers and thunder");
        assert_eq!(words("partlycloudy_night"), "Partly cloudy");
        assert_eq!(temperature(-0.3, false), "0°");
        assert_eq!(temperature(21.6, false), "22°");
        assert_eq!(temperature(100.0, true), "212°");
    }

    #[test]
    fn searching_places() {
        let list: Vec<Place> = ["Melbourne\tVictoria\tAU\t-37.81\t144.96\tAustralia/Melbourne", "Melbourne\tFlorida\tUS\t28.08\t-80.61\tAmerica/New_York", "East Melbourne\tVictoria\tAU\t-37.82\t144.99\tAustralia/Melbourne", "# a comment"]
            .iter()
            .filter_map(|l| Place::parse_line(l))
            .collect();
        assert_eq!(list.len(), 3);
        let found = search_in(&list, "melb", 10);
        assert_eq!(found.iter().map(|p| p.label()).collect::<Vec<_>>(), ["Melbourne, Victoria, AU", "Melbourne, Florida, US", "East Melbourne, Victoria, AU"]);
        assert_eq!(search_in(&list, "florida", 10).len(), 1);
        assert!(search_in(&list, " ", 10).is_empty());
    }
}

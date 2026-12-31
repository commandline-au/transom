//! Times in certificates and signatures, as seconds since 1970 (UTC).

use crate::der::{self, Error, GENERALIZED_TIME, Result, Tlv, UTC_TIME};

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The civil date of a day number.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn digits(s: &[u8]) -> Result<i64> {
    if s.is_empty() || !s.iter().all(u8::is_ascii_digit) {
        return Err(Error("a time isn't digits".into()));
    }
    Ok(s.iter().fold(0i64, |n, &c| n * 10 + (c - b'0') as i64))
}

/// A UTCTime (`YYMMDDHHMMSSZ`, years 1950 to 2049) or GeneralizedTime
/// (`YYYYMMDDHHMMSS[.fff]Z`).
pub fn parse(t: &Tlv) -> Result<i64> {
    let v = t.value;
    let (year, rest) = match t.tag {
        UTC_TIME if v.len() >= 11 => {
            let yy = digits(&v[..2])?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, &v[2..])
        }
        GENERALIZED_TIME if v.len() >= 13 => (digits(&v[..4])?, &v[4..]),
        _ => return der::err("expected a time"),
    };
    if rest.len() < 9 {
        return der::err("a time is too short");
    }
    let (mo, d, h, mi) = (digits(&rest[0..2])?, digits(&rest[2..4])?, digits(&rest[4..6])?, digits(&rest[6..8])?);
    let (s, tail) = if rest.len() >= 11 && rest[8].is_ascii_digit() { (digits(&rest[8..10])?, &rest[10..]) } else { (0, &rest[8..]) };
    // Fractions of a second (some time-stamping services give them).
    let tail = match tail.first() {
        Some(b'.') => {
            let n = tail[1..].iter().take_while(|c| c.is_ascii_digit()).count();
            &tail[1 + n..]
        }
        _ => tail,
    };
    if tail != b"Z" || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return der::err("a time isn't in UTC or isn't a real time");
    }
    Ok(days_from_civil(year, mo, d) * 86400 + h * 3600 + mi * 60 + s)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `2026-12-05 14:03 UTC`.
pub fn show(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", s / 3600, s % 3600 / 60)
}

/// A GeneralizedTime for test certificates.
pub fn generalized(t: i64) -> Vec<u8> {
    let (y, m, d) = civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    der::tlv(GENERALIZED_TIME, format!("{y:04}{m:02}{d:02}{:02}{:02}{:02}Z", s / 3600, s % 3600 / 60, s % 60).as_bytes())
}

/// A UTCTime (years 1950 to 2049).
pub fn utc(t: i64) -> Vec<u8> {
    let (y, m, d) = civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    der::tlv(UTC_TIME, format!("{:02}{m:02}{d:02}{:02}{:02}{:02}Z", y % 100, s / 3600, s % 3600 / 60, s % 60).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for t in [0i64, 951782400, 1_796_400_000, 4_102_444_799] {
            assert_eq!(parse(&der::parse(&generalized(t)).unwrap()).unwrap(), t);
        }
        assert_eq!(parse(&der::parse(&utc(1_796_400_000)).unwrap()).unwrap(), 1_796_400_000);
        let g = der::tlv(GENERALIZED_TIME, b"20261205010203.123Z");
        assert_eq!(show(parse(&der::parse(&g).unwrap()).unwrap()), "2026-12-05 01:02 UTC");
        assert!(parse(&der::parse(&der::tlv(UTC_TIME, b"261305010203Z")).unwrap()).is_err());
    }
}

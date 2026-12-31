//! Dates and times as the region writes them (R15, [system] region; design
//! 3.5): in Australia 24/10/2026 3:42 pm.

use std::time::{SystemTime, UNIX_EPOCH};

/// Local time parts: (year, month, day, hour, minute, second, weekday 0 = Sunday).
pub fn local(t: SystemTime) -> (i32, u32, u32, u32, u32, u32, u32) {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32, tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32, tm.tm_wday as u32)
}

/// The region in force, read once per program.
pub fn region() -> transom_config::region::Region {
    static R: std::sync::OnceLock<transom_config::region::Region> = std::sync::OnceLock::new();
    *R.get_or_init(transom_config::region::current)
}

/// 3:42 pm
pub fn clock(t: SystemTime) -> String {
    let (_, _, _, h, m, _, _) = local(t);
    region().clock(h, m)
}

/// 24/10/2026
pub fn date(t: SystemTime) -> String {
    let (y, mo, d, ..) = local(t);
    region().date(y, mo, d)
}

/// 24 October 2026 (the region's order)
pub fn long_date(t: SystemTime) -> String {
    let (y, mo, d, ..) = local(t);
    region().long_date(y, mo, d)
}

/// 24/10/2026 3:42 pm
pub fn date_time(t: SystemTime) -> String {
    format!("{} {}", date(t), clock(t))
}

/// Days since 1970-01-01 for a date (Howard Hinnant's algorithm).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// A month as six Monday-first weeks: (day, in this month).
pub fn month_grid(y: i32, m: u32) -> Vec<(u32, bool)> {
    // 1970-01-01 was a Thursday; Monday = 0.
    let first = (days_from_civil(y, m, 1) + 3).rem_euclid(7) as u32;
    let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let prev = days_in_month(py, pm);
    let len = days_in_month(y, m);
    (0..42)
        .map(|i| {
            if i < first {
                (prev - first + i + 1, false)
            } else if i - first < len {
                (i - first + 1, true)
            } else {
                (i - first - len + 1, false)
            }
        })
        .collect()
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar() {
        // October 2026 starts on a Thursday.
        let g = month_grid(2026, 10);
        assert_eq!(g[3], (1, true));
        assert_eq!(g[0], (28, false));
        assert_eq!(days_in_month(2028, 2), 29);
    }
}

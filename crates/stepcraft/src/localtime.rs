//! The local calendar day, for counts that reset daily (STEPS TODAY).

/// Hour the day rolls over at: a session that runs past midnight stays on
/// the day it started.
pub const DAY_STARTS_AT_HOUR: i32 = 4;

/// Today's local date as `YYYY-MM-DD`, with the day starting at
/// [`DAY_STARTS_AT_HOUR`]. Falls back to the UTC day if the clock can't be
/// read.
pub fn play_day() -> String {
    day_back(0)
}

/// The day before [`play_day`].
pub fn play_day_before() -> String {
    day_back(1)
}

fn day_back(days: i64) -> String {
    use sdl3::sys::time::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
    let mut now = 0;
    // SAFETY: both calls only write to the locals passed in.
    let ok = unsafe { SDL_GetCurrentTime(&mut now) };
    if ok {
        let shifted = now - (i64::from(DAY_STARTS_AT_HOUR) + 24 * days) * 3_600_000_000_000;
        let mut dt: SDL_DateTime = unsafe { std::mem::zeroed() };
        if unsafe { SDL_TimeToDateTime(shifted, &mut dt, true) } {
            return format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
        }
    }
    let days = (stepcraft_config::now_unix() / 86_400) as i64 - days;
    civil_from_days(days)
}

/// Seconds to add to Unix time for local time (0 if the clock can't be
/// read).
pub fn utc_offset_secs() -> i64 {
    use sdl3::sys::time::{SDL_DateTime, SDL_GetCurrentTime, SDL_TimeToDateTime};
    let mut now = 0;
    // SAFETY: both calls only write to the locals passed in.
    if unsafe { SDL_GetCurrentTime(&mut now) } {
        let mut dt: SDL_DateTime = unsafe { std::mem::zeroed() };
        if unsafe { SDL_TimeToDateTime(now, &mut dt, true) } {
            return i64::from(dt.utc_offset);
        }
    }
    0
}

/// The local date of a Unix time, to read: "Dec 26, 2026".
pub fn date_text(unix: u64) -> String {
    let local = i64::try_from(unix).unwrap_or(0) + utc_offset_secs();
    readable(&civil_from_days(local.div_euclid(86_400)))
}

fn readable(ymd: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = ymd.split('-').map(|p| p.parse::<usize>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let (y, m, d) = (next(), next(), next());
    let m = MONTHS.get(m.wrapping_sub(1)).unwrap_or(&"?");
    format!("{m} {d}, {y}")
}

/// `YYYY-MM-DD` of a day count since 1970-01-01 (Howard Hinnant's
/// algorithm).
fn civil_from_days(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_days() {
        assert_eq!(civil_from_days(0), "1970-01-01");
        assert_eq!(civil_from_days(20_807), "2026-12-20");
        assert_eq!(civil_from_days(11_016), "2000-02-29");
        assert_eq!(readable("2026-12-06"), "Dec 6, 2026");
    }

    #[test]
    fn play_day_is_a_date() {
        let d = play_day();
        assert_eq!(d.len(), 10, "{d}");
        assert_eq!(&d[4..5], "-");
    }
}

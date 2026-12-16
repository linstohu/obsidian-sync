use std::time::{SystemTime, UNIX_EPOCH};

/// Current time as UTC milliseconds since the Unix epoch, the timestamp
/// format used throughout the control store.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A UTC calendar time with whole seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Utc {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

impl Utc {
    fn from_ms(ms: i64) -> Self {
        let seconds = ms.div_euclid(1000);
        let days = seconds.div_euclid(86_400);
        let of_day = seconds.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        // `of_day` is in 0..86_400, so the casts cannot truncate.
        Self {
            year,
            month,
            day,
            hour: u32::try_from(of_day / 3600).unwrap_or(0),
            minute: u32::try_from(of_day % 3600 / 60).unwrap_or(0),
            second: u32::try_from(of_day % 60).unwrap_or(0),
        }
    }
}

/// RFC 3339 UTC time with whole seconds, e.g. `2026-12-17T03:00:00Z`.
pub fn rfc3339(ms: i64) -> String {
    let t = Utc::from_ms(ms);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Compact UTC time for file names, e.g. `20261217T030000Z`.
pub fn compact(ms: i64) -> String {
    let t = Utc::from_ms(ms);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        u32::try_from(month).unwrap_or(1),
        u32::try_from(day).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_instants() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(compact(0), "19700101T000000Z");
        // 2026-12-17T03:04:05.678Z
        assert_eq!(rfc3339(1_797_476_645_678), "2026-12-17T03:04:05Z");
        assert_eq!(compact(1_797_476_645_678), "20261217T030405Z");
        // Leap day.
        assert_eq!(rfc3339(1_709_164_800_000), "2024-02-29T00:00:00Z");
        // End of a year.
        assert_eq!(rfc3339(1_767_225_599_999), "2025-12-31T23:59:59Z");
    }

    #[test]
    fn negative_times_round_down() {
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59Z");
    }
}

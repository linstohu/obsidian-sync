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

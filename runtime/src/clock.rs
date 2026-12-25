//! The time of day, in milliseconds since 1970.

use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The same for the parts of the contract that count in signed numbers.
pub(crate) fn now_signed_ms() -> i64 {
    now_ms().cast_signed()
}

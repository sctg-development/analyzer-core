//! End of an intervention.
//!
//! A forgotten card must close by itself. The date is only a second protection: a card without network
//! may have a wrong clock, and its owner can change it. The first one is to delete the tunnel.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::{Error, Result};

/// Longest intervention. Beyond it, a new card is a better answer than an open door.
const MAX_HOURS: u64 = 90 * 24;

/// Reads a duration such as `14d` or `48h`, from one hour to 90 days.
///
/// # Errors
///
/// Another text or another duration.
pub fn duration(text: &str) -> Result<Duration> {
    let error =
        || Error::new("the duration is a number of days or hours, such as 14d or 48h, up to 90d");
    let (number, hours) = match text.strip_suffix('d') {
        Some(days) => (days, 24),
        None => (text.strip_suffix('h').ok_or_else(error)?, 1),
    };
    let number: u64 = number.parse().map_err(|_| error())?;
    let total = number.checked_mul(hours).ok_or_else(error)?;
    if !(1..=MAX_HOURS).contains(&total) {
        return Err(error());
    }
    Ok(Duration::from_secs(total * 3600))
}

/// Seconds since 1970, which the scripts of the card compare without knowing any time zone.
pub fn seconds(time: SystemTime) -> u64 {
    // A computer before 1970 has no usable clock: 0 gives a card that is already closed.
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Date for a person, in universal time.
pub fn readable(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map_or_else(
            || "unknown date".into(),
            |d| d.format("%Y-%m-%d %H:%M UTC").to_string(),
        )
}

use prost_types::{Timestamp, TimestampError};
use time::{Duration, OffsetDateTime};

/// # Errors
///
/// Returns `TimestampError::InvalidDateTime` while failed to parse timestamp
#[inline]
pub fn timestamp_to_datetime(timestamp: &Timestamp) -> Result<OffsetDateTime, TimestampError> {
    let datetime = OffsetDateTime::from_unix_timestamp(timestamp.seconds)
        .map_err(|_| TimestampError::InvalidDateTime)?;
    let nanos = Duration::nanoseconds(i64::from(timestamp.nanos));

    Ok(datetime + nanos)
}

#[inline]
#[must_use]
pub const fn datetime_to_timestamp(dt: &OffsetDateTime) -> Timestamp {
    let seconds = dt.unix_timestamp();
    #[expect(clippy::cast_possible_wrap, reason = "nanosecond is always within 0..=999_999_999")]
    let nanos = dt.nanosecond() as i32;

    Timestamp { seconds, nanos }
}

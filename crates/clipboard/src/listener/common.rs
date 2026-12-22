use std::time::Duration;

use clipcat_base::utils::RetryInterval;

pub const MAX_RETRY_COUNT: usize = 10 * 24 * 60 * 60;

pub fn default_retry_interval() -> RetryInterval {
    RetryInterval::new(MAX_RETRY_COUNT, Duration::from_secs(3))
        .add_phase(10, Duration::from_millis(100))
        .add_phase(50, Duration::from_millis(500))
        .add_phase(100, Duration::from_millis(2500))
}

#[inline]
pub fn select_mime(formats: &mut [String]) -> Option<mime::Mime> {
    // Sort available formats by type. Some applications provide image in
    // `text/html` format; prefer image.
    formats.sort_unstable_by_key(|format| -> u8 {
        if format.starts_with("image/png") {
            1
        } else if format.starts_with("image") {
            2
        } else if format == "text/uri-list" {
            3
        } else if format.starts_with("text") {
            4
        } else if format == "UTF8_STRING" {
            5
        } else {
            u8::MAX
        }
    });

    for format in formats.iter() {
        if format == "UTF8_STRING" {
            return Some(mime::TEXT_PLAIN_UTF_8);
        }
        if let Ok(mime) = format.parse() {
            return Some(mime);
        }
    }

    if !formats.is_empty() {
        tracing::warn!("Unable to extract MIME type from {formats:?}");
    }

    None
}

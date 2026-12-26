use std::{
    cmp::Ordering,
    fmt,
    hash::{Hash, Hasher},
    path::PathBuf,
};

use bytes::Bytes;
use image::ImageEncoder as _;
use sha2::{Digest, Sha256};
use snafu::{ResultExt, Snafu};
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

use crate::{ClipboardContent, ClipboardKind, SnippetSourceKind};

#[derive(Clone, Debug, Eq)]
pub struct Entry {
    content: ClipboardContent,

    clipboard_kind: ClipboardKind,

    timestamp: OffsetDateTime,

    id: u64,

    sha256_digest: Vec<u8>,

    /// When set, the image bytes are not loaded in memory and `content.bytes`
    /// is empty. `len()`/metadata use this value.
    deferred_byte_length: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct DeferredImageMeta {
    pub width: usize,
    pub height: usize,
    pub byte_length: usize,
    pub mime: mime::Mime,
    pub sha256_digest: Vec<u8>,
    pub clipboard_kind: ClipboardKind,
    pub timestamp: Option<OffsetDateTime>,
}

impl Entry {
    /// # Errors
    #[inline]
    pub fn new(
        data: &[u8],
        mime: &mime::Mime,
        clipboard_kind: ClipboardKind,
        timestamp: Option<OffsetDateTime>,
    ) -> Result<Self, Error> {
        let content = if mime.type_() == mime::TEXT {
            ClipboardContent::Plaintext(String::from_utf8_lossy(data).to_string())
        } else if mime.type_() == mime::IMAGE {
            let image_format = image_format_from_mime(mime).ok_or(Error::FormatNotAvailable)?;
            let cursor = std::io::Cursor::new(&data);
            let mut reader = image::ImageReader::new(cursor);
            reader.set_format(image_format);
            let (width, height) = reader.into_dimensions().context(ConvertImageSnafu {})?;
            ClipboardContent::Image {
                width: width as usize,
                height: height as usize,
                bytes: Bytes::copy_from_slice(data),
                mime: mime.clone(),
            }
        } else {
            return Err(Error::FormatNotAvailable);
        };

        let sha256_digest = compute_sha256_digest(&content);
        let timestamp = timestamp.unwrap_or_else(OffsetDateTime::now_utc);

        Ok(Self {
            id: stable_id(&sha256_digest),
            content,
            clipboard_kind,
            timestamp,
            sha256_digest,
            deferred_byte_length: None,
        })
    }

    /// Creates an entry from clipboard data, deferring image payload bytes.
    ///
    /// For image data, this parses dimensions and computes the digest from
    /// `data` without keeping the image bytes in memory. For plaintext data,
    /// this behaves like [`Self::new`].
    ///
    /// # Errors
    #[inline]
    pub fn new_deferred(
        data: &[u8],
        mime: &mime::Mime,
        clipboard_kind: ClipboardKind,
        timestamp: Option<OffsetDateTime>,
    ) -> Result<Self, Error> {
        if mime.type_() != mime::IMAGE {
            return Self::new(data, mime, clipboard_kind, timestamp);
        }

        let image_format = image_format_from_mime(mime).ok_or(Error::FormatNotAvailable)?;
        let cursor = std::io::Cursor::new(&data);
        let mut reader = image::ImageReader::new(cursor);
        reader.set_format(image_format);
        let (width, height) = reader.into_dimensions().context(ConvertImageSnafu {})?;

        let mut hasher = Sha256::new();
        hasher.update(data);
        let sha256_digest = hasher.finalize().to_vec();

        Ok(Self::deferred_image(DeferredImageMeta {
            width: width as usize,
            height: height as usize,
            byte_length: data.len(),
            mime: mime.clone(),
            sha256_digest,
            clipboard_kind,
            timestamp,
        }))
    }

    #[inline]
    pub fn from_string<S: fmt::Display>(s: S, clipboard_kind: ClipboardKind) -> Self {
        Self::new(s.to_string().as_bytes(), &mime::TEXT_PLAIN_UTF_8, clipboard_kind, None)
            .unwrap_or_default()
    }

    #[inline]
    pub fn from_clipboard_content(
        content: ClipboardContent,
        clipboard_kind: ClipboardKind,
        timestamp: Option<OffsetDateTime>,
    ) -> Self {
        let sha256_digest = compute_sha256_digest(&content);
        let id = stable_id(&sha256_digest);
        Self {
            content,
            clipboard_kind,
            timestamp: timestamp.unwrap_or_else(OffsetDateTime::now_utc),
            id,
            sha256_digest,
            deferred_byte_length: None,
        }
    }

    /// Creates an image entry whose bytes are not loaded in memory.
    ///
    /// The ID is derived deterministically from `sha256_digest`.
    #[must_use]
    pub fn deferred_image(meta: DeferredImageMeta) -> Self {
        let DeferredImageMeta {
            width,
            height,
            byte_length,
            mime,
            sha256_digest,
            clipboard_kind,
            timestamp,
        } = meta;
        let id = stable_id(&sha256_digest);
        Self {
            content: ClipboardContent::Image { width, height, bytes: Bytes::new(), mime },
            clipboard_kind,
            timestamp: timestamp.unwrap_or_else(OffsetDateTime::now_utc),
            id,
            sha256_digest,
            deferred_byte_length: Some(byte_length),
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_image_deferred(&self) -> bool { self.deferred_byte_length.is_some() }

    #[inline]
    #[must_use]
    pub const fn image_dimensions(&self) -> Option<(usize, usize)> {
        match &self.content {
            ClipboardContent::Image { width, height, .. } => Some((*width, *height)),
            ClipboardContent::Plaintext(_) => None,
        }
    }

    /// Materializes deferred image bytes in-place.
    pub fn materialize_image(&mut self, bytes: Bytes) {
        if self.deferred_byte_length.is_none() {
            return;
        }
        if let ClipboardContent::Image { bytes: slot, .. } = &mut self.content {
            *slot = bytes;
        }
        self.deferred_byte_length = None;
    }

    /// Returns a copy with image bytes materialized.
    #[must_use]
    pub fn with_image_bytes(mut self, bytes: Bytes) -> Self {
        self.materialize_image(bytes);
        self
    }

    /// Drops in-memory image bytes while keeping metadata.
    ///
    /// This is a no-op for non-image clips or already-deferred images.
    pub fn defer_image_payload(&mut self) {
        if self.deferred_byte_length.is_some() {
            return;
        }
        if let ClipboardContent::Image { bytes, .. } = &mut self.content {
            self.deferred_byte_length = Some(bytes.len());
            *bytes = Bytes::new();
        }
    }

    #[inline]
    #[must_use]
    pub const fn id(&self) -> u64 { self.id }

    #[inline]
    #[must_use]
    pub const fn kind(&self) -> ClipboardKind { self.clipboard_kind }

    #[inline]
    #[must_use]
    pub const fn timestamp(&self) -> OffsetDateTime { self.timestamp }

    #[inline]
    pub const fn set_timestamp(&mut self, timestamp: OffsetDateTime) { self.timestamp = timestamp; }

    #[inline]
    #[must_use]
    pub const fn is_utf8_string(&self) -> bool { self.content.is_plaintext() }

    #[inline]
    #[must_use]
    pub fn as_utf8_string(&self) -> String {
        if let ClipboardContent::Plaintext(ref text) = self.content {
            text.clone()
        } else {
            String::new()
        }
    }

    #[must_use]
    pub const fn content(&self) -> &ClipboardContent { &self.content }

    #[must_use]
    pub fn basic_information(&self) -> String {
        let timestamp = self
            .timestamp
            .to_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
            .format(&Rfc3339)
            .unwrap_or_default();
        let size = humansize::format_size(self.len(), humansize::BINARY);
        let content_type = self.content.mime();
        format!("[{content_type} {size} {timestamp}]")
    }

    #[must_use]
    pub fn preview_information(&self, line_length: Option<usize>) -> String {
        fn truncate(s: &str, max_chars: usize) -> &str {
            match s.char_indices().nth(max_chars) {
                None => s,
                Some((idx, _)) => &s[..idx],
            }
        }

        let data = match &self.content {
            ClipboardContent::Plaintext(text) => text.clone(),
            ClipboardContent::Image { .. } => self.basic_information(),
        };

        let data = match line_length {
            None | Some(0) => data,
            Some(limit) => {
                let char_count = data.chars().count();
                let line_count = data.lines().count();
                if char_count > limit {
                    let line_info = if line_count > 1 {
                        format!("...({line_count} lines)")
                    } else {
                        "...".to_owned()
                    };
                    let mut data = truncate(&data, limit - line_info.len()).to_owned();
                    data.push_str(&line_info);
                    data
                } else {
                    data
                }
            }
        };

        data.replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
    }

    #[inline]
    pub fn mark(&mut self, clipboard_kind: ClipboardKind) {
        self.clipboard_kind = clipboard_kind;
        self.timestamp = OffsetDateTime::now_utc();
    }

    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        match self.deferred_byte_length {
            Some(byte_length) => byte_length == 0,
            None => self.content.is_empty(),
        }
    }

    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        match self.deferred_byte_length {
            Some(byte_length) => byte_length,
            None => self.content.len(),
        }
    }

    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        match &self.content {
            ClipboardContent::Plaintext(text) => text.as_bytes(),
            ClipboardContent::Image { bytes, .. } => bytes,
        }
    }

    /// # Errors
    #[inline]
    pub fn encoded(&self) -> Result<Vec<u8>, Error> {
        if self.is_image_deferred() {
            return Err(Error::ImageNotLoaded);
        }
        match &self.content {
            ClipboardContent::Plaintext(text) => Ok(text.as_bytes().to_vec()),
            ClipboardContent::Image { bytes, .. } => Ok(bytes.to_vec()),
        }
    }

    #[inline]
    #[must_use]
    pub fn mime(&self) -> mime::Mime { self.content.mime() }

    #[inline]
    pub fn metadata(&self, preview_length: Option<usize>, category: ClipEntryCategory) -> Metadata {
        Metadata {
            id: self.id(),
            kind: self.clipboard_kind,
            timestamp: self.timestamp,
            mime: self.mime(),
            preview: self.preview_information(preview_length),
            category,
        }
    }

    pub fn sha256_digest(&self) -> &[u8] { &self.sha256_digest }
}

impl Default for Entry {
    fn default() -> Self {
        let content = ClipboardContent::Plaintext(String::new());
        let sha256_digest = compute_sha256_digest(&content);
        let id = stable_id(&sha256_digest);
        Self {
            content,
            clipboard_kind: ClipboardKind::Clipboard,
            timestamp: OffsetDateTime::now_utc(),
            id,
            sha256_digest,
            deferred_byte_length: None,
        }
    }
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool { self.sha256_digest == other.sha256_digest }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        match other.timestamp.cmp(&self.timestamp) {
            Ordering::Equal => self.clipboard_kind.cmp(&other.clipboard_kind),
            ord => ord,
        }
    }
}

impl Hash for Entry {
    fn hash<H: Hasher>(&self, state: &mut H) { self.sha256_digest.hash(state); }
}

impl AsRef<ClipboardContent> for Entry {
    fn as_ref(&self) -> &ClipboardContent { &self.content }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnippetMeta {
    pub name: String,
    pub path: Option<PathBuf>,
    pub writable: bool,
    pub source_kind: SnippetSourceKind,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ClipEntryCategory {
    #[default]
    Normal,
    Snippet(SnippetMeta),
}

impl ClipEntryCategory {
    #[must_use]
    pub const fn is_snippet(&self) -> bool { matches!(self, Self::Snippet(_)) }

    #[must_use]
    pub const fn snippet(&self) -> Option<&SnippetMeta> {
        match self {
            Self::Snippet(meta) => Some(meta),
            Self::Normal => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Metadata {
    pub id: u64,

    pub kind: ClipboardKind,

    pub timestamp: OffsetDateTime,

    pub mime: mime::Mime,

    pub preview: String,

    pub category: ClipEntryCategory,
}

impl Metadata {
    #[must_use]
    pub const fn is_snippet(&self) -> bool { self.category.is_snippet() }

    #[must_use]
    pub const fn snippet(&self) -> Option<&SnippetMeta> { self.category.snippet() }
}

impl PartialOrd for Metadata {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

impl Ord for Metadata {
    fn cmp(&self, other: &Self) -> Ordering {
        match other.timestamp.cmp(&self.timestamp) {
            Ordering::Equal => self.kind.cmp(&other.kind),
            ord => ord,
        }
    }
}

fn image_format_from_mime(mime: &mime::Mime) -> Option<image::ImageFormat> {
    match mime.subtype() {
        mime::PNG => Some(image::ImageFormat::Png),
        mime::JPEG => Some(image::ImageFormat::Jpeg),
        mime::GIF => Some(image::ImageFormat::Gif),
        mime::BMP => Some(image::ImageFormat::Bmp),
        _ => None,
    }
}

/// Encodes raw RGBA pixels as PNG bytes.
///
/// # Errors
///
/// Returns an error when image dimensions/bytes are invalid or PNG encoding
/// fails.
pub fn encode_raw_rgba_as_png(width: usize, height: usize, bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let (width, height) =
        (u32::try_from(width).unwrap_or_default(), u32::try_from(height).unwrap_or_default());
    if bytes.is_empty() || width == 0 || height == 0 {
        return Err(Error::EmptyImage);
    }

    let mut png_bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png_bytes)
        .write_image(bytes, width, height, image::ExtendedColorType::Rgba8)
        .context(ConvertImageSnafu {})?;

    Ok(png_bytes)
}

fn compute_sha256_digest(content: &ClipboardContent) -> Vec<u8> {
    let mut hasher = Sha256::new();
    match content {
        ClipboardContent::Plaintext(text) => hasher.update(text.as_bytes()),
        ClipboardContent::Image { bytes, .. } => {
            // Image bytes are stored as encoded image bytes (original format
            // when available).
            hasher.update(bytes);
        }
    }
    hasher.finalize().to_vec()
}

/// Derives a stable 64-bit clip ID from a SHA-256 digest.
///
/// Previous schemes:
/// - timestamp-based IDs collided on fast CPUs;
/// - `DefaultHasher` over full content was process-local and not stable across
///   restarts.
///
/// Using the digest head keeps IDs deterministic, stable across processes, and
/// cheap to compute (no payload bytes required once digest is known).
fn stable_id(sha256_digest: &[u8]) -> u64 {
    let mut bytes = [0_u8; 8];
    let len = bytes.len().min(sha256_digest.len());
    bytes[..len].copy_from_slice(&sha256_digest[..len]);
    u64::from_le_bytes(bytes)
}

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("The format is not available"))]
    FormatNotAvailable,

    #[snafu(display("The image is empty"))]
    EmptyImage,

    #[snafu(display("The image is not loaded from the clip history"))]
    ImageNotLoaded,

    #[snafu(display("Error occurs while converting image, error: {source}"))]
    ConvertImage { source: image::ImageError },
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use crate::{ClipEntry as Entry, ClipboardContent, ClipboardKind};

    fn png_bytes(color: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_pixel(1, 1, image::Rgba(color));
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .expect("encode png");
        out
    }

    #[test]
    fn sentinel_png_images_have_distinct_digests() {
        // Wayland/X11 image loads may provide PNG bytes with width/height 0.
        // Distinct images must not collapse to the same digest/file name.
        let a = Entry::from_clipboard_content(
            ClipboardContent::Image {
                width: 0,
                height: 0,
                bytes: Bytes::from(png_bytes([255, 0, 0, 255])),
                mime: mime::IMAGE_PNG,
            },
            ClipboardKind::Clipboard,
            None,
        );
        let b = Entry::from_clipboard_content(
            ClipboardContent::Image {
                width: 0,
                height: 0,
                bytes: Bytes::from(png_bytes([0, 255, 0, 255])),
                mime: mime::IMAGE_PNG,
            },
            ClipboardKind::Clipboard,
            None,
        );

        assert_ne!(a.sha256_digest(), b.sha256_digest());
        assert_ne!(a.id(), b.id());
    }

    #[test]
    fn jpeg_bytes_are_preserved_without_png_reencoding() {
        let mut jpeg = Vec::new();
        let img = image::RgbImage::from_pixel(2, 1, image::Rgb([10, 20, 30]));
        img.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
            .expect("encode jpeg");

        let entry = Entry::new(&jpeg, &mime::IMAGE_JPEG, ClipboardKind::Clipboard, None)
            .expect("create jpeg entry");

        assert_eq!(entry.mime(), mime::IMAGE_JPEG);
        assert_eq!(entry.encoded().expect("encoded bytes"), jpeg);
        assert_eq!(entry.content().len(), jpeg.len());
    }

    #[test]
    fn deferred_image_reports_metadata_and_can_materialize() {
        let png = png_bytes([1, 2, 3, 255]);
        let mut entry = Entry::new(&png, &mime::IMAGE_PNG, ClipboardKind::Clipboard, None)
            .expect("create png entry");
        let id = entry.id();
        let digest = entry.sha256_digest().to_vec();
        let len = entry.len();

        entry.defer_image_payload();
        assert!(entry.is_image_deferred());
        assert_eq!(entry.id(), id);
        assert_eq!(entry.sha256_digest(), digest.as_slice());
        assert_eq!(entry.len(), len);
        assert!(entry.encoded().is_err());
        assert_eq!(entry.as_bytes(), <&[u8]>::default());

        entry.materialize_image(Bytes::from(png.clone()));
        assert!(!entry.is_image_deferred());
        assert_eq!(entry.encoded().expect("encoded"), png);
    }
}

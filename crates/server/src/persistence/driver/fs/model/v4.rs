use std::cmp::Ordering;

use clipcat_base::{ClipEntry, ClipboardKind};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub schema: u64,

    pub snapshot: String,

    pub log: String,

    #[serde(with = "time::serde::rfc3339")]
    pub last_compact: OffsetDateTime,
}

impl Manifest {
    pub const LOG_FILE_NAME: &'static str = "history.log";
    pub const SCHEMA_VERSION: u64 = 4;
    pub const SNAPSHOT_FILE_NAME: &'static str = "snapshot.bin";

    pub fn new(last_compact: OffsetDateTime) -> Self {
        Self {
            schema: Self::SCHEMA_VERSION,
            snapshot: Self::SNAPSHOT_FILE_NAME.to_owned(),
            log: Self::LOG_FILE_NAME.to_owned(),
            last_compact,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct ImageMeta {
    pub width: u32,

    pub height: u32,

    pub byte_length: u64,

    /// Legacy persisted field; canonical clip ID is derived from
    /// `sha256_digest`.
    #[serde(default)]
    pub id: u64,
}

#[derive(Clone, Debug, Eq, Deserialize, Serialize)]
pub struct ClipboardValue {
    pub timestamp: OffsetDateTime,

    #[serde(with = "clipcat_base::serde::mime")]
    pub mime: mime::Mime,

    /// Text bytes for plaintext clips, or sha256 digest bytes for image clips.
    pub data: Vec<u8>,

    pub kind: u8,

    #[serde(default)]
    pub image: Option<ImageMeta>,
}

impl ClipboardValue {
    #[must_use]
    pub fn from_clip(clip: &ClipEntry) -> Self {
        let is_image = clip.mime().type_() == mime::IMAGE;
        let data = if is_image {
            clip.sha256_digest().to_vec()
        } else {
            clip.encoded().unwrap_or_default()
        };
        let image = if is_image {
            let (width, height) = clip.image_dimensions().unwrap_or((0, 0));
            Some(ImageMeta {
                width: u32::try_from(width).unwrap_or_default(),
                height: u32::try_from(height).unwrap_or_default(),
                byte_length: u64::try_from(clip.len()).unwrap_or_default(),
                id: clip.id(),
            })
        } else {
            None
        };
        Self {
            timestamp: clip.timestamp(),
            mime: clip.mime(),
            data,
            kind: u8::try_from(usize::from(clip.kind())).unwrap_or_default(),
            image,
        }
    }

    /// Reconstructs a plaintext clip.
    #[must_use]
    pub fn into_text_clip(self) -> Option<ClipEntry> {
        let kind = ClipboardKind::from(usize::from(self.kind));
        ClipEntry::new(&self.data, &self.mime, kind, Some(self.timestamp)).ok()
    }

    /// Reconstructs a deferred image clip from metadata.
    #[must_use]
    pub fn into_deferred_image_clip(self) -> Option<ClipEntry> {
        let image = self.image?;
        let kind = ClipboardKind::from(usize::from(self.kind));
        Some(ClipEntry::deferred_image(clipcat_base::DeferredImageMeta {
            width: usize::try_from(image.width).unwrap_or_default(),
            height: usize::try_from(image.height).unwrap_or_default(),
            byte_length: usize::try_from(image.byte_length).unwrap_or_default(),
            mime: self.mime,
            sha256_digest: self.data,
            clipboard_kind: kind,
            timestamp: Some(self.timestamp),
        }))
    }

    #[must_use]
    pub fn is_image(&self) -> bool { self.image.is_some() || self.mime.type_() == mime::IMAGE }
}

impl PartialOrd for ClipboardValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

impl Ord for ClipboardValue {
    fn cmp(&self, other: &Self) -> Ordering { other.timestamp.cmp(&self.timestamp) }
}

impl PartialEq for ClipboardValue {
    fn eq(&self, other: &Self) -> bool {
        self.timestamp == other.timestamp
            && self.mime == other.mime
            && self.data == other.data
            && self.image == other.image
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Record {
    Put { entry: ClipboardValue },
    Remove { id: u64 },
    Clear,
}

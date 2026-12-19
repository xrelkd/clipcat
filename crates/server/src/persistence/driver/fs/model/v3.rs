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
    pub const SCHEMA_VERSION: u64 = 3;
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

#[derive(Clone, Debug, Eq, Deserialize, Serialize)]
pub struct ClipboardValue {
    pub timestamp: OffsetDateTime,

    #[serde(with = "clipcat_base::serde::mime")]
    pub mime: mime::Mime,

    pub data: Vec<u8>,

    pub kind: u8,
}

impl ClipboardValue {
    #[must_use]
    pub fn from_clip(clip: &ClipEntry) -> Self {
        let data = if clip.mime().type_() == mime::IMAGE {
            clip.sha256_digest().to_vec()
        } else {
            clip.encoded().unwrap_or_default()
        };
        Self {
            timestamp: clip.timestamp(),
            mime: clip.mime(),
            data,
            kind: u8::try_from(usize::from(clip.kind())).unwrap_or_default(),
        }
    }

    #[must_use]
    pub fn into_clip_entry(self, data: &[u8]) -> Option<ClipEntry> {
        let Self { timestamp, mime, data: _, kind } = self;
        let kind = ClipboardKind::from(usize::from(kind));
        ClipEntry::new(data, &mime, kind, Some(timestamp)).ok()
    }

    #[must_use]
    pub fn is_image(&self) -> bool { self.mime.type_() == mime::IMAGE }
}

impl PartialOrd for ClipboardValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

impl Ord for ClipboardValue {
    fn cmp(&self, other: &Self) -> Ordering { other.timestamp.cmp(&self.timestamp) }
}

impl PartialEq for ClipboardValue {
    fn eq(&self, other: &Self) -> bool {
        self.timestamp == other.timestamp && self.mime == other.mime && self.data == other.data
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub enum Record {
    Put { entry: ClipboardValue },
    Remove { id: u64 },
    Clear,
}

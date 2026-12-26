mod migrate;
mod model;

#[cfg(test)]
mod tests;

use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
};

use async_trait::async_trait;
use clipcat_base::ClipEntry;
use snafu::ResultExt;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};
use tokio::{
    fs::{File, OpenOptions},
    io::{AsyncWriteExt, BufWriter},
};

use crate::persistence::{Error, driver::Driver, error};

const CURRENT_SCHEMA: u64 = model::v4::Manifest::SCHEMA_VERSION;
const LOG_COMPACTION_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;

pub struct FileSystemDriver {
    file_path: PathBuf,
    log_file: BufWriter<File>,
    log_record_count: usize,
}

impl FileSystemDriver {
    pub async fn new<P>(file_path: P) -> Result<Self, Error>
    where
        P: AsRef<Path> + Send,
    {
        let file_path = file_path.as_ref().to_path_buf();
        tokio::fs::create_dir_all(&file_path)
            .await
            .context(error::CreateDirectorySnafu { file_path: file_path.clone() })?;

        Self::migrate_legacy_if_needed(&file_path).await?;
        Self::ensure_layout(&file_path).await?;

        let manifest = read_manifest(&file_path).await?;
        let manifest_path = manifest_file_path(&file_path);
        let last_compact = manifest
            .last_compact
            .to_offset(UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC))
            .format(&Rfc3339)
            .unwrap_or_default();
        tracing::info!(
            "Open `{}`, schema: {}, last compact: {}",
            manifest_path.display(),
            manifest.schema,
            last_compact
        );

        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(log_file_path(&file_path))
            .await
            .context(error::OpenFileSnafu { file_path: log_file_path(&file_path) })?;

        Ok(Self { file_path, log_file: BufWriter::new(log_file), log_record_count: 0 })
    }

    async fn migrate_legacy_if_needed(file_path: &Path) -> Result<(), Error> {
        let manifest_path = manifest_file_path(file_path);
        if tokio::fs::try_exists(&manifest_path).await.unwrap_or(false) {
            let manifest = read_manifest(file_path).await?;
            if manifest.schema > CURRENT_SCHEMA {
                return Err(Error::NewerSchema { new: manifest.schema, current: CURRENT_SCHEMA });
            }
            if manifest.schema == CURRENT_SCHEMA {
                return Ok(());
            }
            if manifest.schema == model::v3::Manifest::SCHEMA_VERSION {
                tracing::info!("Clip history schema `{}` is out-of-date", manifest.schema);
                let clips = Self::load_clips_v3(file_path).await?;
                migrate::v4::migrate_to(file_path, clips).await?;
                return Ok(());
            }
        }

        let header_file_path = header_file_path(file_path);
        let Ok(header_content) = tokio::fs::read(&header_file_path).await else {
            return Ok(());
        };
        let Ok(header) = serde_json::from_slice::<model::v2::FileHeader>(&header_content) else {
            return Ok(());
        };

        match header.schema {
            schema if schema > CURRENT_SCHEMA => {
                Err(Error::NewerSchema { new: schema, current: CURRENT_SCHEMA })
            }
            model::v1::FileHeader::SCHEMA_VERSION => {
                tracing::info!("Clip history schema `{}` is out-of-date", header.schema);
                let clips = migrate::v1::load(clips_file_path(file_path)).await?;
                migrate::v4::migrate_to(file_path, clips).await?;
                drop(tokio::fs::remove_file(&header_file_path).await);
                drop(tokio::fs::remove_file(clips_file_path(file_path)).await);
                Ok(())
            }
            model::v2::FileHeader::SCHEMA_VERSION => {
                tracing::info!("Clip history schema `{}` is out-of-date", header.schema);
                let clips =
                    migrate::v2::load(clips_file_path(file_path), image_dir_path(file_path))
                        .await?;
                migrate::v4::migrate_to(file_path, clips).await?;
                drop(tokio::fs::remove_file(&header_file_path).await);
                drop(tokio::fs::remove_file(clips_file_path(file_path)).await);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    async fn ensure_layout(file_path: &Path) -> Result<(), Error> {
        let manifest_path = manifest_file_path(file_path);
        if tokio::fs::try_exists(&manifest_path).await.unwrap_or(false) {
            let manifest = read_manifest(file_path).await?;
            if manifest.schema > CURRENT_SCHEMA {
                return Err(Error::NewerSchema { new: manifest.schema, current: CURRENT_SCHEMA });
            }
            if manifest.schema == CURRENT_SCHEMA {
                return Ok(());
            }
            if manifest.schema == model::v3::Manifest::SCHEMA_VERSION {
                tracing::info!("Clip history schema `{}` is out-of-date", manifest.schema);
                let clips = Self::load_clips_v3(file_path).await?;
                migrate::v4::migrate_to(file_path, clips).await?;
                return Ok(());
            }
            return Err(Error::NewerSchema { new: manifest.schema, current: CURRENT_SCHEMA });
        }

        let has_legacy = tokio::fs::try_exists(clips_file_path(file_path)).await.unwrap_or(false)
            || tokio::fs::try_exists(header_file_path(file_path)).await.unwrap_or(false);
        if has_legacy {
            return Ok(());
        }

        migrate::v4::migrate_to(file_path, Vec::new()).await
    }

    async fn append_record(&mut self, record: &model::v4::Record) -> Result<(), Error> {
        let payload = postcard::to_stdvec(record).context(error::EncodeRecordSnafu)?;
        let log_path = log_file_path(&self.file_path);
        let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
        let checksum = crc32fast::hash(&payload);
        self.log_file
            .write_all(&len.to_le_bytes())
            .await
            .context(error::WriteFileSnafu { file_path: log_path.clone() })?;
        self.log_file
            .write_all(&checksum.to_le_bytes())
            .await
            .context(error::WriteFileSnafu { file_path: log_path.clone() })?;
        self.log_file
            .write_all(&payload)
            .await
            .context(error::WriteFileSnafu { file_path: log_path })?;
        self.log_record_count = self.log_record_count.saturating_add(1);
        Ok(())
    }

    async fn flush_log(&mut self) -> Result<(), Error> {
        let log_path = log_file_path(&self.file_path);
        self.log_file.flush().await.context(error::WriteFileSnafu { file_path: log_path })
    }

    async fn store_image_if_needed(&self, clip: &ClipEntry) -> Result<(), Error> {
        if clip.mime().type_() != mime::IMAGE {
            return Ok(());
        }
        let file_path =
            image_file_path_from_digest(image_dir_path(&self.file_path), clip.sha256_digest());
        if tokio::fs::try_exists(&file_path).await.unwrap_or(false) {
            return Ok(());
        }
        if clip.is_image_deferred() {
            tracing::warn!(
                "Deferred image payload missing on disk, cannot persist: {}",
                file_path.display()
            );
            return Ok(());
        }
        let content = match clip.encoded() {
            Ok(content) => content,
            Err(err) => {
                tracing::error!("Error occurs while encoding clip, error: {err}");
                return Ok(());
            }
        };
        if let Some(parent) = file_path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .context(error::CreateDirectorySnafu { file_path: parent.to_path_buf() })?;
        }
        tokio::fs::write(&file_path, content).await.context(error::WriteFileSnafu { file_path })
    }

    async fn compact_snapshot(&mut self, clips: &[ClipEntry]) -> Result<(), Error> {
        self.flush_log().await?;

        let snapshot_path = snapshot_file_path(&self.file_path);
        let tmp_path = snapshot_path.with_extension("bin.tmp");
        let mut snapshot_file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp_path)
            .await
            .context(error::OpenFileSnafu { file_path: tmp_path.clone() })?;

        for clip in clips {
            self.store_image_if_needed(clip).await?;
            let value = model::v4::ClipboardValue::from_clip(clip);
            let payload = postcard::to_stdvec(&value).context(error::EncodeRecordSnafu)?;
            let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
            let checksum = crc32fast::hash(&payload);
            snapshot_file
                .write_all(&len.to_le_bytes())
                .await
                .context(error::WriteFileSnafu { file_path: tmp_path.clone() })?;
            snapshot_file
                .write_all(&checksum.to_le_bytes())
                .await
                .context(error::WriteFileSnafu { file_path: tmp_path.clone() })?;
            snapshot_file
                .write_all(&payload)
                .await
                .context(error::WriteFileSnafu { file_path: tmp_path.clone() })?;
        }
        snapshot_file
            .flush()
            .await
            .context(error::WriteFileSnafu { file_path: tmp_path.clone() })?;
        drop(snapshot_file);

        tokio::fs::rename(&tmp_path, &snapshot_path)
            .await
            .context(error::WriteFileSnafu { file_path: snapshot_path })?;

        let log_path = log_file_path(&self.file_path);
        let log_file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .read(true)
            .open(&log_path)
            .await
            .context(error::OpenFileSnafu { file_path: log_path.clone() })?;
        self.log_file = BufWriter::new(log_file);
        self.log_record_count = 0;

        self.gc_images(clips).await?;
        write_manifest(&self.file_path).await
    }

    async fn gc_images(&self, clips: &[ClipEntry]) -> Result<(), Error> {
        let mut referenced = HashSet::new();
        let image_dir_path = image_dir_path(&self.file_path);
        for clip in clips {
            if clip.mime().type_() == mime::IMAGE {
                let _ = referenced
                    .insert(image_file_path_from_digest(&image_dir_path, clip.sha256_digest()));
            }
        }

        if let Ok(mut entries) = tokio::fs::read_dir(&image_dir_path).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let file_path = entry.path();
                if !referenced.contains(&file_path) {
                    tracing::debug!("Remove image file `{}`", file_path.display());
                    drop(tokio::fs::remove_file(file_path).await);
                }
            }
        }
        Ok(())
    }

    async fn load_clips(&self) -> Result<(Vec<ClipEntry>, bool), Error> {
        let snapshot_path = snapshot_file_path(&self.file_path);
        let log_path = log_file_path(&self.file_path);
        let image_dir_path = image_dir_path(&self.file_path);
        let snapshot_path_for_task = snapshot_path.clone();
        let log_path_for_task = log_path.clone();

        let (clips, snapshot_corrupted, log_corrupted) = tokio::task::spawn_blocking(move || {
            let snapshot_path = snapshot_path_for_task;
            let log_path = log_path_for_task;
            // Snapshot is stored newest-first. Convert to oldest-first so log
            // replay (chronological) can append newest items at the end.
            let mut clips: Vec<ClipEntry> = Vec::new();

            let snapshot_corrupted = if snapshot_path.exists() {
                let (values, corrupted) = read_snapshot_values_v4(&snapshot_path)?;
                let mut snapshot_clips: Vec<ClipEntry> = values
                    .into_iter()
                    .filter_map(|value| decode_value_v4(value, &image_dir_path))
                    .collect();
                // Snapshot is newest-first; convert to oldest-first and keep
                // latest copy.
                snapshot_clips.reverse();
                dedupe_last_occurrence_by_id(&mut snapshot_clips);
                clips = snapshot_clips;
                corrupted
            } else {
                false
            };

            let (records, log_corrupted) = read_log_records_v4(&log_path)?;
            for record in records {
                match record {
                    model::v4::Record::Put { entry } => {
                        if let Some(clip) = decode_value_v4(entry, &image_dir_path) {
                            clips.retain(|existing| existing.id() != clip.id());
                            clips.push(clip);
                        }
                    }
                    model::v4::Record::Remove { id } => {
                        clips.retain(|clip| clip.id() != id);
                    }
                    model::v4::Record::Clear => clips.clear(),
                }
            }

            // Canonical in-memory/export order is newest-first.
            dedupe_last_occurrence_by_id(&mut clips);
            clips.reverse();
            Ok((clips, snapshot_corrupted, log_corrupted))
        })
        .await
        .context(error::JoinTaskSnafu)??;

        let corrupted = snapshot_corrupted || log_corrupted;
        if snapshot_corrupted {
            quarantine_corrupted_file(&snapshot_path);
        }
        if log_corrupted {
            quarantine_corrupted_file(&log_path);
        }

        Ok((clips, corrupted))
    }

    async fn load_clips_v3(file_path: &Path) -> Result<Vec<ClipEntry>, Error> {
        let snapshot_path = snapshot_file_path(file_path);
        let log_path = log_file_path(file_path);
        let image_dir_path = image_dir_path(file_path);
        let snapshot_path_for_task = snapshot_path.clone();
        let log_path_for_task = log_path.clone();

        let (clips, ..) = tokio::task::spawn_blocking(move || {
            let snapshot_path = snapshot_path_for_task;
            let log_path = log_path_for_task;
            // Same replay semantics as v4: preserve copy/use order (last
            // occurrence wins).
            let mut clips: Vec<ClipEntry> = Vec::new();

            let snapshot_corrupted = if snapshot_path.exists() {
                let (values, corrupted) = read_snapshot_values_v3(&snapshot_path)?;
                let mut snapshot_clips: Vec<ClipEntry> = values
                    .into_iter()
                    .filter_map(|value| decode_value_v3(value, &image_dir_path))
                    .collect();
                // Snapshot is newest-first; convert to oldest-first and keep
                // latest copy.
                snapshot_clips.reverse();
                dedupe_last_occurrence_by_id(&mut snapshot_clips);
                clips = snapshot_clips;
                corrupted
            } else {
                false
            };

            let (records, log_corrupted) = read_log_records_v3(&log_path)?;
            for record in records {
                match record {
                    model::v3::Record::Put { entry } => {
                        if let Some(clip) = decode_value_v3(entry, &image_dir_path) {
                            clips.retain(|existing| existing.id() != clip.id());
                            clips.push(clip);
                        }
                    }
                    model::v3::Record::Remove { id } => {
                        clips.retain(|clip| clip.id() != id);
                    }
                    model::v3::Record::Clear => clips.clear(),
                }
            }

            dedupe_last_occurrence_by_id(&mut clips);
            clips.reverse();
            Ok((clips, snapshot_corrupted, log_corrupted))
        })
        .await
        .context(error::JoinTaskSnafu)??;
        Ok(clips)
    }
}

#[async_trait]
impl Driver for FileSystemDriver {
    async fn save(&mut self, clips: &[ClipEntry]) -> Result<(), Error> {
        self.compact_snapshot(clips).await
    }

    async fn load(&mut self, capacity: usize) -> Result<Vec<ClipEntry>, Error> {
        let (mut clips, corrupted) = self.load_clips().await?;
        let stored_count = clips.len();

        // Keep newest clips up to capacity. `load_clips()` returns
        // newest-first.
        if clips.len() > capacity {
            clips.truncate(capacity);
        }

        let log_path = log_file_path(&self.file_path);
        let log_bytes = std::fs::metadata(&log_path).map_or(0, |m| m.len());
        let over_capacity = stored_count != clips.len();
        let should_compact =
            corrupted || log_bytes > LOG_COMPACTION_THRESHOLD_BYTES || over_capacity;
        if should_compact {
            if over_capacity {
                tracing::info!(
                    "Compacting clipboard history to capacity {capacity}, {stored_count} \
                     record(s)                      loaded, {retained} retained",
                    retained = clips.len()
                );
            } else {
                let snapshot_path = snapshot_file_path(&self.file_path);
                tracing::info!(
                    "Compacting clipboard history snapshot at `{}`",
                    snapshot_path.display()
                );
            }
            self.compact_snapshot(&clips).await?;
        }
        Ok(clips)
    }

    async fn clear(&mut self) -> Result<(), Error> { self.compact_snapshot(&[]).await }

    async fn put(&mut self, clip: &ClipEntry) -> Result<(), Error> {
        self.store_image_if_needed(clip).await?;
        let record = model::v4::Record::Put { entry: model::v4::ClipboardValue::from_clip(clip) };
        self.append_record(&record).await?;
        self.flush_log().await
    }

    async fn remove(&mut self, id: u64) -> Result<(), Error> {
        self.append_record(&model::v4::Record::Remove { id }).await?;
        self.flush_log().await
    }

    async fn shrink_to(&mut self, min_capacity: usize) -> Result<(), Error> {
        let (mut clips, _) = self.load_clips().await?;
        clips.truncate(min_capacity);
        self.compact_snapshot(&clips).await
    }

    async fn save_and_shrink_to(
        &mut self,
        data: &[ClipEntry],
        min_capacity: usize,
    ) -> Result<(), Error> {
        let mut clips = data.to_vec();
        clips.truncate(min_capacity);
        self.compact_snapshot(&clips).await
    }
}

fn dedupe_last_occurrence_by_id(clips: &mut Vec<ClipEntry>) {
    let mut seen = HashSet::new();
    let mut kept_rev = Vec::with_capacity(clips.len());
    for clip in clips.drain(..).rev() {
        if seen.insert(clip.id()) {
            kept_rev.push(clip);
        }
    }
    kept_rev.reverse();
    *clips = kept_rev;
}

fn decode_value_v4(value: model::v4::ClipboardValue, image_dir_path: &Path) -> Option<ClipEntry> {
    if value.is_image() {
        if value.image.is_some() {
            return value.into_deferred_image_clip();
        }
        // Backward-compatible fallback: image record without metadata.
        let file_path = image_file_path_from_digest(image_dir_path, &value.data);
        let data = match std::fs::read(&file_path) {
            Ok(data) => data,
            Err(err) => {
                tracing::error!("Failed to read image file `{}`: {err}", file_path.display());
                return None;
            }
        };
        let mut clip = ClipEntry::new(
            &data,
            &value.mime,
            clipcat_base::ClipboardKind::from(usize::from(value.kind)),
            Some(value.timestamp),
        )
        .ok()?;
        clip.defer_image_payload();
        return Some(clip);
    }
    value.into_text_clip()
}

fn decode_value_v3(value: model::v3::ClipboardValue, image_dir_path: &Path) -> Option<ClipEntry> {
    let data = if value.is_image() {
        let file_path = image_file_path_from_digest(image_dir_path, &value.data);
        match std::fs::read(&file_path) {
            Ok(data) => data,
            Err(err) => {
                tracing::error!("Failed to read image file `{}`: {err}", file_path.display());
                return None;
            }
        }
    } else {
        value.data.clone()
    };
    let mut clip = value.into_clip_entry(&data)?;
    if clip.mime().type_() == mime::IMAGE {
        clip.defer_image_payload();
    }
    Some(clip)
}

fn read_snapshot_values_v4(path: &Path) -> Result<(Vec<model::v4::ClipboardValue>, bool), Error> {
    read_frame_values(path)
}

fn read_log_records_v4(path: &Path) -> Result<(Vec<model::v4::Record>, bool), Error> {
    read_frame_values(path)
}

fn read_snapshot_values_v3(path: &Path) -> Result<(Vec<model::v3::ClipboardValue>, bool), Error> {
    read_frame_values(path)
}

fn read_log_records_v3(path: &Path) -> Result<(Vec<model::v3::Record>, bool), Error> {
    read_frame_values(path)
}

fn read_frame_values<T>(path: &Path) -> Result<(Vec<T>, bool), Error>
where
    T: serde::de::DeserializeOwned,
{
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(err) => {
            return Err(err).context(error::ReadFileSnafu { file_path: path.to_path_buf() });
        }
    };
    let mut out = Vec::new();
    let mut corrupted = false;
    loop {
        match read_frame(&mut file, path)? {
            FrameRead::Payload(payload) => match postcard::from_bytes::<T>(&payload) {
                Ok(value) => out.push(value),
                Err(err) => {
                    eprintln!("DESER_ERR err={err}");
                    tracing::warn!(
                        "History file `{}` contains a corrupted record, keeping {} valid \
                         record(s): {err}",
                        path.display(),
                        out.len()
                    );
                    corrupted = true;
                    break;
                }
            },
            FrameRead::Eof => break,
            FrameRead::Corrupted => {
                tracing::warn!(
                    "History file `{}` is truncated or corrupted, keeping {} valid record(s)",
                    path.display(),
                    out.len()
                );
                corrupted = true;
                break;
            }
        }
    }
    Ok((out, corrupted))
}

enum FrameRead {
    Payload(Vec<u8>),
    Eof,
    Corrupted,
}

fn read_frame(file: &mut std::fs::File, file_path: &Path) -> Result<FrameRead, Error> {
    let mut len_buf = [0_u8; 4];
    let mut read = 0;
    while read < len_buf.len() {
        match file.read(&mut len_buf[read..]) {
            Ok(0) => {
                if read == 0 {
                    return Ok(FrameRead::Eof);
                }
                return Ok(FrameRead::Corrupted);
            }
            Ok(n) => read += n,
            Err(err) => {
                return Err(err)
                    .context(error::ReadFileSnafu { file_path: file_path.to_path_buf() });
            }
        }
    }

    let len = u32::from_le_bytes(len_buf) as usize;
    let mut checksum_buf = [0_u8; 4];
    if let Err(err) = file.read_exact(&mut checksum_buf) {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            return Ok(FrameRead::Corrupted);
        }
        return Err(err).context(error::ReadFileSnafu { file_path: file_path.to_path_buf() });
    }
    let expected_checksum = u32::from_le_bytes(checksum_buf);

    let mut payload = vec![0_u8; len];
    if let Err(err) = file.read_exact(&mut payload) {
        if err.kind() == std::io::ErrorKind::UnexpectedEof {
            return Ok(FrameRead::Corrupted);
        }
        return Err(err).context(error::ReadFileSnafu { file_path: file_path.to_path_buf() });
    }
    if crc32fast::hash(&payload) != expected_checksum {
        return Ok(FrameRead::Corrupted);
    }
    Ok(FrameRead::Payload(payload))
}

async fn read_manifest(file_path: &Path) -> Result<model::v4::Manifest, Error> {
    let manifest_path = manifest_file_path(file_path);
    let content = tokio::fs::read(&manifest_path)
        .await
        .context(error::ReadFileSnafu { file_path: manifest_path })?;
    serde_json::from_slice(&content).context(error::DeseriailizeManifestSnafu)
}

async fn write_manifest(file_path: &Path) -> Result<(), Error> {
    let manifest_path = manifest_file_path(file_path);
    let content =
        serde_json::to_string_pretty(&model::v4::Manifest::new(OffsetDateTime::now_utc()))
            .context(error::SeriailizeManifestSnafu)?;
    tokio::fs::write(&manifest_path, content)
        .await
        .context(error::WriteFileSnafu { file_path: manifest_path })
}

pub(super) fn header_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new("header.json")].into_iter().collect()
}

pub(super) fn clips_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new("clips")].into_iter().collect()
}

pub(super) fn image_dir_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new("images")].iter().collect::<PathBuf>()
}

#[inline]
pub(super) fn image_file_path_from_digest<P>(image_dir_path: P, digest: &[u8]) -> PathBuf
where
    P: AsRef<Path>,
{
    [image_dir_path.as_ref(), Path::new(&image_file_name(digest))].iter().collect::<PathBuf>()
}

#[inline]
fn image_file_name(digest: &[u8]) -> String {
    format!("{digest}.png", digest = hex::encode(digest))
}

/// Reads image payload bytes back from the content-addressed image store.
#[derive(Clone, Debug)]
pub struct ImageStore {
    image_dir_path: PathBuf,
}

impl ImageStore {
    #[must_use]
    pub fn new<P>(file_path: P) -> Self
    where
        P: AsRef<Path>,
    {
        Self { image_dir_path: image_dir_path(file_path) }
    }

    /// Loads encoded image bytes by sha256 digest.
    #[must_use]
    #[allow(
        unused_qualifications,
        reason = "clippy/check disagree on bytes crate path in this target"
    )]
    pub fn load(&self, sha256_digest: &[u8]) -> Option<tokio_util::bytes::Bytes> {
        let file_path = image_file_path_from_digest(&self.image_dir_path, sha256_digest);
        match std::fs::read(&file_path) {
            Ok(content) => Some(tokio_util::bytes::Bytes::from(content)),
            Err(err) => {
                tracing::error!("Failed to read image file `{}`: {err}", file_path.display());
                None
            }
        }
    }
}

fn manifest_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    migrate::v3::manifest_file_path(file_path)
}

fn snapshot_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    migrate::v3::snapshot_file_path(file_path)
}

fn log_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    migrate::v3::log_file_path(file_path)
}

fn quarantine_corrupted_file(path: &Path) {
    let timestamp = OffsetDateTime::now_utc().unix_timestamp();
    let backup = path.with_extension(format!("corrupted-{timestamp}"));
    match std::fs::rename(path, &backup) {
        Ok(()) => {
            tracing::warn!(
                "Backed up corrupted history file `{}` to `{}`",
                path.display(),
                backup.display()
            );
        }
        Err(err) => {
            tracing::warn!("Failed to back up corrupted history file `{}`: {err}", path.display());
        }
    }
}

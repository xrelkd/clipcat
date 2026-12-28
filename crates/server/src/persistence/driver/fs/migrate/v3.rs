use std::path::{Path, PathBuf};

#[cfg(test)]
use clipcat_base::ClipEntry;
use snafu::ResultExt;
#[cfg(test)]
use time::OffsetDateTime;
#[cfg(test)]
use tokio::fs::OpenOptions;
use tokio::io::AsyncWriteExt;

#[cfg(test)]
use crate::persistence::driver::fs::{image_dir_path, image_file_path_from_digest};
use crate::persistence::{
    Error,
    driver::fs::{error, model},
};

#[cfg(test)]
pub async fn migrate_to<P>(file_path: P, clips: Vec<ClipEntry>) -> Result<(), Error>
where
    P: AsRef<Path> + Send,
{
    let file_path = file_path.as_ref().to_path_buf();
    let image_dir_path = image_dir_path(&file_path);
    tokio::fs::create_dir_all(&image_dir_path)
        .await
        .context(error::CreateDirectorySnafu { file_path: image_dir_path.clone() })?;

    let snapshot_path = snapshot_file_path(&file_path);
    let log_path = log_file_path(&file_path);
    let manifest_path = manifest_file_path(&file_path);

    let mut snapshot_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .read(true)
        .open(&snapshot_path)
        .await
        .context(error::OpenFileSnafu { file_path: snapshot_path.clone() })?;
    snapshot_file
        .set_len(0)
        .await
        .context(error::TruncateFileSnafu { file_path: snapshot_path.clone() })?;

    for clip in clips {
        if clip.mime().type_() == mime::IMAGE {
            let file_path = image_file_path_from_digest(&image_dir_path, clip.sha256_digest());
            if let Ok(content) = clip.encoded() {
                if let Some(parent) = file_path.parent() {
                    tokio::fs::create_dir_all(parent)
                        .await
                        .context(error::CreateDirectorySnafu { file_path: parent.to_path_buf() })?;
                }
                tokio::fs::write(&file_path, content)
                    .await
                    .context(error::WriteFileSnafu { file_path })?;
            }
        }
        let value = model::v3::ClipboardValue::from_clip(&clip);
        let payload = postcard::to_stdvec(&value).context(error::EncodeRecordSnafu)?;
        write_frame(&mut snapshot_file, &payload, &snapshot_path).await?;
    }
    snapshot_file
        .flush()
        .await
        .context(error::WriteFileSnafu { file_path: snapshot_path.clone() })?;

    let mut log_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .read(true)
        .open(&log_path)
        .await
        .context(error::OpenFileSnafu { file_path: log_path.clone() })?;
    log_file.set_len(0).await.context(error::TruncateFileSnafu { file_path: log_path.clone() })?;
    log_file.flush().await.context(error::WriteFileSnafu { file_path: log_path })?;

    let manifest = model::v3::Manifest {
        schema: model::v3::Manifest::SCHEMA_VERSION,
        snapshot: model::v3::Manifest::SNAPSHOT_FILE_NAME.to_owned(),
        log: model::v3::Manifest::LOG_FILE_NAME.to_owned(),
        last_compact: OffsetDateTime::now_utc(),
    };
    let content =
        serde_json::to_string_pretty(&manifest).context(error::SeriailizeManifestSnafu)?;
    tokio::fs::write(&manifest_path, content)
        .await
        .context(error::WriteFileSnafu { file_path: manifest_path })?;
    Ok(())
}

pub async fn write_frame(
    file: &mut tokio::fs::File,
    payload: &[u8],
    file_path: &Path,
) -> Result<(), Error> {
    let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let checksum = crc32fast::hash(payload);
    file.write_all(&len.to_le_bytes())
        .await
        .context(error::WriteFileSnafu { file_path: file_path.to_path_buf() })?;
    file.write_all(&checksum.to_le_bytes())
        .await
        .context(error::WriteFileSnafu { file_path: file_path.to_path_buf() })?;
    file.write_all(payload)
        .await
        .context(error::WriteFileSnafu { file_path: file_path.to_path_buf() })
}

pub fn manifest_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new("manifest.json")].into_iter().collect()
}

pub fn snapshot_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new(model::v3::Manifest::SNAPSHOT_FILE_NAME)].into_iter().collect()
}

pub fn log_file_path<P>(file_path: P) -> PathBuf
where
    P: AsRef<Path>,
{
    [file_path.as_ref(), Path::new(model::v3::Manifest::LOG_FILE_NAME)].into_iter().collect()
}

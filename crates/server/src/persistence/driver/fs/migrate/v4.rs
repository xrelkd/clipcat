use std::path::Path;

use clipcat_base::ClipEntry;
use snafu::ResultExt;
use time::OffsetDateTime;
use tokio::{fs::OpenOptions, io::AsyncWriteExt};

pub use super::v3::{log_file_path, manifest_file_path, snapshot_file_path, write_frame};
use crate::persistence::{
    Error,
    driver::fs::{error, image_dir_path, image_file_path_from_digest, model},
};

pub async fn migrate_to<P>(file_path: P, clips: Vec<ClipEntry>) -> Result<(), Error>
where
    P: AsRef<Path> + Send,
{
    tracing::info!("Migrate clips to v4 schema");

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

    for clip in clips {
        if clip.mime().type_() == mime::IMAGE {
            let file_path = image_file_path_from_digest(&image_dir_path, clip.sha256_digest());
            if !clip.is_image_deferred()
                && let Ok(content) = clip.encoded()
            {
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
        let value = model::v4::ClipboardValue::from_clip(&clip);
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

    let manifest = model::v4::Manifest::new(OffsetDateTime::now_utc());
    let content =
        serde_json::to_string_pretty(&manifest).context(error::SeriailizeManifestSnafu)?;
    tokio::fs::write(&manifest_path, content)
        .await
        .context(error::WriteFileSnafu { file_path: manifest_path })?;

    Ok(())
}

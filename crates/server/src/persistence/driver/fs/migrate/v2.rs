use std::path::PathBuf;

use clipcat_base::{ClipEntry, ClipboardKind};
use snafu::ResultExt;
use tokio::fs::OpenOptions;

use crate::persistence::{
    Error,
    driver::fs::{error, image_file_path_from_digest, model},
};

pub async fn load(
    clips_file_path: PathBuf,
    image_dir_path: PathBuf,
) -> Result<Vec<ClipEntry>, Error> {
    tracing::info!("Load clips from v2 schema");

    let clips_file = OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .append(true)
        .open(&clips_file_path)
        .await
        .with_context(|_| error::OpenFileSnafu { file_path: clips_file_path.clone() })?
        .into_std()
        .await;

    tokio::task::spawn_blocking(move || {
        let mut clips = Vec::new();
        while let Ok(clip) = bincode::deserialize_from::<_, model::v2::ClipboardValue>(&clips_file)
        {
            let model::v2::ClipboardValue { timestamp, mime, data } = clip;
            let data = if mime.type_() == mime::IMAGE {
                let file_path = image_file_path_from_digest(&image_dir_path, &data);
                let maybe_data =
                    std::fs::read(&file_path).context(error::ReadFileSnafu { file_path });
                match maybe_data {
                    Ok(data) => data,
                    Err(err) => {
                        tracing::error!("{err}");
                        continue;
                    }
                }
            } else {
                data
            };

            if let Ok(clip) =
                ClipEntry::new(&data, &mime, ClipboardKind::Clipboard, Some(timestamp))
            {
                clips.push(clip);
            }
        }
        Ok(clips)
    })
    .await
    .context(error::JoinTaskSnafu)?
}

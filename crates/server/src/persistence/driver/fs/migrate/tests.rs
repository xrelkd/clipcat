use std::{io::Write, path::Path};

use clipcat_base::{ClipEntry, ClipboardKind};
use tokio::fs as tokio_fs;

use super::{v1, v2, v3};
use crate::persistence::driver::{
    Driver,
    fs::{FileSystemDriver, header_file_path, image_dir_path, image_file_path_from_digest, model},
};

fn make_text_clip(text: &str) -> ClipEntry {
    ClipEntry::from_string(text, ClipboardKind::Clipboard)
}

async fn write_v1_files(dir: &Path, clips: &[ClipEntry]) {
    tokio_fs::create_dir_all(dir).await.unwrap();

    let header = model::v1::FileHeader {
        schema: model::v1::FileHeader::SCHEMA_VERSION,
        last_update: time::OffsetDateTime::now_utc(),
    };
    let header_content = serde_json::to_vec_pretty(&header).unwrap();
    tokio_fs::write(header_file_path(dir), header_content).await.unwrap();

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(dir.join("clips"))
        .unwrap();
    for clip in clips {
        let value = model::v1::ClipboardValue::from(clip.clone());
        bincode::serialize_into(&mut file, &value).unwrap();
    }
    file.flush().unwrap();
}

async fn write_v2_files(dir: &Path, clips: &[ClipEntry]) {
    tokio_fs::create_dir_all(dir).await.unwrap();
    let header = model::v2::FileHeader {
        schema: model::v2::FileHeader::SCHEMA_VERSION,
        last_update: time::OffsetDateTime::now_utc(),
    };
    tokio_fs::write(header_file_path(dir), serde_json::to_vec_pretty(&header).unwrap())
        .await
        .unwrap();

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(dir.join("clips"))
        .unwrap();
    for clip in clips {
        if clip.mime().type_() == mime::IMAGE {
            let image_path = image_file_path_from_digest(image_dir_path(dir), clip.sha256_digest());
            if let Some(parent) = image_path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&image_path, clip.encoded().unwrap()).unwrap();
        }
        let value = model::v2::ClipboardValue::from(clip.clone());
        bincode::serialize_into(&mut file, &value).unwrap();
    }
    file.flush().unwrap();
}

#[tokio::test]
async fn migrate_v1_to_v2_writes_header_and_clips() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();
    let clips = vec![make_text_clip("hello"), make_text_clip("world")];
    write_v1_files(dir, &clips).await;

    let loaded = v1::load(dir.join("clips")).await.unwrap();
    assert_eq!(loaded.len(), 2);

    v2::migrate_to(dir, header_file_path(dir), dir.join("clips"), loaded).await.unwrap();

    let header_content = tokio_fs::read(header_file_path(dir)).await.unwrap();
    let header: model::v2::FileHeader = serde_json::from_slice(&header_content).unwrap();
    assert_eq!(header.schema, model::v2::FileHeader::SCHEMA_VERSION);

    let clips_file = std::fs::File::open(dir.join("clips")).unwrap();
    let mut migrated = Vec::new();
    while let Ok(value) = bincode::deserialize_from::<_, model::v2::ClipboardValue>(&clips_file) {
        migrated.push(value);
    }
    assert_eq!(migrated.len(), 2);
    assert!(migrated.iter().any(|v| v.data == b"hello"));
    assert!(migrated.iter().any(|v| v.data == b"world"));
}

#[tokio::test]
async fn migrate_v1_to_v2_writes_image_file() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();

    let image = clipcat_base::ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from_static(&[255_u8, 0, 0, 255]),
    };
    let clip = ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(time::OffsetDateTime::now_utc()),
    );
    write_v1_files(dir, std::slice::from_ref(&clip)).await;

    let loaded = v1::load(dir.join("clips")).await.unwrap();
    assert_eq!(loaded.len(), 1);

    v2::migrate_to(dir, header_file_path(dir), dir.join("clips"), loaded).await.unwrap();

    let image_path = image_file_path_from_digest(image_dir_path(dir), clip.sha256_digest());
    assert!(image_path.exists());

    let clips_file = std::fs::File::open(dir.join("clips")).unwrap();
    let value: model::v2::ClipboardValue = bincode::deserialize_from(&clips_file).unwrap();
    assert_eq!(value.data, clip.sha256_digest());
    assert_eq!(value.mime.type_(), mime::IMAGE);
}

#[tokio::test]
async fn migrate_v2_to_v3_writes_manifest_snapshot_and_log() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();
    let clips = vec![make_text_clip("v2-a"), make_text_clip("v2-b")];
    write_v2_files(dir, &clips).await;

    let loaded = v2::load(dir.join("clips"), image_dir_path(dir)).await.unwrap();
    assert_eq!(loaded.len(), 2);

    v3::migrate_to(dir, loaded).await.unwrap();

    let manifest: model::v3::Manifest =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.schema, model::v3::Manifest::SCHEMA_VERSION);
    assert!(dir.join("snapshot.bin").exists());
    assert!(dir.join("history.log").exists());
    assert_eq!(std::fs::metadata(dir.join("history.log")).unwrap().len(), 0);

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load().await.unwrap();
    assert_eq!(migrated.len(), 2);
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v2-a"));
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v2-b"));
}

#[tokio::test]
async fn migrate_v2_to_v3_preserves_image_digest_reference() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();

    let image = clipcat_base::ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from_static(&[255_u8, 0, 0, 255]),
    };
    let clip = ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(time::OffsetDateTime::now_utc()),
    );
    write_v2_files(dir, std::slice::from_ref(&clip)).await;

    let loaded = v2::load(dir.join("clips"), image_dir_path(dir)).await.unwrap();
    v3::migrate_to(dir, loaded).await.unwrap();

    let image_path = image_file_path_from_digest(image_dir_path(dir), clip.sha256_digest());
    assert!(image_path.exists());

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load().await.unwrap();
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].mime().type_(), mime::IMAGE);
}

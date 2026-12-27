use std::{io::Write, path::Path};

use clipcat_base::{ClipEntry, ClipboardKind};
use tokio::fs as tokio_fs;

use crate::persistence::driver::{
    Driver,
    fs::{
        FileSystemDriver, header_file_path, image_dir_path, image_file_path_from_digest,
        migrate::{v1, v2, v4},
        model,
    },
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
async fn migrate_v2_to_v3_writes_manifest_snapshot_and_log() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();
    let clips = vec![make_text_clip("v2-a"), make_text_clip("v2-b")];
    write_v2_files(dir, &clips).await;

    let loaded = v2::load(dir.join("clips"), image_dir_path(dir)).await.unwrap();
    assert_eq!(loaded.len(), 2);

    v4::migrate_to(dir, loaded).await.unwrap();

    let manifest: model::v4::Manifest =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.schema, model::v4::Manifest::SCHEMA_VERSION);
    assert!(dir.join("snapshot.bin").exists());
    assert!(dir.join("history.log").exists());
    assert_eq!(std::fs::metadata(dir.join("history.log")).unwrap().len(), 0);

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load(usize::MAX).await.unwrap();
    assert_eq!(migrated.len(), 2);
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v2-a"));
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v2-b"));
}

#[tokio::test]
async fn migrate_v2_to_v3_preserves_image_digest_reference() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();

    let png = clipcat_base::encode_raw_rgba_as_png(1, 1, &[255_u8, 0, 0, 255]).expect("encode png");
    let image = clipcat_base::ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from(png),
        mime: mime::IMAGE_PNG,
    };
    let clip = ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(time::OffsetDateTime::now_utc()),
    );
    write_v2_files(dir, std::slice::from_ref(&clip)).await;

    let loaded = v2::load(dir.join("clips"), image_dir_path(dir)).await.unwrap();
    v4::migrate_to(dir, loaded).await.unwrap();

    let image_path = image_file_path_from_digest(image_dir_path(dir), clip.sha256_digest());
    assert!(image_path.exists());

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load(usize::MAX).await.unwrap();
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].mime().type_(), mime::IMAGE);
}

#[tokio::test]
async fn migrate_v1_to_v3_writes_manifest_snapshot_and_log() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();
    let clips = vec![make_text_clip("v1-a"), make_text_clip("v1-b")];
    write_v1_files(dir, &clips).await;

    let loaded = v1::load(dir.join("clips")).await.unwrap();
    assert_eq!(loaded.len(), 2);

    v4::migrate_to(dir, loaded).await.unwrap();

    let manifest: model::v4::Manifest =
        serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest.schema, model::v4::Manifest::SCHEMA_VERSION);
    assert!(dir.join("snapshot.bin").exists());
    assert!(dir.join("history.log").exists());
    assert_eq!(std::fs::metadata(dir.join("history.log")).unwrap().len(), 0);

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load(usize::MAX).await.unwrap();
    assert_eq!(migrated.len(), 2);
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v1-a"));
    assert!(migrated.iter().any(|c| c.as_utf8_string() == "v1-b"));
}

#[tokio::test]
async fn migrate_v1_to_v3_preserves_image_digest_reference() {
    let temp_dir = tempfile::tempdir().unwrap();
    let dir = temp_dir.path();

    let png = clipcat_base::encode_raw_rgba_as_png(1, 1, &[255_u8, 0, 0, 255]).expect("encode png");
    let image = clipcat_base::ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from(png),
        mime: mime::IMAGE_PNG,
    };
    let clip = ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(time::OffsetDateTime::now_utc()),
    );
    write_v1_files(dir, std::slice::from_ref(&clip)).await;

    let loaded = v1::load(dir.join("clips")).await.unwrap();
    v4::migrate_to(dir, loaded).await.unwrap();

    let image_path = image_file_path_from_digest(image_dir_path(dir), clip.sha256_digest());
    assert!(image_path.exists());

    let mut driver = FileSystemDriver::new(dir).await.unwrap();
    let migrated = driver.load(usize::MAX).await.unwrap();
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].mime().type_(), mime::IMAGE);
}

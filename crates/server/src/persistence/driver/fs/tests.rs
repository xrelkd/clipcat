use std::io::Write;

use clipcat_base::{ClipEntry, ClipboardKind};
use time::OffsetDateTime;

use crate::persistence::{
    ImageStore,
    driver::{
        Driver,
        fs::{FileSystemDriver, image_dir_path, image_file_path_from_digest, migrate, model},
    },
};

fn make_text(text: &str) -> ClipEntry { ClipEntry::from_string(text, ClipboardKind::Clipboard) }

fn make_image(rgba: [u8; 4]) -> ClipEntry {
    let png = clipcat_base::encode_raw_rgba_as_png(1, 1, &rgba).expect("encode png");
    let image = clipcat_base::ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from(png),
        mime: mime::IMAGE_PNG,
    };
    ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(OffsetDateTime::now_utc()),
    )
}

fn make_sentinel_png_image(rgba: [u8; 4]) -> ClipEntry {
    // Wayland/X11 image loads can produce PNG bytes with unknown (0x0)
    // dimensions.
    let real = make_image(rgba);
    let png = real.encoded().expect("encode png");
    let image = clipcat_base::ClipboardContent::Image {
        width: 0,
        height: 0,
        bytes: bytes::Bytes::from(png),
        mime: mime::IMAGE_PNG,
    };
    ClipEntry::from_clipboard_content(
        image,
        ClipboardKind::Clipboard,
        Some(OffsetDateTime::now_utc()),
    )
}

#[tokio::test]
async fn put_and_load_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    driver.put(&make_text("hello-v3")).await.unwrap();

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].as_utf8_string(), "hello-v3");
}

#[tokio::test]
async fn load_replays_append_log() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    driver.put(&make_text("one")).await.unwrap();
    driver.put(&make_text("two")).await.unwrap();

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "one"));
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "two"));
}

#[tokio::test]
async fn save_and_shrink_to_compacts_log_and_keeps_recent() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    for i in 0..5 {
        driver.put(&make_text(&format!("clip-{i}"))).await.unwrap();
    }

    let mut clips = driver.load(usize::MAX).await.unwrap();
    clips.sort_unstable();
    driver.save_and_shrink_to(&clips, 2).await.unwrap();

    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    let log_meta = std::fs::metadata(dir.path().join("history.log")).unwrap();
    assert_eq!(log_meta.len(), 0);
    let snapshot_meta = std::fs::metadata(dir.path().join("snapshot.bin")).unwrap();
    assert!(snapshot_meta.len() > 0);
}

#[tokio::test]
async fn clear_compacts_and_removes_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    driver.put(&make_text("a")).await.unwrap();
    driver.clear().await.unwrap();
    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 0);
    let log_meta = std::fs::metadata(dir.path().join("history.log")).unwrap();
    assert_eq!(log_meta.len(), 0);
}

#[tokio::test]
async fn shrink_to_truncates_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    for i in 0..4 {
        driver.put(&make_text(&format!("s-{i}"))).await.unwrap();
    }
    driver.shrink_to(1).await.unwrap();
    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 1);
}

#[tokio::test]
async fn save_rewrites_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    let clips = vec![make_text("x"), make_text("y")];
    driver.save(&clips).await.unwrap();
    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    let log_meta = std::fs::metadata(dir.path().join("history.log")).unwrap();
    assert_eq!(log_meta.len(), 0);
}

#[tokio::test]
async fn image_put_gc_on_compaction() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    let img1 = make_image([255_u8, 0, 0, 255]);
    let img2 = make_image([0_u8, 255, 0, 255]);
    driver.put(&img1).await.unwrap();
    driver.put(&img2).await.unwrap();

    let p1 = image_file_path_from_digest(image_dir_path(dir.path()), img1.sha256_digest());
    let p2 = image_file_path_from_digest(image_dir_path(dir.path()), img2.sha256_digest());
    assert!(p1.exists());
    assert!(p2.exists());

    driver.save_and_shrink_to(std::slice::from_ref(&img2), 10).await.unwrap();
    assert!(!p1.exists());
    assert!(p2.exists());
}

#[tokio::test]
async fn sentinel_png_images_do_not_collide_on_persist() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    let img1 = make_sentinel_png_image([255_u8, 0, 0, 255]);
    let img2 = make_sentinel_png_image([0_u8, 255, 0, 255]);

    assert_ne!(img1.sha256_digest(), img2.sha256_digest());

    driver.put(&img1).await.unwrap();
    driver.put(&img2).await.unwrap();

    let mut loaded = driver.load(usize::MAX).await.unwrap();
    loaded.sort_unstable();

    assert_eq!(loaded.len(), 2);
    assert_ne!(loaded[0].sha256_digest(), loaded[1].sha256_digest());

    let store = ImageStore::new(dir.path());
    let a = store.load(loaded[0].sha256_digest()).await.unwrap();
    let b = store.load(loaded[1].sha256_digest()).await.unwrap();
    assert_ne!(a, b);
}

#[tokio::test]
async fn migrate_v3_history_to_v4_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path();
    tokio::fs::create_dir_all(file_path).await.unwrap();

    let text_clip = make_text("v3-text");
    let image_clip = make_image([1_u8, 2, 3, 255]);
    migrate::v3::migrate_to(file_path, vec![text_clip.clone(), image_clip.clone()]).await.unwrap();

    let mut driver = FileSystemDriver::new(file_path).await.unwrap();
    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "v3-text"));
    let img = loaded.iter().find(|c| c.mime().type_() == mime::IMAGE).unwrap();
    assert!(img.is_image_deferred());
    assert_eq!(img.sha256_digest(), image_clip.sha256_digest());

    let store = ImageStore::new(file_path);
    let bytes = store.load(img.sha256_digest()).await.unwrap();
    let materialized = img.clone().with_image_bytes(bytes);
    assert_eq!(materialized.encoded().unwrap(), image_clip.encoded().unwrap());

    let manifest = std::fs::read_to_string(file_path.join("manifest.json")).unwrap();
    assert!(manifest.contains("\"schema\": 4"));
}

#[tokio::test]
async fn load_preserves_copy_order_when_timestamps_roll_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();

    let t1 = OffsetDateTime::now_utc();
    let t2 = t1 - time::Duration::seconds(60); // clock rolled back
    let older_by_time_but_newer_copy =
        ClipEntry::new(b"newer-copy", &mime::TEXT_PLAIN_UTF_8, ClipboardKind::Clipboard, Some(t2))
            .unwrap();
    let older_copy =
        ClipEntry::new(b"older-copy", &mime::TEXT_PLAIN_UTF_8, ClipboardKind::Clipboard, Some(t1))
            .unwrap();

    // Save in copy/use order (newest first), even though timestamps disagree.
    driver
        .save_and_shrink_to(&[older_by_time_but_newer_copy.clone(), older_copy.clone()], usize::MAX)
        .await
        .unwrap();

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(usize::MAX).await.unwrap();
    assert_eq!(loaded[0].as_utf8_string(), "newer-copy");
    assert_eq!(loaded[1].as_utf8_string(), "older-copy");
}

#[tokio::test]
async fn log_replay_preserves_copy_order_when_timestamps_roll_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();

    let t1 = OffsetDateTime::now_utc();
    let t2 = t1 - time::Duration::seconds(60);
    let first =
        ClipEntry::new(b"first", &mime::TEXT_PLAIN_UTF_8, ClipboardKind::Clipboard, Some(t1))
            .unwrap();
    let second =
        ClipEntry::new(b"second", &mime::TEXT_PLAIN_UTF_8, ClipboardKind::Clipboard, Some(t2))
            .unwrap();

    driver.put(&first).await.unwrap();
    driver.put(&second).await.unwrap();

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(usize::MAX).await.unwrap();
    assert_eq!(loaded[0].as_utf8_string(), "second");
    assert_eq!(loaded[1].as_utf8_string(), "first");
}

#[tokio::test]
async fn migrate_v1_legacy_files_to_v3_via_driver() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path();
    tokio::fs::create_dir_all(file_path).await.unwrap();

    let text_clip = make_text("v1-a");
    let image_clip = make_image([255_u8, 0, 0, 255]);
    let clips = vec![text_clip, image_clip.clone()];

    let header = model::v1::FileHeader {
        schema: model::v1::FileHeader::SCHEMA_VERSION,
        last_update: OffsetDateTime::now_utc(),
    };
    std::fs::write(file_path.join("header.json"), serde_json::to_vec_pretty(&header).unwrap())
        .unwrap();
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(file_path.join("clips"))
        .unwrap();
    for clip in &clips {
        let v = model::v1::ClipboardValue::from(clip.clone());
        bincode::serialize_into(&mut f, &v).unwrap();
    }
    f.flush().unwrap();

    let mut driver = FileSystemDriver::new(file_path).await.unwrap();
    let loaded = driver.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "v1-a"));
    assert!(loaded.iter().any(|c| c.mime().type_() == mime::IMAGE));
    assert!(file_path.join("manifest.json").exists());
    assert!(file_path.join("snapshot.bin").exists());
    assert!(!file_path.join("header.json").exists());
    assert!(!file_path.join("clips").exists());
    assert!(
        image_file_path_from_digest(image_dir_path(file_path), image_clip.sha256_digest()).exists()
    );
}

#[tokio::test]
async fn load_tolerates_corrupted_log_tail() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();
    driver.put(&make_text("good-1")).await.unwrap();
    driver.put(&make_text("good-2")).await.unwrap();
    drop(driver);

    {
        use std::io::Write;
        let mut log =
            std::fs::OpenOptions::new().append(true).open(dir.path().join("history.log")).unwrap();
        log.write_all(&[0xff, 0x00, 0x12]).unwrap();
    }

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(usize::MAX).await.unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "good-1"));
    assert!(loaded.iter().any(|c| c.as_utf8_string() == "good-2"));
    assert!(dir.path().join("history.log").exists());
}

#[tokio::test]
async fn load_respects_capacity_and_compacts_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut driver = FileSystemDriver::new(dir.path()).await.unwrap();

    driver.put(&make_text("hello")).await.unwrap();
    let image_a = make_image([1_u8, 2, 3, 255]);
    let image_b = make_image([4_u8, 5, 6, 255]);
    let image_c = make_image([7_u8, 8, 9, 255]);
    driver.put(&image_a).await.unwrap();
    driver.put(&image_b).await.unwrap();
    driver.put(&image_c).await.unwrap();
    driver.put(&make_text("こんにちは")).await.unwrap();
    drop(driver);

    let mut driver2 = FileSystemDriver::new(dir.path()).await.unwrap();
    let loaded = driver2.load(2).await.unwrap();
    eprintln!(
        "loaded={:?}",
        loaded
            .iter()
            .map(|c| (c.mime().essence_str().to_owned(), c.as_utf8_string(), c.is_image_deferred()))
            .collect::<Vec<_>>()
    );
    assert_eq!(loaded.len(), 2);

    // Newest-first by timestamp: "こんにちは", then image_c.
    assert_eq!(loaded[0].as_utf8_string(), "こんにちは");
    assert_eq!(loaded[1].mime().type_(), mime::IMAGE);

    // Reload with large capacity to verify compaction persisted.
    let mut driver3 = FileSystemDriver::new(dir.path()).await.unwrap();
    let reloaded = driver3.load(usize::MAX).await.unwrap();
    assert_eq!(reloaded.len(), 2);

    // Only the retained image should remain on disk.
    let image_dir = image_dir_path(dir.path());
    let image_count = std::fs::read_dir(&image_dir).unwrap().count();
    assert_eq!(image_count, 1);
}

use std::{sync::Arc, time::Duration};

use clipcat_base::{ClipEntry, ClipboardKind};

use crate::{
    coordinator::Coordinator,
    memory_store::MemoryStore,
    notification::Notification,
    persistence::Persistence,
    platform_clipboard::LocalPlatformClipboard,
    snippets::SnippetManager,
    watcher::{ClipboardWatcher, ClipboardWatcherOptions},
};

fn make_text(text: &str) -> ClipEntry { ClipEntry::from_string(text, ClipboardKind::Clipboard) }

fn no_sync_targets() -> [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH] {
    [Vec::new(), Vec::new(), Vec::new()]
}

fn bidirectional_sync_targets() -> [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH] {
    [vec![ClipboardKind::Primary], vec![ClipboardKind::Clipboard], Vec::new()]
}

fn full_three_way_sync_targets() -> [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH] {
    [
        vec![ClipboardKind::Primary, ClipboardKind::Secondary],
        vec![ClipboardKind::Clipboard, ClipboardKind::Secondary],
        vec![ClipboardKind::Clipboard, ClipboardKind::Primary],
    ]
}

async fn build_coordinator_with_targets(
    dir: &tempfile::TempDir,
    selection_sync_targets: [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH],
) -> (Coordinator, Arc<LocalPlatformClipboard>, ClipboardWatcherOptions) {
    let (notification, _worker) = Notification::new_dummy();
    let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
    let opts = ClipboardWatcherOptions::default();
    let clip_filter = Arc::new(opts.generate_clip_filter().unwrap());
    let text_transformer = Arc::new(opts.generate_text_transformer().unwrap());
    let (watcher, _watcher_worker) = ClipboardWatcher::new(
        platform_clipboard.clone(),
        opts.clone(),
        clip_filter,
        text_transformer,
        notification.clone(),
    );
    let store =
        MemoryStore::new(platform_clipboard.clone(), crate::memory_store::Config::default());
    let persistence = Persistence::new(dir.path().join("history")).await.unwrap();
    let snippet_manager = SnippetManager::start(&[], dir.path().join("snippets")).await.unwrap();
    let coordinator = Coordinator::new(
        store,
        persistence,
        watcher,
        notification,
        snippet_manager,
        crate::coordinator::Config {
            history_flush_interval: Duration::from_millis(100),
            selection_sync_targets,
        },
    );
    (coordinator, platform_clipboard, opts)
}

async fn build_coordinator(
    dir: &tempfile::TempDir,
) -> (Coordinator, Arc<LocalPlatformClipboard>, ClipboardWatcherOptions) {
    build_coordinator_with_targets(dir, no_sync_targets()).await
}

#[tokio::test]
async fn insert_persists_non_snippet_and_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;

    let clip = make_text("hello");
    let id = coordinator.insert_normal(clip.clone()).await.unwrap();

    let got = coordinator.get(id).await.unwrap();
    assert_eq!(got.as_utf8_string(), "hello");
    assert_eq!(coordinator.len().await, 1);

    let listed = coordinator.list(64).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);

    let persisted =
        Persistence::new(dir.path().join("history")).await.unwrap().load(usize::MAX).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].id(), id);
}

#[tokio::test]
async fn insert_snippets_are_not_persisted_to_history() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let snippet = make_text("snippet");

    let meta = clipcat_base::ClipSnippetMeta {
        name: "snippet".to_owned(),
        path: None,
        writable: false,
        source_kind: clipcat_base::SnippetSourceKind::Inline,
    };
    coordinator
        .insert_snippets(&[crate::snippets::LoadedSnippet { entry: snippet.clone(), meta }])
        .await;
    assert_eq!(coordinator.len().await, 1);
    assert!(coordinator.get(snippet.id()).await.is_some());

    let persisted =
        Persistence::new(dir.path().join("history")).await.unwrap().load(usize::MAX).await.unwrap();
    assert_eq!(persisted, Vec::<ClipEntry>::new());
}

#[tokio::test]
async fn remove_and_batch_remove_update_store_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let clip_a = make_text("a");
    let clip_b = make_text("b");
    let clip_c = make_text("c");
    let id_a = coordinator.insert_normal(clip_a).await.unwrap();
    let id_b = coordinator.insert_normal(clip_b).await.unwrap();
    let id_c = coordinator.insert_normal(clip_c).await.unwrap();

    assert!(coordinator.remove(id_a).await.unwrap());
    let remaining = coordinator.list(64).await;
    assert_eq!(remaining.len(), 2);
    assert!(remaining.iter().all(|m| m.id != id_a));

    let removed = coordinator.batch_remove(&[id_b, 999, id_c]).await;
    assert_eq!(removed, vec![id_b, id_c]);
    assert_eq!(coordinator.len().await, 0);

    let persisted =
        Persistence::new(dir.path().join("history")).await.unwrap().load(usize::MAX).await.unwrap();
    assert_eq!(persisted, Vec::<ClipEntry>::new());
}

#[tokio::test]
async fn clear_empties_store_and_history() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let _unused = coordinator.insert_normal(make_text("a")).await.unwrap();
    let _unused = coordinator.insert_normal(make_text("b")).await.unwrap();

    coordinator.clear().await.unwrap();
    assert_eq!(coordinator.len().await, 0);

    let persisted =
        Persistence::new(dir.path().join("history")).await.unwrap().load(usize::MAX).await.unwrap();
    assert_eq!(persisted, Vec::<ClipEntry>::new());
}

#[tokio::test]
async fn replace_updates_content_and_flush_persists() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let old = make_text("old");
    let old_id = coordinator.insert_normal(old).await.unwrap();

    let (ok, new_id) = coordinator.replace(old_id, b"new", &mime::TEXT_PLAIN_UTF_8).await.unwrap();
    assert!(ok);
    assert_ne!(old_id, new_id);
    assert_eq!(coordinator.get(new_id).await.unwrap().as_utf8_string(), "new");
    assert!(coordinator.get(old_id).await.is_none());

    coordinator.flush().await.unwrap();
    let persisted =
        Persistence::new(dir.path().join("history")).await.unwrap().load(usize::MAX).await.unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].as_utf8_string(), "new");
}

#[tokio::test]
async fn mark_returns_true_for_existing_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let id = coordinator.insert_normal(make_text("mark-me")).await.unwrap();

    let marked = coordinator.mark(id, ClipboardKind::Clipboard).await.unwrap();
    assert!(marked);

    let current = coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
    assert_eq!(current.id(), id);
}

#[tokio::test]
async fn mark_returns_false_for_missing_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let marked = coordinator.mark(999_999, ClipboardKind::Clipboard).await.unwrap();
    assert!(!marked);
}

#[tokio::test]
async fn replace_writable_text_snippet_updates_content() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let id = coordinator.insert_normal(make_text("hello")).await.unwrap();
    let snippet_id = coordinator.promote_to_snippet(id, Some("s".to_owned())).await.unwrap();

    let (ok, new_id) =
        coordinator.replace(snippet_id, b"updated", &mime::TEXT_PLAIN_UTF_8).await.unwrap();
    assert!(ok);
    let updated = coordinator.get(new_id).await.unwrap();
    assert_eq!(updated.as_utf8_string(), "updated");

    let listed = coordinator.list(64).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, new_id);
    assert!(listed[0].category.is_snippet());
}

#[tokio::test]
async fn promote_to_snippet_creates_snippet_and_removes_original() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let id = coordinator.insert_normal(make_text("hello")).await.unwrap();

    let new_id = coordinator.promote_to_snippet(id, Some("s".to_owned())).await.unwrap();
    // ClipEntry id is content-hash based, so promoting identical content may
    // keep the same id.
    assert!(coordinator.get(new_id).await.is_some());
    let new_clip = coordinator.get(new_id).await.unwrap();
    assert_eq!(new_clip.as_utf8_string(), "hello");

    let listed = coordinator.list(64).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, new_id);
    assert!(listed[0].category.is_snippet());
}
#[tokio::test]
async fn remove_handles_snippets_and_regular_clips() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
    let regular = make_text("regular");
    let regular_id = coordinator.insert_normal(regular).await.unwrap();

    let snippet_id = coordinator
        .insert_snippet(Some("my-snippet".to_owned()), b"snippet", &mime::TEXT_PLAIN_UTF_8)
        .await
        .unwrap();

    assert!(coordinator.remove(snippet_id).await.unwrap());
    assert!(coordinator.get(snippet_id).await.is_none());

    assert!(coordinator.remove(regular_id).await.unwrap());
    assert!(coordinator.get(regular_id).await.is_none());
}

#[tokio::test]
async fn sync_clipboard_to_primary_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;
    let clip = make_text("hello");
    let id = coordinator.insert_normal(clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    let current = coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap();
    assert_eq!(current.id(), id);
}

#[tokio::test]
async fn sync_primary_to_clipboard_when_enabled() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;
    let clip = ClipEntry::from_string("from-primary", ClipboardKind::Primary);
    let id = coordinator.insert_normal(clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Primary).await;

    let current = coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
    assert_eq!(current.id(), id);
}

#[tokio::test]
async fn sync_does_not_touch_secondary_selection() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;

    let clipboard_clip = make_text("clipboard-only");
    let clipboard_id = coordinator.insert_normal(clipboard_clip).await.unwrap();
    coordinator.sync_clip_across_clipboards(clipboard_id, ClipboardKind::Clipboard).await;

    assert!(coordinator.get_current_clip(ClipboardKind::Secondary).await.is_none());
    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(),
        clipboard_id
    );

    let primary_clip = ClipEntry::from_string("primary-only", ClipboardKind::Primary);
    let primary_id = coordinator.insert_normal(primary_clip).await.unwrap();
    coordinator.sync_clip_across_clipboards(primary_id, ClipboardKind::Primary).await;

    assert!(coordinator.get_current_clip(ClipboardKind::Secondary).await.is_none());
    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(),
        primary_id
    );
}

#[tokio::test]
async fn sync_ignores_secondary_source() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;

    let secondary_clip = ClipEntry::from_string("secondary", ClipboardKind::Secondary);
    let secondary_id = coordinator.insert_normal(secondary_clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(secondary_id, ClipboardKind::Secondary).await;

    assert!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.is_none());
    assert!(coordinator.get_current_clip(ClipboardKind::Primary).await.is_none());
    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Secondary).await.unwrap().id(),
        secondary_id
    );
}

#[tokio::test]
async fn sync_is_idempotent_when_target_already_has_same_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;

    let clip = make_text("same");
    let id = coordinator.insert_normal(clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;
    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(), id);
    assert!(coordinator.get_current_clip(ClipboardKind::Secondary).await.is_none());
}

#[tokio::test]
async fn sync_overwrites_target_when_target_has_different_clip() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, bidirectional_sync_targets()).await;

    let old_primary = ClipEntry::from_string("old-primary", ClipboardKind::Primary);
    let old_primary_id = coordinator.insert_normal(old_primary).await.unwrap();
    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(),
        old_primary_id
    );

    let new_clipboard = make_text("new-clipboard");
    let new_clipboard_id = coordinator.insert_normal(new_clipboard).await.unwrap();
    coordinator.sync_clip_across_clipboards(new_clipboard_id, ClipboardKind::Clipboard).await;

    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(),
        new_clipboard_id
    );
    assert_eq!(
        coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(),
        new_clipboard_id
    );
}

#[tokio::test]
async fn sync_three_way_from_clipboard_propagates_to_primary_and_secondary() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, full_three_way_sync_targets()).await;

    let clip = make_text("all");
    let id = coordinator.insert_normal(clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Secondary).await.unwrap().id(), id);
}

#[tokio::test]
async fn sync_three_way_from_secondary_propagates_to_clipboard_and_primary() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) =
        build_coordinator_with_targets(&dir, full_three_way_sync_targets()).await;

    let clip = ClipEntry::from_string("from-secondary", ClipboardKind::Secondary);
    let id = coordinator.insert_normal(clip).await.unwrap();

    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Secondary).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Secondary).await.unwrap().id(), id);
}

#[tokio::test]
async fn sync_custom_targets_allow_fine_grained_direction() {
    let dir = tempfile::tempdir().unwrap();
    let targets = [vec![ClipboardKind::Secondary], Vec::new(), vec![ClipboardKind::Primary]];
    let (coordinator, _clipboard, _opts) = build_coordinator_with_targets(&dir, targets).await;

    let clip = make_text("custom");
    let id = coordinator.insert_normal(clip).await.unwrap();
    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Secondary).await.unwrap().id(), id);
    assert!(coordinator.get_current_clip(ClipboardKind::Primary).await.is_none());
}

#[tokio::test]
async fn sync_disabled_when_no_targets() {
    let dir = tempfile::tempdir().unwrap();
    let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;

    let clip = make_text("isolated");
    let id = coordinator.insert_normal(clip).await.unwrap();
    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(), id);
    assert!(coordinator.get_current_clip(ClipboardKind::Primary).await.is_none());
    assert!(coordinator.get_current_clip(ClipboardKind::Secondary).await.is_none());
}

#[tokio::test]
async fn sync_self_and_duplicate_targets_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let targets = [
        vec![
            ClipboardKind::Clipboard,
            ClipboardKind::Primary,
            ClipboardKind::Secondary,
            ClipboardKind::Clipboard,
            ClipboardKind::Primary,
        ],
        vec![
            ClipboardKind::Primary,
            ClipboardKind::Secondary,
            ClipboardKind::Clipboard,
            ClipboardKind::Primary,
        ],
        vec![
            ClipboardKind::Primary,
            ClipboardKind::Secondary,
            ClipboardKind::Clipboard,
            ClipboardKind::Secondary,
        ],
    ];
    let (coordinator, _clipboard, _opts) = build_coordinator_with_targets(&dir, targets).await;

    let clip = make_text("loop-safe");
    let id = coordinator.insert_normal(clip).await.unwrap();
    coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

    assert_eq!(coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap().id(), id);
    assert_eq!(coordinator.get_current_clip(ClipboardKind::Secondary).await.unwrap().id(), id);
}

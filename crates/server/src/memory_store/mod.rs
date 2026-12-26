pub mod config;
mod error;
mod state;

use std::{path::Path, sync::Arc};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use snafu::ResultExt;
use tokio::sync::{Mutex, broadcast};

use self::state::ClipStoreState;
pub use self::{config::Config, error::Error};
use crate::{
    persistence::ImageStore, platform_clipboard::PlatformClipboard, snippets::LoadedSnippet,
};

#[derive(Clone, Debug)]
pub enum ClipStoreEvent {
    Inserted { entry: ClipEntry, category: clipcat_base::ClipEntryCategory },
    Removed { id: u64 },
    BatchRemoved { ids: Vec<u64> },
    Cleared,
    Marked { id: u64, kind: ClipboardKind },
    Replaced { old_id: u64, new_entry: ClipEntry, category: clipcat_base::ClipEntryCategory },
}

#[derive(Clone)]
pub struct MemoryStore {
    state: Arc<Mutex<ClipStoreState>>,
    image_store: Option<ImageStore>,
}

impl MemoryStore {
    pub fn new(platform_clipboard: Arc<dyn PlatformClipboard>, config: Config) -> Self {
        Self {
            state: Arc::new(Mutex::new(ClipStoreState::new(platform_clipboard, config))),
            image_store: None,
        }
    }

    #[must_use]
    pub fn with_image_store(mut self, image_store: ImageStore) -> Self {
        self.image_store = Some(image_store);
        self
    }

    pub async fn subscribe(&self) -> broadcast::Receiver<ClipStoreEvent> {
        self.state.lock().await.subscribe()
    }

    pub async fn capacity(&self) -> usize { self.state.lock().await.capacity() }

    pub async fn import(&self, clips: &[ClipEntry]) { self.state.lock().await.import(clips); }

    pub async fn insert_snippet(&self, snippet: LoadedSnippet) -> u64 {
        self.state.lock().await.insert_snippet(snippet)
    }

    pub async fn insert_snippets(&self, snippets: &[LoadedSnippet]) {
        self.state.lock().await.insert_snippets(snippets);
    }

    pub async fn export(&self, with_snippets: bool) -> Vec<ClipEntry> {
        self.state.lock().await.export(with_snippets)
    }

    pub async fn list(&self, preview_length: usize) -> Vec<ClipEntryMetadata> {
        self.state.lock().await.list(preview_length)
    }

    pub async fn get(&self, id: u64) -> Option<ClipEntry> {
        let (clip, snippet_path) = {
            let state = self.state.lock().await;
            let clip = state.get(id)?;
            let snippet_path = state.snippet_path(id);
            drop(state);
            (clip, snippet_path)
        };
        Some(self.materialize(clip, snippet_path.as_deref()).await)
    }

    pub async fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        let (clip, snippet_path) = {
            let state = self.state.lock().await;
            let clip = state.get_current_clip(kind)?;
            let snippet_path = state.snippet_path(clip.id());
            drop(state);
            (clip, snippet_path)
        };
        Some(self.materialize(clip, snippet_path.as_deref()).await)
    }

    pub async fn insert(&self, data: ClipEntry) -> u64 { self.state.lock().await.insert(data) }

    pub async fn len(&self) -> usize { self.state.lock().await.len() }

    #[cfg(test)]
    pub async fn is_empty(&self) -> bool { self.state.lock().await.is_empty() }

    pub async fn remove(&self, id: u64) -> bool { self.state.lock().await.remove(id) }

    pub async fn remove_batch(&self, ids: &[u64]) -> Vec<u64> {
        self.state.lock().await.remove_batch(ids)
    }

    pub async fn clear(&self) { self.state.lock().await.clear(); }

    pub async fn replace(&self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        self.state.lock().await.replace(old_id, data, mime)
    }

    pub async fn replace_snippet(&self, old_id: u64, snippet: LoadedSnippet) -> (bool, u64) {
        self.state.lock().await.replace_snippet(old_id, snippet)
    }

    pub async fn mark(
        &self,
        id: u64,
        clipboard_kind: ClipboardKind,
    ) -> Result<Option<ClipEntry>, Error> {
        let (platform_clipboard, clip, snippet_path) = {
            let mut state = self.state.lock().await;
            let clip = state.prepare_mark(id, clipboard_kind);
            let snippet_path = state.snippet_path(id);
            (state.platform_clipboard(), clip, snippet_path)
        };

        let Some(clip) = clip else {
            return Ok(None);
        };
        let clip = self.materialize(clip, snippet_path.as_deref()).await;

        platform_clipboard
            .store(clipboard_kind, clip.as_ref().clone())
            .await
            .context(error::StoreClipboardContentSnafu)?;
        self.state.lock().await.emit_marked(id, clipboard_kind);
        Ok(Some(clip))
    }

    async fn materialize(&self, mut clip: ClipEntry, snippet_path: Option<&Path>) -> ClipEntry {
        if !clip.is_image_deferred() {
            return clip;
        }

        if let Some(store) = &self.image_store {
            let store = store.clone();
            let digest = clip.sha256_digest().to_vec();
            if let Some(bytes) = store.load(&digest).await {
                clip.materialize_image(bytes);
                return clip;
            }
        }

        if let Some(path) = snippet_path {
            match tokio::fs::read(path).await {
                Ok(data) => {
                    clip.materialize_image(data.into());
                    return clip;
                }
                Err(err) => {
                    tracing::warn!(
                        "Failed to read deferred snippet image `{}` (id: {id}): {err}",
                        path.display(),
                        id = clip.id()
                    );
                }
            }
        }

        tracing::warn!("Missing image payload for deferred clip (id: {id})", id = clip.id());
        clip
    }

    pub async fn is_snippet(&self, id: u64) -> bool { self.state.lock().await.is_snippet(id) }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, sync::Arc, time::Duration};

    use clipcat_base::{ClipEntry, ClipboardKind};
    use tokio::sync::broadcast::error::TryRecvError;

    use super::Config;
    use crate::{
        memory_store::{ClipStoreEvent, MemoryStore},
        platform_clipboard::LocalPlatformClipboard,
    };

    fn create_clips(n: usize) -> Vec<ClipEntry> {
        (0..n)
            .map(|i| {
                std::thread::sleep(Duration::from_millis(1));
                ClipEntry::from_string(i, ClipboardKind::Primary)
            })
            .collect()
    }

    #[tokio::test]
    async fn test_construction() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        assert!(store.is_empty().await);
        assert_eq!(store.len().await, 0);
        assert_eq!(store.capacity().await, super::config::DEFAULT_CAPACITY);
        assert!(store.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_none());

        let cap = 20;
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: cap,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );
        assert!(store.is_empty().await);
        assert_eq!(store.len().await, 0);
        assert_eq!(store.capacity().await, cap);
        assert!(store.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_none());
    }

    #[tokio::test]
    async fn test_capacity() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let cap = 10;
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: cap,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );
        assert_eq!(store.len().await, 0);
        assert_eq!(store.capacity().await, cap);

        let n = 20;
        let clips = create_clips(n);
        for clip in clips {
            let _ = store.insert(clip).await;
        }

        assert_eq!(store.len().await, cap);
        assert_eq!(store.capacity().await, cap);

        let n = 25;
        let clips = create_clips(n);
        // export/import contract: newest-first.
        let mut newest_first = clips.clone();
        newest_first.reverse();
        store.import(&newest_first).await;

        assert_eq!(store.len().await, cap);
        assert_eq!(store.capacity().await, cap);

        let exported = store.export(false).await;
        let expected = newest_first[..store.capacity().await].to_vec();
        assert_eq!(exported, expected);
    }

    #[tokio::test]
    async fn test_insert() {
        let n = 20;
        let clips = create_clips(n);
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        for clip in &clips {
            let _ = store.insert(clip.clone()).await;
        }

        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_some());
        assert_eq!(store.get_current_clip(ClipboardKind::Primary).await, clips.last().cloned());
        assert_eq!(store.len().await, n);

        let dumped = store.export(false).await.into_iter().collect::<HashSet<_>>();
        let clips = clips.into_iter().collect::<HashSet<_>>();

        assert_eq!(dumped, clips);
    }

    #[tokio::test]
    async fn test_import() {
        let n = 10;
        let clips = create_clips(n);
        let mut newest_first = clips.clone();
        newest_first.reverse();
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        store.import(&newest_first).await;
        assert_eq!(store.len().await, n);

        assert!(store.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_none());
        assert_eq!(store.len().await, n);

        let exported = store.export(false).await;
        assert_eq!(exported, newest_first);
    }

    #[tokio::test]
    async fn test_replace() {
        const MIME: mime::Mime = mime::TEXT_PLAIN_UTF_8;

        let data1 = "ABCDEFG";
        let data2 = "АБВГД";
        let clip = ClipEntry::new(data1.as_bytes(), &MIME, ClipboardKind::Clipboard, None).unwrap();
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        let old_id = store.insert(clip).await;
        assert_eq!(store.len().await, 1);

        let (ok, new_id) = store.replace(old_id, data2.as_bytes(), &MIME).await;
        assert!(ok);
        assert_ne!(old_id, new_id);
        assert_eq!(store.len().await, 1);

        let clip = store.get(new_id).await.unwrap();
        assert_eq!(clip.as_bytes(), data2.as_bytes());
        assert_eq!(clip.kind(), ClipboardKind::Clipboard);
    }

    #[tokio::test]
    async fn test_remove() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        assert_eq!(store.len().await, 0);
        assert!(!store.remove(43).await);

        let clip = ClipEntry::from_string("АБВГДЕ", ClipboardKind::Primary);
        let id = store.insert(clip).await;
        assert_eq!(store.len().await, 1);
        assert!(store.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_some());

        let ok = store.remove(id).await;
        assert!(ok);
        assert_eq!(store.len().await, 0);
        assert!(store.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(store.get_current_clip(ClipboardKind::Primary).await.is_none());

        let ok = store.remove(id).await;
        assert!(!ok);
    }

    #[tokio::test]
    async fn test_clear() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let n = 20;
        let clips = create_clips(n);
        let store = MemoryStore::new(platform_clipboard, Config::default());

        store.import(&clips).await;
        assert!(!store.is_empty().await);
        assert_eq!(store.len().await, n);

        store.clear().await;
        assert!(store.is_empty().await);
        assert_eq!(store.len().await, 0);
    }

    #[tokio::test]
    async fn test_capacity_zero_disables_history() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let cap = 0;
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: cap,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );
        assert_eq!(store.capacity().await, cap);

        let clips = create_clips(5);
        for clip in clips {
            let _ = store.insert(clip).await;
        }

        assert_eq!(store.len().await, 0, "With capacity 0, clips should be immediately evicted");
        assert!(store.export(false).await.is_empty(), "exported clips should be empty");
    }

    #[tokio::test]
    async fn test_subscribe_receives_inserted_clips() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        let mut rx = store.subscribe().await;

        let clips = create_clips(3);
        let ids: Vec<u64> = clips.iter().map(ClipEntry::id).collect();
        for clip in clips {
            let _ = store.insert(clip).await;
        }

        for expected_id in ids {
            let received = rx.try_recv().expect("subscriber should receive event");
            match received {
                ClipStoreEvent::Inserted { entry, category: _ } => {
                    assert_eq!(entry.id(), expected_id);
                }
                other => panic!("expected Inserted event, got {other:?}"),
            }
        }
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[tokio::test]
    async fn test_subscribe_no_subscriber_does_not_panic() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());

        for clip in create_clips(5) {
            let _ = store.insert(clip).await;
        }
        assert_eq!(store.len().await, 5);
    }

    #[tokio::test]
    async fn test_subscribe_receives_replaced_clip() {
        const MIME: mime::Mime = mime::TEXT_PLAIN_UTF_8;

        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        let old_id = store
            .insert(ClipEntry::new(b"original", &MIME, ClipboardKind::Clipboard, None).unwrap())
            .await;

        let mut rx = store.subscribe().await;
        let (ok, new_id) = store.replace(old_id, b"transformed", &MIME).await;
        assert!(ok);

        let received = rx.try_recv().expect("subscriber should receive replace event");
        match received {
            ClipStoreEvent::Replaced { old_id: got_old_id, new_entry, category } => {
                assert_eq!(category, clipcat_base::ClipEntryCategory::Normal);
                assert_eq!(got_old_id, old_id);
                assert_eq!(new_entry.id(), new_id);
                assert_eq!(new_entry.as_bytes(), b"transformed");
            }
            other => panic!("expected Replaced event, got {other:?}"),
        }
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[tokio::test]
    async fn test_subscribe_lagged_when_overrun() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: super::state::channel_capacity() * 2,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );
        let mut rx = store.subscribe().await;

        for clip in create_clips(super::state::channel_capacity() + 5) {
            let _ = store.insert(clip).await;
        }

        match rx.try_recv() {
            Err(TryRecvError::Lagged(_)) => {}
            other => panic!("expected Lagged error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_prefix() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let first_id = store.insert(first).await;

        let mut second = ClipEntry::from_string("hello wor", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let second_id = store.insert(second).await;

        assert_ne!(first_id, second_id);
        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "hello wor");
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_suffix_shrink() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string(
            "clipcat-notify : A tool for watching clipboard event",
            ClipboardKind::Clipboard,
        );
        let t = first.timestamp();
        let _first_id = store.insert(first).await;

        let mut second = ClipEntry::from_string(
            "lipcat-notify : A tool for watching clipboard event",
            ClipboardKind::Clipboard,
        );
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _second_id = store.insert(second).await;

        let mut third = ClipEntry::from_string(
            "ipcat-notify : A tool for watching clipboard event",
            ClipboardKind::Clipboard,
        );
        third.set_timestamp(t + time::Duration::milliseconds(20));
        let _third_id = store.insert(third).await;

        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "ipcat-notify : A tool for watching clipboard event");
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_suffix_grow() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("clipboard event", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second =
            ClipEntry::from_string("watching clipboard event", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "watching clipboard event");
    }

    #[tokio::test]
    async fn test_ordering_clock_rollback_preserves_copy_sequence() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        let t = time::macros::datetime!(2026-01-01 10:00:00 UTC);
        let first =
            ClipEntry::new(b"first", &mime::TEXT_PLAIN_UTF_8, ClipboardKind::Clipboard, Some(t))
                .unwrap();
        let second = ClipEntry::new(
            b"second",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 02:00:00 UTC)),
        )
        .unwrap();
        let third = ClipEntry::new(
            b"third",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 01:00:00 UTC)),
        )
        .unwrap();

        let _ = store.insert(first).await;
        let _ = store.insert(second).await;
        let _ = store.insert(third).await;

        let listed = store.list(80).await.into_iter().map(|m| m.preview).collect::<Vec<_>>();
        assert_eq!(listed, vec!["third", "second", "first"]);
    }

    #[tokio::test]
    async fn test_ordering_recopied_clip_becomes_newest() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        let alpha = ClipEntry::new(
            b"alpha",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 10:00:00 UTC)),
        )
        .unwrap();
        let beta = ClipEntry::new(
            b"beta",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 09:00:00 UTC)),
        )
        .unwrap();
        let alpha_again = ClipEntry::new(
            b"alpha",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 00:30:00 UTC)),
        )
        .unwrap();

        let _ = store.insert(alpha).await;
        let _ = store.insert(beta).await;
        let _ = store.insert(alpha_again).await;

        let listed = store.list(80).await.into_iter().map(|m| m.preview).collect::<Vec<_>>();
        assert_eq!(listed, vec!["alpha", "beta"]);
    }

    #[tokio::test]
    async fn test_ordering_eviction_uses_copy_sequence_not_timestamp() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 3,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        let a = ClipEntry::new(
            b"A",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 10:00:00 UTC)),
        )
        .unwrap();
        let b = ClipEntry::new(
            b"B",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 02:00:00 UTC)),
        )
        .unwrap();
        let c = ClipEntry::new(
            b"C",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 01:00:00 UTC)),
        )
        .unwrap();
        let a_again = ClipEntry::new(
            b"A",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 00:30:00 UTC)),
        )
        .unwrap();
        let d = ClipEntry::new(
            b"D",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 00:10:00 UTC)),
        )
        .unwrap();

        let _ = store.insert(a).await;
        let _ = store.insert(b).await;
        let _ = store.insert(c).await;
        let _ = store.insert(a_again).await;
        let _ = store.insert(d).await;

        let listed = store.list(80).await.into_iter().map(|m| m.preview).collect::<Vec<_>>();
        assert_eq!(listed, vec!["D", "A", "C"]);
    }

    #[tokio::test]
    async fn test_ordering_mark_promotes_clip_to_newest() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        let a = ClipEntry::new(
            b"A",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 01:00:00 UTC)),
        )
        .unwrap();
        let b = ClipEntry::new(
            b"B",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 09:00:00 UTC)),
        )
        .unwrap();
        let a_id = store.insert(a).await;
        let _ = store.insert(b).await;

        drop(store.mark(a_id, ClipboardKind::Clipboard).await.unwrap());

        let listed = store.list(80).await.into_iter().map(|m| m.preview).collect::<Vec<_>>();
        assert_eq!(listed, vec!["A", "B"]);
    }

    #[tokio::test]
    async fn test_ordering_import_export_round_trip_preserves_order() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::milliseconds(0),
                max_incremental_change_chars: None,
            },
        );

        let newest = ClipEntry::new(
            b"newest",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 00:00:00 UTC)),
        )
        .unwrap();
        let middle = ClipEntry::new(
            b"middle",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 10:00:00 UTC)),
        )
        .unwrap();
        let oldest = ClipEntry::new(
            b"oldest",
            &mime::TEXT_PLAIN_UTF_8,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 05:00:00 UTC)),
        )
        .unwrap();
        let clips = vec![newest, middle, oldest];

        store.import(&clips).await;
        let exported = store.export(false).await;
        assert_eq!(exported, clips);
    }

    #[tokio::test]
    async fn test_get_materializes_deferred_image() {
        let dir = tempfile::tempdir().unwrap();
        let png = clipcat_base::encode_raw_rgba_as_png(
            2,
            2,
            &[10_u8, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255, 10, 20, 30, 255],
        )
        .unwrap();
        let mut full =
            ClipEntry::new(&png, &mime::IMAGE_PNG, ClipboardKind::Clipboard, None).unwrap();
        let digest_hex = hex::encode(full.sha256_digest());
        let image_dir = dir.path().join("images");
        std::fs::create_dir_all(&image_dir).unwrap();
        std::fs::write(image_dir.join(format!("{digest_hex}.png")), &png).unwrap();

        full.defer_image_payload();
        assert!(full.is_image_deferred());

        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default())
            .with_image_store(crate::persistence::ImageStore::new(dir.path()));
        let id = store.insert(full).await;

        let got = store.get(id).await.unwrap();
        assert!(!got.is_image_deferred());
        assert_eq!(got.encoded().unwrap(), png);
    }

    #[tokio::test]
    async fn test_get_materializes_deferred_snippet_image_from_source_path() {
        let dir = tempfile::tempdir().unwrap();
        let png = clipcat_base::encode_raw_rgba_as_png(
            2,
            2,
            &[1_u8, 2, 3, 255, 1, 2, 3, 255, 1, 2, 3, 255, 1, 2, 3, 255],
        )
        .unwrap();
        let snippet_path = dir.path().join("snippet.png");
        std::fs::write(&snippet_path, &png).unwrap();

        let deferred = ClipEntry::new_deferred(
            &png,
            &mime::IMAGE_PNG,
            ClipboardKind::Clipboard,
            Some(time::macros::datetime!(2026-01-01 00:00:00 UTC)),
        )
        .unwrap();
        assert!(deferred.is_image_deferred());

        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(platform_clipboard, Config::default());
        let id = store
            .insert_snippet(crate::snippets::LoadedSnippet {
                entry: deferred,
                meta: clipcat_base::ClipSnippetMeta {
                    name: "snippet.png".to_owned(),
                    path: Some(snippet_path),
                    writable: false,
                    source_kind: clipcat_base::SnippetSourceKind::File,
                },
            })
            .await;

        let got = store.get(id).await.unwrap();
        assert!(!got.is_image_deferred());
        assert_eq!(got.encoded().unwrap(), png);
    }

    #[tokio::test]
    async fn test_insert_no_dedup_unrelated_within_threshold() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("goodbye moon", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        assert_eq!(store.len().await, 2);
    }

    #[tokio::test]
    async fn test_insert_no_dedup_over_threshold() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(1),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("hello wor", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::seconds(2));
        let _ = store.insert(second).await;

        assert_eq!(store.len().await, 2);
    }

    #[tokio::test]
    async fn test_insert_no_dedup_different_kind() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("hello wor", ClipboardKind::Primary);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        assert_eq!(store.len().await, 2);
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_cjk_suffix_shrink() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("你好世界，剪貼簿測試", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("好世界，剪貼簿測試", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        let mut third = ClipEntry::from_string("世界，剪貼簿測試", ClipboardKind::Clipboard);
        third.set_timestamp(t + time::Duration::milliseconds(20));
        let _ = store.insert(third).await;

        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "世界，剪貼簿測試");
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_cjk_prefix_shrink() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("你好世界，剪貼簿測試", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("你好世界，剪貼簿", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "你好世界，剪貼簿");
    }

    #[tokio::test]
    async fn test_insert_dedup_primary_threshold_unicode_mixed() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: None,
            },
        );

        let first = ClipEntry::from_string("Hello 🌏 世界 / Привет", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("ello 🌏 世界 / Привет", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        let mut third = ClipEntry::from_string("ello 🌏 世界 / Приве", ClipboardKind::Clipboard);
        third.set_timestamp(t + time::Duration::milliseconds(20));
        let _ = store.insert(third).await;

        assert_eq!(store.len().await, 1);
        let current = store.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.as_utf8_string(), "ello 🌏 世界 / Приве");
    }

    #[tokio::test]
    async fn test_insert_dedup_respects_max_incremental_change_chars() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: Some(1),
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        // 1-char shrink within limit: collapsed.
        let mut second = ClipEntry::from_string("hello worl", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;
        assert_eq!(store.len().await, 1);
        assert_eq!(
            store.get_current_clip(ClipboardKind::Clipboard).await.unwrap().as_utf8_string(),
            "hello worl"
        );

        // 2-char jump exceeds limit: not collapsed.
        let mut third = ClipEntry::from_string("hello wo", ClipboardKind::Clipboard);
        third.set_timestamp(t + time::Duration::milliseconds(20));
        let _ = store.insert(third).await;
        assert_eq!(store.len().await, 2);
    }

    #[tokio::test]
    async fn test_insert_dedup_max_incremental_change_chars_counts_unicode_chars() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: Some(1),
            },
        );

        let first = ClipEntry::from_string("你好世界", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("你好世", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;
        assert_eq!(store.len().await, 1);

        let mut third = ClipEntry::from_string("你", ClipboardKind::Clipboard);
        third.set_timestamp(t + time::Duration::milliseconds(20));
        let _ = store.insert(third).await;
        assert_eq!(store.len().await, 2);
    }

    #[tokio::test]
    async fn test_insert_dedup_max_incremental_change_chars_zero_disables_incremental_collapse() {
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let store = MemoryStore::new(
            platform_clipboard,
            Config {
                capacity: 20,
                primary_threshold: time::Duration::seconds(5),
                max_incremental_change_chars: Some(0),
            },
        );

        let first = ClipEntry::from_string("hello world", ClipboardKind::Clipboard);
        let t = first.timestamp();
        let _ = store.insert(first).await;

        let mut second = ClipEntry::from_string("hello worl", ClipboardKind::Clipboard);
        second.set_timestamp(t + time::Duration::milliseconds(10));
        let _ = store.insert(second).await;

        // diff is 1 char, so Some(0) does not collapse it.
        assert_eq!(store.len().await, 2);
    }
}

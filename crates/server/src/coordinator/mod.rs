use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use sigfinn::Handle;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::{
    error::Error,
    memory_store::{ClipStoreEvent, Error as MemoryStoreError, MemoryStore},
    notification::Notification,
    persistence::Persistence,
    snippets::{SnippetWatcherEvent, SnippetWatcherEventReceiver},
    watcher::ClipboardWatcher,
};

#[derive(Clone)]
pub struct Coordinator {
    store: MemoryStore,
    history: Persistence,
    dirty: Arc<AtomicBool>,
    history_flush_interval: Duration,
    watcher: ClipboardWatcher,
    notification: Notification,
}

enum Event {
    NewClip(ClipEntry),
    NewSnippet(ClipEntry),
    RemoveSnippet(u64),
    Flush,
    Shutdown,
}

impl Coordinator {
    pub fn new(
        store: MemoryStore,
        history: Persistence,
        watcher: ClipboardWatcher,
        notification: Notification,
        history_flush_interval: Duration,
    ) -> Self {
        Self {
            store,
            history,
            dirty: Arc::new(AtomicBool::new(false)),
            history_flush_interval,
            watcher,
            notification,
        }
    }

    #[inline]
    pub fn watcher(&self) -> ClipboardWatcher { self.watcher.clone() }

    #[inline]
    pub async fn subscribe(&self) -> broadcast::Receiver<ClipStoreEvent> {
        self.store.subscribe().await
    }

    #[inline]
    pub async fn import(&self, clips: &[ClipEntry]) { self.store.import(clips).await; }

    #[inline]
    pub async fn insert_snippets(&self, snippets: &[ClipEntry]) {
        self.store.insert_snippets(snippets).await;
    }

    #[inline]
    pub async fn list(&self, preview_length: usize) -> Vec<ClipEntryMetadata> {
        self.store.list(preview_length).await
    }

    #[inline]
    pub async fn get(&self, id: u64) -> Option<ClipEntry> { self.store.get(id).await }

    #[inline]
    pub async fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        self.store.get_current_clip(kind).await
    }

    #[inline]
    pub async fn len(&self) -> usize { self.store.len().await }

    pub async fn insert(&self, data: ClipEntry) -> Result<u64, crate::persistence::Error> {
        self.notify_inserted(&data);
        let id = self.store.insert(data.clone()).await;
        if !self.store.is_snippet(id).await {
            self.history.put(&data).await?;
        }
        Ok(id)
    }

    #[inline]
    pub async fn remove(&self, id: u64) -> bool {
        let removed = self.store.remove(id).await;
        if removed && let Err(err) = self.history.remove(id).await {
            tracing::warn!("Failed to persist clipboard removal, id {id}, error: {err}");
            self.dirty.store(true, Ordering::Release);
        }
        removed
    }

    pub async fn batch_remove(&self, ids: &[u64]) -> Vec<u64> {
        let removed = self.store.remove_batch(ids).await;
        for &id in &removed {
            if let Err(err) = self.history.remove(id).await {
                tracing::warn!("Failed to persist clipboard removal, id {id}, error: {err}");
                self.dirty.store(true, Ordering::Release);
            }
        }
        removed
    }

    pub async fn clear(&self) -> Result<(), crate::persistence::Error> {
        self.store.clear().await;
        self.history.clear().await?;
        self.notification.on_history_cleared();
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }

    pub async fn replace(&self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        let (ok, new_id) = self.store.replace(old_id, data, mime).await;
        if ok {
            self.dirty.store(true, Ordering::Release);
        }
        (ok, new_id)
    }

    pub async fn mark(
        &self,
        id: u64,
        clipboard_kind: ClipboardKind,
    ) -> Result<bool, MemoryStoreError> {
        let changed = self.store.mark(id, clipboard_kind).await?;
        if changed.is_some() {
            self.dirty.store(true, Ordering::Release);
            return Ok(true);
        }
        Ok(false)
    }

    #[inline]
    pub async fn remove_snippet(&self, id: u64) -> bool { self.store.remove_snippet(id).await }

    #[inline]
    pub async fn flush(&self) -> Result<(), crate::persistence::Error> {
        self.persist_history(true).await
    }

    #[inline]
    async fn flush_if_dirty(&self) -> Result<(), crate::persistence::Error> {
        self.persist_history(false).await
    }

    async fn persist_history(&self, force: bool) -> Result<(), crate::persistence::Error> {
        let capacity = self.store.capacity().await;
        let clips = self.store.export(false).await;
        let was_dirty = if force {
            self.dirty.swap(false, Ordering::AcqRel)
        } else {
            if !self.dirty.swap(false, Ordering::AcqRel) {
                return Ok(());
            }
            true
        };

        match self.history.save_and_shrink_to(&clips, capacity).await {
            Ok(()) => Ok(()),
            Err(err) => {
                if was_dirty {
                    self.dirty.store(true, Ordering::Release);
                }
                Err(err)
            }
        }
    }

    async fn shutdown_flush(&self) -> Result<(), crate::persistence::Error> {
        let was_dirty = self.dirty.swap(false, Ordering::AcqRel);
        if !was_dirty {
            return Ok(());
        }
        let capacity = self.store.capacity().await;
        let clips = self.store.export(false).await;
        match self.history.save_and_shrink_to(&clips, capacity).await {
            Ok(()) => Ok(()),
            Err(err) => {
                self.dirty.store(true, Ordering::Release);
                Err(err)
            }
        }
    }

    #[inline]
    pub fn history_path(&self) -> &Path { self.history.path() }

    fn notify_inserted(&self, entry: &ClipEntry) {
        match entry.as_ref() {
            clipcat_base::ClipboardContent::Image { width, height, bytes, .. } => {
                self.notification.on_image_fetched(bytes.len(), *width, *height);
            }
            clipcat_base::ClipboardContent::Plaintext(text) => {
                self.notification.on_plaintext_fetched(text.chars().count());
            }
        }
    }

    async fn sync_clip_across_clipboards(&self, id: u64, source_kind: ClipboardKind) {
        let target_kind = match source_kind {
            ClipboardKind::Clipboard => ClipboardKind::Primary,
            ClipboardKind::Primary => ClipboardKind::Clipboard,
            ClipboardKind::Secondary => return,
        };

        let should_sync =
            self.get_current_clip(target_kind).await.is_none_or(|current| current.id() != id);
        if !should_sync {
            return;
        }

        if let Err(err) = self.mark(id, target_kind).await {
            tracing::warn!("{err}");
        }
    }

    pub async fn run(
        &self,
        synchronize_selection_with_clipboard: bool,
        mut snippet_event_receiver: SnippetWatcherEventReceiver,
        handle: Handle<Error>,
        shutdown_token: CancellationToken,
    ) -> crate::Result<()> {
        let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
        let snippets_event_handle = tokio::spawn({
            let send = send.clone();
            async move {
                while let Some(event) = snippet_event_receiver.recv().await {
                    let event = match event {
                        SnippetWatcherEvent::Add(clip) => Event::NewSnippet(clip),
                        SnippetWatcherEvent::Remove(id) => Event::RemoveSnippet(id),
                    };
                    drop(send.send(event));
                }
            }
        });
        let clip_receiver_handle = tokio::spawn({
            let send = send.clone();
            let watcher = self.watcher.clone();
            async move {
                let mut clip_recv = watcher.subscribe();
                loop {
                    match clip_recv.recv().await {
                        Ok(clip) => drop(send.send(Event::NewClip(clip))),
                        Err(broadcast::error::RecvError::Closed) => {
                            tracing::info!(
                                "ClipboardWatcher is closing, no further clip will be received"
                            );

                            tracing::info!("Internal shutdown signal is sent");
                            handle.shutdown();

                            drop(send.send(Event::Shutdown));
                            break;
                        }
                        Err(broadcast::error::RecvError::Lagged(_)) => {}
                    }
                }
            }
        });

        let flush_handle = tokio::spawn({
            let send = send.clone();
            let flush_interval = self.history_flush_interval;
            async move {
                let mut timer = tokio::time::interval(flush_interval);
                loop {
                    let _unused = timer.tick().await;
                    if send.send(Event::Flush).is_err() {
                        break;
                    }
                }
            }
        });

        let shutdown_handle = tokio::spawn({
            let send = send.clone();
            async move {
                shutdown_token.cancelled().await;
                drop(send.send(Event::Shutdown));
            }
        });

        while let Some(event) = recv.recv().await {
            match event {
                Event::Shutdown => break,
                Event::Flush => {
                    if let Err(err) = self.flush_if_dirty().await {
                        tracing::warn!("Failed to flush clipboard history, error: {err}");
                    }
                }
                Event::RemoveSnippet(clip_id) => {
                    let _ = self.remove_snippet(clip_id).await;
                }
                Event::NewSnippet(snippet) => {
                    self.insert_snippets(&[snippet]).await;
                }
                Event::NewClip(clip) => {
                    tracing::debug!(
                        "New clip: {kind} [{basic_info}]",
                        kind = clip.kind(),
                        basic_info = clip.basic_information()
                    );

                    match self.insert(clip.clone()).await {
                        Ok(id) => {
                            if synchronize_selection_with_clipboard {
                                self.sync_clip_across_clipboards(id, clip.kind()).await;
                            }
                        }
                        Err(err) => {
                            tracing::error!("{err}");
                        }
                    }
                }
            }
        }

        tracing::info!("Save history and shrink to capacity");
        if let Err(err) = self.shutdown_flush().await {
            tracing::warn!("Failed to save history, error: {err}");
        }
        tracing::info!("Clips are stored in `{path}`", path = self.history_path().display());

        snippets_event_handle.abort();
        clip_receiver_handle.abort();
        shutdown_handle.abort();
        flush_handle.abort();

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use clipcat_base::{ClipEntry, ClipboardKind};

    use super::Coordinator;
    use crate::{
        memory_store::MemoryStore,
        notification::Notification,
        persistence::Persistence,
        platform_clipboard::LocalPlatformClipboard,
        watcher::{ClipboardWatcher, ClipboardWatcherOptions},
    };

    fn make_text(text: &str) -> ClipEntry { ClipEntry::from_string(text, ClipboardKind::Clipboard) }

    async fn build_coordinator(
        dir: &tempfile::TempDir,
    ) -> (Coordinator, Arc<LocalPlatformClipboard>, ClipboardWatcherOptions) {
        let (notification, _worker) = Notification::new_dummy();
        let platform_clipboard = Arc::new(LocalPlatformClipboard::new());
        let opts = ClipboardWatcherOptions::default();
        let clip_filter = Arc::new(opts.generate_clip_filter().unwrap());
        let (watcher, _watcher_worker) = ClipboardWatcher::new(
            platform_clipboard.clone(),
            opts.clone(),
            clip_filter,
            notification.clone(),
        );
        let store =
            MemoryStore::new(platform_clipboard.clone(), crate::memory_store::Config::default());
        let persistence = Persistence::new(dir.path()).await.unwrap();
        let coordinator =
            Coordinator::new(store, persistence, watcher, notification, Duration::from_millis(100));
        (coordinator, platform_clipboard, opts)
    }

    #[tokio::test]
    async fn insert_persists_non_snippet_and_lists_it() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;

        let clip = make_text("hello");
        let id = coordinator.insert(clip.clone()).await.unwrap();

        let got = coordinator.get(id).await.unwrap();
        assert_eq!(got.as_utf8_string(), "hello");
        assert_eq!(coordinator.len().await, 1);

        let listed = coordinator.list(64).await;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, id);

        let persisted = Persistence::new(dir.path()).await.unwrap().load().await.unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].id(), id);
    }

    #[tokio::test]
    async fn insert_snippets_are_not_persisted_to_history() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let snippet = make_text("snippet");

        coordinator.insert_snippets(std::slice::from_ref(&snippet)).await;
        assert_eq!(coordinator.len().await, 1);
        assert!(coordinator.get(snippet.id()).await.is_some());

        let persisted = Persistence::new(dir.path()).await.unwrap().load().await.unwrap();
        assert_eq!(persisted, Vec::<ClipEntry>::new());
    }

    #[tokio::test]
    async fn remove_and_batch_remove_update_store_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let clip_a = make_text("a");
        let clip_b = make_text("b");
        let clip_c = make_text("c");
        let id_a = coordinator.insert(clip_a).await.unwrap();
        let id_b = coordinator.insert(clip_b).await.unwrap();
        let id_c = coordinator.insert(clip_c).await.unwrap();

        assert!(coordinator.remove(id_a).await);
        let remaining = coordinator.list(64).await;
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().all(|m| m.id != id_a));

        let removed = coordinator.batch_remove(&[id_b, 999, id_c]).await;
        assert_eq!(removed, vec![id_b, id_c]);
        assert_eq!(coordinator.len().await, 0);

        let persisted = Persistence::new(dir.path()).await.unwrap().load().await.unwrap();
        assert_eq!(persisted, Vec::<ClipEntry>::new());
    }

    #[tokio::test]
    async fn clear_empties_store_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let _unused = coordinator.insert(make_text("a")).await.unwrap();
        let _unused = coordinator.insert(make_text("b")).await.unwrap();

        coordinator.clear().await.unwrap();
        assert_eq!(coordinator.len().await, 0);

        let persisted = Persistence::new(dir.path()).await.unwrap().load().await.unwrap();
        assert_eq!(persisted, Vec::<ClipEntry>::new());
    }

    #[tokio::test]
    async fn replace_updates_content_and_flush_persists() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let old = make_text("old");
        let old_id = coordinator.insert(old).await.unwrap();

        let (ok, new_id) = coordinator.replace(old_id, b"new", &mime::TEXT_PLAIN_UTF_8).await;
        assert!(ok);
        assert_ne!(old_id, new_id);
        assert_eq!(coordinator.get(new_id).await.unwrap().as_utf8_string(), "new");
        assert!(coordinator.get(old_id).await.is_none());

        coordinator.flush().await.unwrap();
        let persisted = Persistence::new(dir.path()).await.unwrap().load().await.unwrap();
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].as_utf8_string(), "new");
    }

    #[tokio::test]
    async fn mark_returns_true_for_existing_clip() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let id = coordinator.insert(make_text("mark-me")).await.unwrap();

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
    async fn remove_snippet_removes_only_snippets() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let snippet = make_text("snippet");
        let regular = make_text("regular");
        let snippet_id = snippet.id();
        let regular_id = coordinator.insert(regular).await.unwrap();
        coordinator.insert_snippets(&[snippet]).await;

        assert!(!coordinator.remove_snippet(regular_id).await);
        assert!(coordinator.remove_snippet(snippet_id).await);
        assert!(coordinator.get(snippet_id).await.is_none());
        assert!(coordinator.get(regular_id).await.is_some());
    }

    #[tokio::test]
    async fn sync_clipboard_to_primary_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let clip = make_text("hello");
        let id = coordinator.insert(clip).await.unwrap();

        coordinator.sync_clip_across_clipboards(id, ClipboardKind::Clipboard).await;

        let current = coordinator.get_current_clip(ClipboardKind::Primary).await.unwrap();
        assert_eq!(current.id(), id);
    }

    #[tokio::test]
    async fn sync_primary_to_clipboard_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let (coordinator, _clipboard, _opts) = build_coordinator(&dir).await;
        let clip = ClipEntry::from_string("from-primary", ClipboardKind::Primary);
        let id = coordinator.insert(clip).await.unwrap();

        coordinator.sync_clip_across_clipboards(id, ClipboardKind::Primary).await;

        let current = coordinator.get_current_clip(ClipboardKind::Clipboard).await.unwrap();
        assert_eq!(current.id(), id);
    }
}

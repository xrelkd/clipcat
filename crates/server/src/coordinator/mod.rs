use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use lifeline::Handle;
use tokio::sync::broadcast;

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

    #[expect(
        clippy::too_many_lines,
        reason = "Event loop coordinates multiple sources; splitting would obscure control flow"
    )]
    pub async fn run(
        &self,
        synchronize_selection_with_clipboard: bool,
        mut snippet_event_receiver: SnippetWatcherEventReceiver,
        handle: Handle<Error>,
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
            let handle = handle.clone();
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
            let shutdown_token = handle.shutdown_token();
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
mod tests;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use sigfinn::{Handle, Shutdown};
use tokio::sync::broadcast;

use crate::{
    clipboard_history_store::{ClipboardHistoryStore, Error as ManagerError},
    error::Error,
    history_repository::HistoryRepository,
    notification,
    snippets::{SnippetWatcherEvent, SnippetWatcherEventReceiver},
    watcher::{ClipboardWatcher, ClipboardWatcherToggle},
};

#[derive(Clone)]
pub struct Coordinator {
    manager: ClipboardHistoryStore,
    history: HistoryRepository,
    dirty: Arc<AtomicBool>,
    watcher: ClipboardWatcher,
    watcher_toggle: ClipboardWatcherToggle,
    notification: notification::Notification,
}

enum Event {
    NewClip(ClipEntry),
    NewSnippet(ClipEntry),
    RemoveSnippet(u64),
    Shutdown,
}

impl Coordinator {
    pub fn new(
        manager: ClipboardHistoryStore,
        history: HistoryRepository,
        watcher: ClipboardWatcher,
        watcher_toggle: ClipboardWatcherToggle,
        notification: notification::Notification,
    ) -> Self {
        Self {
            manager,
            history,
            dirty: Arc::new(AtomicBool::new(false)),
            watcher,
            watcher_toggle,
            notification,
        }
    }

    pub fn watcher_toggle(&self) -> ClipboardWatcherToggle { self.watcher_toggle.clone() }

    pub async fn subscribe(&self) -> broadcast::Receiver<ClipEntry> {
        self.manager.subscribe().await
    }

    pub async fn import(&self, clips: &[ClipEntry]) { self.manager.import(clips).await; }

    pub async fn insert_snippets(&self, snippets: &[ClipEntry]) {
        self.manager.insert_snippets(snippets).await;
    }

    pub async fn list(&self, preview_length: usize) -> Vec<ClipEntryMetadata> {
        self.manager.list(preview_length).await
    }

    pub async fn get(&self, id: u64) -> Option<ClipEntry> { self.manager.get(id).await }

    pub async fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        self.manager.get_current_clip(kind).await
    }

    pub async fn len(&self) -> usize { self.manager.len().await }

    pub async fn insert(&self, data: ClipEntry) -> Result<u64, crate::history_repository::Error> {
        self.notify_inserted(&data);
        let id = self.manager.insert(data.clone()).await;
        if !self.manager.is_snippet(id).await {
            self.history.put(&data).await?;
            self.dirty.store(false, Ordering::Release);
        }
        Ok(id)
    }

    pub async fn remove(&self, id: u64) -> bool {
        let removed = self.manager.remove(id).await;
        if removed {
            self.dirty.store(true, Ordering::Release);
        }
        removed
    }

    pub async fn batch_remove(&self, ids: &[u64]) -> Vec<u64> {
        let mut removed = Vec::new();
        for &id in ids {
            if self.manager.remove(id).await {
                removed.push(id);
            }
        }
        if !removed.is_empty() {
            self.dirty.store(true, Ordering::Release);
        }
        removed
    }

    pub async fn clear(&self) -> Result<(), crate::history_repository::Error> {
        self.manager.clear().await;
        self.history.clear().await?;
        self.notification.on_history_cleared();
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }

    pub async fn replace(&self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        let (ok, new_id) = self.manager.replace(old_id, data, mime).await;
        if ok {
            self.dirty.store(true, Ordering::Release);
        }
        (ok, new_id)
    }

    pub async fn mark(&self, id: u64, clipboard_kind: ClipboardKind) -> Result<bool, ManagerError> {
        let changed = self.manager.mark(id, clipboard_kind).await?;
        if changed.is_some() {
            self.dirty.store(true, Ordering::Release);
            return Ok(true);
        }
        Ok(false)
    }

    pub async fn remove_snippet(&self, id: u64) -> bool { self.manager.remove_snippet(id).await }

    pub async fn flush_if_dirty(&self) -> Result<(), crate::history_repository::Error> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let clips = self.manager.export(false).await;
        let capacity = self.manager.capacity().await;
        self.history.save_and_shrink_to(&clips, capacity).await
    }

    pub async fn shutdown_flush(&self) -> Result<(), crate::history_repository::Error> {
        let clips = self.manager.export(false).await;
        let capacity = self.manager.capacity().await;
        if self.dirty.swap(false, Ordering::AcqRel) {
            self.history.save_and_shrink_to(&clips, capacity).await?;
        } else {
            // ensure on-disk representation is compacted to current capacity at
            // shutdown
            self.history.shrink_to(capacity).await?;
        }
        Ok(())
    }

    pub async fn history_path(&self) -> std::path::PathBuf { self.history.path().await }

    fn notify_inserted(&self, entry: &ClipEntry) {
        match entry.as_ref() {
            clipcat_base::ClipboardContent::Image { width, height, bytes } => {
                self.notification.on_image_fetched(bytes.len(), *width, *height);
            }
            clipcat_base::ClipboardContent::Plaintext(text) => {
                self.notification.on_plaintext_fetched(text.chars().count());
            }
        }
    }

    pub async fn run(
        &self,
        synchronize_selection_with_clipboard: bool,
        mut snippet_event_receiver: SnippetWatcherEventReceiver,
        handle: Handle<Error>,
        shutdown_signal: Shutdown,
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
        let shutdown_handle = tokio::spawn(async move {
            shutdown_signal.await;
            drop(send.send(Event::Shutdown));
        });

        while let Some(event) = recv.recv().await {
            match event {
                Event::Shutdown => break,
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
                            if synchronize_selection_with_clipboard
                                && clip.kind() == ClipboardKind::Clipboard
                                && let Err(err) = self.mark(id, ClipboardKind::Primary).await
                            {
                                tracing::warn!("{err}");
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
        tracing::info!("Clips are stored in `{path}`", path = self.history_path().await.display());

        snippets_event_handle.abort();
        clip_receiver_handle.abort();
        shutdown_handle.abort();

        Ok(())
    }
}

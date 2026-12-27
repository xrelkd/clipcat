mod config;

use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use lifeline::Handle;
use tokio::{sync::broadcast, task::JoinSet};
use tokio_util::sync::CancellationToken;

pub use self::config::Config;
use crate::{
    error::Error,
    memory_store::{ClipStoreEvent, Error as MemoryStoreError, MemoryStore},
    notification::Notification,
    persistence::Persistence,
    snippets::{LoadedSnippet, SnippetManager, SnippetWatcherEvent},
    watcher::ClipboardWatcher,
};

#[derive(Clone)]
pub struct Coordinator {
    store: MemoryStore,
    history: Persistence,
    dirty: Arc<AtomicBool>,
    watcher: ClipboardWatcher,
    notification: Notification,
    snippet_manager: SnippetManager,
    config: Config,
    unsupported_sync_targets: Arc<Mutex<HashSet<ClipboardKind>>>,
}

enum Event {
    NewClip(ClipEntry),
    NewSnippet(LoadedSnippet),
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
        snippet_manager: SnippetManager,
        config: Config,
    ) -> Self {
        Self {
            store,
            history,
            dirty: Arc::new(AtomicBool::new(false)),
            watcher,
            notification,
            snippet_manager,
            config,
            unsupported_sync_targets: Arc::new(Mutex::new(HashSet::new())),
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

    pub async fn insert_normal(&self, entry: ClipEntry) -> Result<u64, Error> {
        self.notify_inserted(&entry);
        let id = self.store.insert(entry.clone()).await;
        if !self.store.is_snippet(id).await {
            self.history.put(&entry).await.map_err(|source| Error::PersistHistory { source })?;
        }
        Ok(id)
    }

    pub async fn insert_snippet(
        &self,
        name: Option<String>,
        data: &[u8],
        mime: &mime::Mime,
    ) -> Result<u64, Error> {
        let name = name.filter(|n| !n.trim().is_empty());
        let snippet = self.snippet_manager.add_managed_snippet(name, data, mime).await?;
        let id = self.store.insert_snippet(snippet).await;
        Ok(id)
    }

    pub async fn promote_to_snippet(&self, id: u64, name: Option<String>) -> Result<u64, Error> {
        let Some(entry) = self.store.get(id).await else {
            return Err(Error::ClipNotFound { id });
        };
        if self.store.is_snippet(id).await {
            return Err(Error::ClipAlreadySnippet { id });
        }

        let name = name.filter(|n| !n.trim().is_empty());
        let snippet =
            self.snippet_manager.add_managed_snippet(name, entry.as_bytes(), &entry.mime()).await?;

        // Remove the original normal clip before inserting the promoted
        // snippet. `ClipEntry` id is content-hash based, so promoting identical
        // content produces the same id; inserting then removing would delete
        // the snippet.
        let removed = self.store.remove(id).await;
        let new_id = self.store.insert_snippet(snippet).await;
        if removed && let Err(err) = self.history.remove(id).await {
            tracing::warn!(
                "Failed to persist clipboard removal after promoting clip {id} to snippet: {err}"
            );
            self.dirty.store(true, Ordering::Release);
        }

        Ok(new_id)
    }

    #[inline]
    pub async fn insert_snippets(&self, snippets: &[LoadedSnippet]) {
        self.store.insert_snippets(snippets).await;
    }

    async fn handle_new_snippet(&self, snippet: LoadedSnippet) {
        let previous_id = self.snippet_manager.upsert_loaded_snippet(&snippet).await;
        self.insert_snippets(std::slice::from_ref(&snippet)).await;
        if let Some(previous_id) = previous_id {
            let _removed = self.store.remove(previous_id).await;
        }
    }

    pub async fn remove(&self, id: u64) -> Result<bool, Error> {
        if self.store.is_snippet(id).await {
            return self.remove_snippet(id).await;
        }
        let removed = self.store.remove(id).await;
        if removed && let Err(err) = self.history.remove(id).await {
            tracing::warn!("Failed to persist clipboard removal, id {id}, error: {err}");
            self.dirty.store(true, Ordering::Release);
        }
        Ok(removed)
    }

    pub async fn batch_remove(&self, ids: &[u64]) -> Vec<u64> {
        let mut removed = Vec::new();
        let mut normal_ids = Vec::new();

        for &id in ids {
            if self.store.is_snippet(id).await {
                match self.snippet_manager.remove_snippet(id).await {
                    Ok(true) => {
                        let _ = self.store.remove(id).await;
                        removed.push(id);
                    }
                    Ok(false) => {}
                    Err(err) => {
                        tracing::warn!("Failed to remove snippet {id}: {err}");
                    }
                }
            } else {
                normal_ids.push(id);
            }
        }

        let mut normal_removed = self.store.remove_batch(&normal_ids).await;
        for &id in &normal_removed {
            if let Err(err) = self.history.remove(id).await {
                tracing::warn!("Failed to persist clipboard removal, id {id}, error: {err}");
                self.dirty.store(true, Ordering::Release);
            }
        }
        removed.append(&mut normal_removed);
        removed
    }

    pub async fn clear(&self) -> Result<(), crate::persistence::Error> {
        self.store.clear().await;
        self.history.clear().await?;
        self.notification.on_history_cleared();
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }

    pub async fn replace(
        &self,
        old_id: u64,
        data: &[u8],
        mime: &mime::Mime,
    ) -> Result<(bool, u64), Error> {
        if self.store.is_snippet(old_id).await {
            return self.replace_snippet(old_id, data, mime).await;
        }
        let (ok, new_id) = self.store.replace(old_id, data, mime).await;
        if ok {
            self.dirty.store(true, Ordering::Release);
        }
        Ok((ok, new_id))
    }

    async fn replace_snippet(
        &self,
        old_id: u64,
        data: &[u8],
        mime: &mime::Mime,
    ) -> Result<(bool, u64), Error> {
        let Some(old_clip) = self.store.get(old_id).await else {
            return Err(Error::ClipNotFound { id: old_id });
        };
        if old_clip.mime().type_() == mime::IMAGE {
            // Requested policy: do not support image snippet editing.
            // Also reject editing an image snippet even if a text payload is
            // sent.
            return Err(Error::SnippetImageEditUnsupported);
        }
        if mime.type_() != mime::TEXT {
            return Err(Error::SnippetImageEditUnsupported);
        }

        let snippet = self.snippet_manager.update_snippet(old_id, data, mime).await?;
        let (ok, new_id) = self.store.replace_snippet(old_id, snippet).await;
        Ok((ok, new_id))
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

    async fn remove_snippet(&self, id: u64) -> Result<bool, Error> {
        let removed = self.snippet_manager.remove_snippet(id).await?;
        if removed {
            let _ = self.store.remove(id).await;
        }
        Ok(removed)
    }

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

    fn is_unsupported_sync_target(&self, kind: ClipboardKind) -> bool {
        self.unsupported_sync_targets.lock().is_ok_and(|set| set.contains(&kind))
    }

    fn remember_unsupported_sync_target(&self, kind: ClipboardKind) -> bool {
        self.unsupported_sync_targets.lock().is_ok_and(|mut set| set.insert(kind))
    }

    async fn sync_clip_across_clipboards(&self, id: u64, source_kind: ClipboardKind) {
        for &target_kind in self.config.targets_for(source_kind) {
            if target_kind == source_kind || self.is_unsupported_sync_target(target_kind) {
                continue;
            }

            let should_sync =
                self.get_current_clip(target_kind).await.is_none_or(|current| current.id() != id);
            if !should_sync {
                continue;
            }

            if let Err(err) = self.mark(id, target_kind).await {
                let is_unsupported = matches!(
                    &err,
                    MemoryStoreError::StoreClipboardContent {
                        source: crate::platform_clipboard::Error::UnsupportedClipboardKind { .. }
                    }
                );
                if is_unsupported {
                    if self.remember_unsupported_sync_target(target_kind) {
                        tracing::warn!(
                            "Selection sync target {target_kind} is not supported on this \
                             platform; disabling this target for future sync attempts"
                        );
                    } else {
                        tracing::debug!(
                            "Selection sync target {target_kind} is not supported on this \
                             platform; skipping"
                        );
                    }
                } else {
                    tracing::warn!("Failed to synchronize clip {id} to {target_kind}: {err}");
                }
            }
        }
    }

    pub async fn run(
        &self,
        handle: Handle<Error, true>,
        shutdown_token: CancellationToken,
    ) -> crate::Result<()> {
        let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
        let mut tasks = JoinSet::new();
        let mut snippet_event_receiver = self.snippet_manager.subscribe();
        drop(tasks.spawn({
            let send = send.clone();
            async move {
                while let Some(event) = snippet_event_receiver.recv().await {
                    let event = match event {
                        SnippetWatcherEvent::Add { clip, meta } => {
                            Event::NewSnippet(LoadedSnippet { entry: *clip, meta })
                        }
                        SnippetWatcherEvent::Remove(id) => Event::RemoveSnippet(id),
                    };
                    drop(send.send(event));
                }
            }
        }));
        drop(tasks.spawn({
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
        }));

        drop(tasks.spawn({
            let shutdown_token = shutdown_token.clone();
            let flush_interval = self.config.history_flush_interval;
            async move {
                let mut timer = tokio::time::interval(flush_interval);
                loop {
                    tokio::select! {
                        () = shutdown_token.cancelled() => {
                            drop(send.send(Event::Shutdown));
                            break;
                        }
                        _ = timer.tick() => {
                            if send.send(Event::Flush).is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        }));

        while let Some(event) = recv.recv().await {
            match event {
                Event::Shutdown => break,
                Event::Flush => {
                    if let Err(err) = self.flush_if_dirty().await {
                        tracing::warn!("Failed to flush clipboard history, error: {err}");
                    }
                }
                Event::RemoveSnippet(clip_id) => {
                    let removed = self.snippet_manager.forget_snippet(clip_id).await;
                    if removed {
                        let _ = self.store.remove(clip_id).await;
                    }
                }
                Event::NewSnippet(snippet) => {
                    self.handle_new_snippet(snippet).await;
                }
                Event::NewClip(clip) => {
                    tracing::debug!(
                        "New clip: {kind} [{basic_info}]",
                        kind = clip.kind(),
                        basic_info = clip.basic_information()
                    );

                    match self.insert_normal(clip.clone()).await {
                        Ok(id) => self.sync_clip_across_clipboards(id, clip.kind()).await,
                        Err(err) => tracing::error!("{err}"),
                    }
                }
            }
        }

        tracing::info!("Save history and shrink to capacity");
        if let Err(err) = self.shutdown_flush().await {
            tracing::warn!("Failed to save history, error: {err}");
        }
        tracing::info!("Clips are stored in `{path}`", path = self.history_path().display());

        tasks.abort_all();
        while tasks.join_next().await.is_some() {}

        Ok(())
    }
}

#[cfg(test)]
mod tests;

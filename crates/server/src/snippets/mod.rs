mod event_handler;
mod inner;

use std::{path::PathBuf, sync::Arc};

use clipcat_base::{ClipEntry, ClipSnippetMeta};

pub use self::event_handler::{SnippetWatcherEvent, SnippetWatcherEventReceiver};
use self::inner::SnippetManagerInner;
use crate::{config, error::Error};

#[derive(Clone)]
pub struct SnippetManager {
    inner: Arc<SnippetManagerInner>,
}

impl SnippetManager {
    /// Starts snippet file watching and loads configured/managed snippets.
    ///
    /// # Errors
    ///
    /// Returns an error if the file watcher or managed directory cannot be
    /// created.
    pub async fn start(
        configs: &[config::SnippetConfig],
        managed_dir: PathBuf,
    ) -> Result<Self, Error> {
        Ok(Self { inner: Arc::new(SnippetManagerInner::start(configs, managed_dir).await?) })
    }

    /// Loads clips from configured and managed snippet sources.
    #[must_use]
    pub fn initial_clips(&self) -> Vec<LoadedSnippet> { self.inner.initial_clips() }

    /// Adds a runtime snippet by writing it to the managed directory.
    ///
    /// # Errors
    pub async fn add_managed_snippet(
        &self,
        name: Option<String>,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<LoadedSnippet, Error> {
        self.inner.add_managed_snippet(name, content, mime).await
    }

    /// Updates a writable text snippet's content.
    ///
    /// # Errors
    pub async fn update_snippet(
        &self,
        id: u64,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<LoadedSnippet, Error> {
        self.inner.update_snippet(id, content, mime).await
    }

    /// Removes a managed snippet file. Returns false if not found or not
    /// removable.
    ///
    /// # Errors
    pub async fn remove_snippet(&self, id: u64) -> Result<bool, Error> {
        self.inner.remove_snippet(id).await
    }

    /// Forgets a snippet record without deleting the backing file.
    pub async fn forget_snippet(&self, id: u64) -> bool { self.inner.forget_snippet(id).await }

    /// Upserts a loaded snippet into manager state and returns the previous id
    /// for the same path when it changed.
    pub async fn upsert_loaded_snippet(&self, snippet: &LoadedSnippet) -> Option<u64> {
        self.inner.upsert_loaded_snippet(snippet).await
    }

    /// Subscribes to snippet change events.
    #[must_use]
    pub fn subscribe(&self) -> SnippetWatcherEventReceiver { self.inner.subscribe() }
}

#[derive(Clone, Debug)]
pub struct LoadedSnippet {
    pub entry: ClipEntry,
    pub meta: ClipSnippetMeta,
}

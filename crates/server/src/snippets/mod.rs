mod event_handler;
mod inner;

use std::{path::PathBuf, sync::Arc};

use clipcat_base::ClipEntry;

use self::inner::SnippetManagerInner;
pub use self::{
    event_handler::{SnippetWatcherEvent, SnippetWatcherEventReceiver},
    inner::SnippetRecord,
};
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
    pub async fn initial_clips(&self) -> Vec<ClipEntry> { self.inner.initial_clips().await }

    pub async fn record(&self, id: u64) -> Option<SnippetRecord> { self.inner.record(id).await }

    /// Adds a runtime snippet by writing it to the managed directory.
    ///
    /// # Errors
    pub async fn add_managed_snippet(
        &self,
        name: Option<String>,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<(ClipEntry, SnippetRecord), Error> {
        self.inner.add_managed_snippet(name, content, mime).await
    }

    /// Removes a managed snippet file. Returns false if not found or not
    /// removable.
    ///
    /// # Errors
    pub async fn remove_snippet(&self, id: u64) -> Result<bool, Error> {
        self.inner.remove_snippet(id).await
    }

    /// Subscribes to snippet change events.
    #[must_use]
    pub fn subscribe(&self) -> SnippetWatcherEventReceiver { self.inner.subscribe() }
}

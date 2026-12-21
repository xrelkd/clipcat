use async_trait::async_trait;
use clipcat_base::ClipboardContent;
use clipcat_clipboard::{ClipboardLoad, ClipboardStore, ClipboardSubscribe, LocalClipboard};
use snafu::ResultExt;
use tokio::task;

use crate::platform_clipboard::{ClipboardKind, Error, Result, Subscriber, error, traits};

#[derive(Clone, Debug, Default)]
pub struct Clipboard(LocalClipboard);

impl Clipboard {
    #[must_use]
    pub fn new() -> Self { Self::default() }
}

#[async_trait]
impl traits::PlatformClipboard for Clipboard {
    #[inline]
    async fn load(
        &self,
        _kind: ClipboardKind,
        mime: Option<mime::Mime>,
    ) -> Result<ClipboardContent> {
        let clipboard = self.0.clone();
        task::spawn_blocking(move || match clipboard.load(mime) {
            Ok(data) => Ok(data),
            Err(clipcat_clipboard::Error::Empty) => Err(Error::EmptyClipboard),
            Err(source) => Err(Error::LoadDataFromClipboard { source }),
        })
        .await
        .context(error::SpawnBlockingTaskSnafu)?
    }

    #[inline]
    async fn store(&self, _kind: ClipboardKind, data: ClipboardContent) -> Result<()> {
        let clipboard = self.0.clone();

        task::spawn_blocking(move || clipboard.store(data))
            .await
            .context(error::SpawnBlockingTaskSnafu)?
            .context(error::StoreDataToClipboardSnafu)
    }

    #[inline]
    async fn clear(&self, _kind: ClipboardKind) -> Result<()> {
        let clipboard = self.0.clone();

        task::spawn_blocking(move || clipboard.clear())
            .await
            .context(error::SpawnBlockingTaskSnafu)?
            .context(error::ClearClipboardSnafu)
    }

    #[inline]
    fn subscribe(&self) -> Result<Subscriber> {
        self.0
            .subscribe()
            .map(|sub| Subscriber::from([sub]))
            .context(error::SubscribeClipboardSnafu)
    }

    #[inline]
    async fn list_mime_types(&self, _kind: ClipboardKind) -> Result<Vec<String>> { Ok(Vec::new()) }

    #[inline]
    fn supported_clipboard_kinds(&self) -> Vec<ClipboardKind> { vec![ClipboardKind::Clipboard] }
}

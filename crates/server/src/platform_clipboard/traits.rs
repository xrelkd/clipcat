use async_trait::async_trait;
use clipcat_base::{ClipboardContent, ClipboardKind};

use crate::platform_clipboard::{Subscriber, error::Result};

#[async_trait]
pub trait PlatformClipboard: Sync + Send {
    async fn load(&self, kind: ClipboardKind, mime: Option<mime::Mime>)
    -> Result<ClipboardContent>;

    async fn store(&self, kind: ClipboardKind, data: ClipboardContent) -> Result<()>;

    async fn clear(&self, kind: ClipboardKind) -> Result<()>;

    /// Lists MIME types currently available for the clipboard selection.
    async fn list_mime_types(&self, kind: ClipboardKind) -> Result<Vec<String>>;

    /// # Errors
    fn subscribe(&self) -> Result<Subscriber>;

    fn supported_clipboard_kinds(&self) -> Vec<ClipboardKind>;
}

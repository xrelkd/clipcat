use std::sync::Arc;

use clipcat_base::{ClipFilter, ClipboardContent, ClipboardKind};
use clipcat_clipboard::{Clipboard, ClipboardLoad};

use crate::error::Error;

/// # Errors
pub fn paste(kind: ClipboardKind) -> Result<Vec<u8>, Error> {
    let clipboard = Clipboard::new(kind, Arc::new(ClipFilter::default()), Vec::new())?;
    let content = clipboard.load(None)?;
    match content {
        ClipboardContent::Plaintext(text) => Ok(text.into_bytes()),
        ClipboardContent::Image { bytes, .. } => Ok(bytes.to_vec()),
    }
}

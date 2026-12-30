use std::sync::Arc;

use clipcat_base::{ClipFilter, ClipboardContent, ClipboardKind};
use clipcat_clipboard::{Clipboard, ClipboardLoad};

use crate::{backend::PasteOutput, error::Error};

/// # Errors
pub fn paste(kind: ClipboardKind) -> Result<PasteOutput, Error> {
    let clipboard = Clipboard::new(kind, Arc::new(ClipFilter::default()), Vec::new())?;
    let content = clipboard.load(None)?;
    let mime = content.mime();
    let data = match content {
        ClipboardContent::Plaintext(text) => text.into_bytes(),
        ClipboardContent::Image { bytes, .. } => bytes.to_vec(),
    };
    Ok(PasteOutput { data, mime })
}

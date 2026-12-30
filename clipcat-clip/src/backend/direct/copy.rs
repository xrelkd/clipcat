use std::sync::Arc;

use clipcat_base::{ClipFilter, ClipboardContent, ClipboardKind};
use clipcat_clipboard::{Clipboard, ClipboardStoreBlocking};

use crate::{config::DirectCopyMode, error::Error};

/// # Errors
pub fn copy(
    kind: ClipboardKind,
    data: &[u8],
    mime: &mime::Mime,
    mode: DirectCopyMode,
) -> Result<(), Error> {
    let content = build_content(data, mime)?;
    match mode {
        DirectCopyMode::Foreground => copy_foreground(kind, content),
        DirectCopyMode::Background => copy_background(kind, content),
    }
}

fn build_content(data: &[u8], mime: &mime::Mime) -> Result<ClipboardContent, Error> {
    if mime.type_() == mime::TEXT {
        let text = simdutf8::compat::from_utf8(data)
            .map_err(|source| Error::EncodeUtf8 { source })?
            .to_owned();
        return Ok(ClipboardContent::Plaintext(text));
    }

    Ok(ClipboardContent::Image {
        width: 0,
        height: 0,
        bytes: bytes::Bytes::copy_from_slice(data),
        mime: mime.clone(),
    })
}

fn copy_foreground(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    let clipboard = Clipboard::new(kind, Arc::new(ClipFilter::default()), Vec::new())?;
    clipboard.store_blocking(content)?;
    Ok(())
}

#[cfg(unix)]
fn copy_background(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    super::handoff::spawn_detached_with_ready(move |notifier| {
        let clipboard = Clipboard::new(kind, Arc::new(ClipFilter::default()), Vec::new())?;
        clipboard.store_blocking_with_ready(content, Box::new(move || notifier.notify_ready()))?;
        Ok(())
    })
}

#[cfg(not(unix))]
fn copy_background(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    copy_foreground(kind, content)
}

#[cfg(test)]
mod tests {
    use clipcat_base::ClipboardContent;

    use super::build_content;

    #[test]
    fn build_content_text_returns_plaintext() {
        let content = build_content(b"hello", &mime::TEXT_PLAIN_UTF_8).unwrap();
        match content {
            ClipboardContent::Plaintext(text) => assert_eq!(text, "hello"),
            ClipboardContent::Image { .. } => panic!("expected plaintext content"),
        }
    }

    #[test]
    fn build_content_binary_returns_image() {
        let mime = mime::IMAGE_PNG;
        let content = build_content(&[1_u8, 2, 3], &mime).unwrap();
        match content {
            ClipboardContent::Plaintext(_) => panic!("expected image content"),
            ClipboardContent::Image { bytes, mime: got, .. } => {
                assert_eq!(got, mime::IMAGE_PNG);
                assert_eq!(bytes.as_ref(), &[1_u8, 2, 3]);
            }
        }
    }
}

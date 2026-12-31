mod error;

use std::io::Read;

use bytes::Bytes;
use clipcat_base::ClipboardContent;
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType, Options as CopyOptions, ServeRequests, Source},
    paste::{self, ClipboardType, Error as PasteError, Seat},
};

pub use self::error::Error;
use crate::{ClipboardKind, uri_list};

/// Loads clipboard content from the Wayland backend.
///
/// # Errors
///
/// Returns an [`Error`] when the requested clipboard kind or content type is
/// unsupported, or when reading from the Wayland clipboard fails.
pub fn load(kind: ClipboardKind, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
    match mime {
        None => {
            load(kind, Some(mime::TEXT_PLAIN_UTF_8)).or_else(|_| load(kind, Some(mime::IMAGE_PNG)))
        }
        Some(mime) if mime.type_() == mime::TEXT => {
            let text = read_text(kind)?;
            Ok(uri_list::resolve_text_content(&mime, &text))
        }
        Some(mime) if mime.type_() == mime::IMAGE => {
            let (width, height, bytes) = read_image(kind)?;
            Ok(ClipboardContent::Image { width, height, bytes, mime: mime::IMAGE_PNG })
        }
        Some(_) => Err(Error::Read { source: PasteError::NoMimeType }),
    }
}

/// Stores clipboard content in the Wayland backend.
///
/// # Errors
///
/// Returns an [`Error`] when the requested clipboard kind is unsupported or
/// when writing to the Wayland clipboard fails.
pub fn store(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    do_store(kind, content, false)
}

/// Stores clipboard content in the Wayland backend, invokes `on_ready` before
/// entering the blocking serve loop, then blocks until selection ownership is
/// lost or serving ends.
///
/// # Errors
///
/// Returns an [`Error`] when the requested clipboard kind is unsupported or
/// when writing to the Wayland clipboard fails.
pub fn store_blocking_with_ready<F>(
    kind: ClipboardKind,
    content: ClipboardContent,
    on_ready: F,
) -> Result<(), Error>
where
    F: FnOnce(),
{
    let (opts, _clipboard) = build_copy_options(kind, true)?;
    on_ready();

    let result = match content {
        ClipboardContent::Plaintext(text) => {
            opts.copy(Source::Bytes(text.into_bytes().into()), MimeType::Text)
        }
        ClipboardContent::Image { bytes, mime, .. } => opts.copy_multi(vec![MimeSource {
            source: Source::Bytes(bytes.to_vec().into_boxed_slice()),
            mime_type: MimeType::Specific(mime.essence_str().to_owned()),
        }]),
    };
    result.map_err(|source| Error::Write { source })
}

/// Clears clipboard content from the Wayland backend.
///
/// # Errors
///
/// Returns an [`Error`] when the requested clipboard kind is unsupported or
/// when clearing the Wayland clipboard fails.
pub fn clear(kind: ClipboardKind) -> Result<(), Error> {
    let clipboard = match kind {
        ClipboardKind::Clipboard => copy::ClipboardType::Regular,
        ClipboardKind::Primary => copy::ClipboardType::Primary,
        ClipboardKind::Secondary => {
            return Err(Error::ClipboardKindNotSupported { kind });
        }
    };
    copy::clear(clipboard, copy::Seat::All).map_err(|source| Error::Clear { source })
}

/// Lists available MIME types currently offered by the Wayland clipboard.
///
/// # Errors
///
/// Returns an [`Error`] when the requested clipboard kind is unsupported or
/// when querying the Wayland clipboard fails.
pub fn list_mime_types(kind: ClipboardKind) -> Result<Vec<String>, Error> {
    let clipboard_type = clipboard_type(kind)?;
    match paste::get_mime_types(clipboard_type, Seat::Unspecified) {
        Ok(types) => Ok(types.into_iter().collect()),
        Err(PasteError::NoSeats | PasteError::ClipboardEmpty | PasteError::NoMimeType) => {
            Ok(Vec::new())
        }
        Err(source) => Err(Error::Read { source }),
    }
}

fn build_copy_options(
    kind: ClipboardKind,
    foreground: bool,
) -> Result<(CopyOptions, copy::ClipboardType), Error> {
    let clipboard = match kind {
        ClipboardKind::Clipboard => copy::ClipboardType::Regular,
        ClipboardKind::Primary => copy::ClipboardType::Primary,
        ClipboardKind::Secondary => {
            return Err(Error::ClipboardKindNotSupported { kind });
        }
    };

    let mut opts = CopyOptions::new();
    let _ =
        opts.clipboard(clipboard).serve_requests(ServeRequests::Unlimited).foreground(foreground);
    Ok((opts, clipboard))
}

fn do_store(kind: ClipboardKind, content: ClipboardContent, foreground: bool) -> Result<(), Error> {
    let (opts, _clipboard) = build_copy_options(kind, foreground)?;

    let result = match content {
        ClipboardContent::Plaintext(text) => {
            opts.copy(Source::Bytes(text.into_bytes().into()), MimeType::Text)
        }
        ClipboardContent::Image { bytes, mime, .. } => opts.copy_multi(vec![MimeSource {
            source: Source::Bytes(bytes.to_vec().into_boxed_slice()),
            mime_type: MimeType::Specific(mime.essence_str().to_owned()),
        }]),
    };
    result.map_err(|source| Error::Write { source })
}

fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut message = err.to_string();
    let mut source = err.source();
    while let Some(current) = source {
        message.push_str(": ");
        message.push_str(&current.to_string());
        source = current.source();
    }
    message
}

fn clipboard_type(kind: ClipboardKind) -> Result<ClipboardType, Error> {
    match kind {
        ClipboardKind::Clipboard => Ok(ClipboardType::Regular),
        ClipboardKind::Primary => match wl_clipboard_rs::utils::is_primary_selection_supported() {
            Ok(true) => Ok(ClipboardType::Primary),
            Ok(false) => Err(Error::ClipboardKindNotSupported { kind: ClipboardKind::Primary }),
            Err(err) => Err(Error::PrimarySelectionSupport { message: format_error_chain(&err) }),
        },
        ClipboardKind::Secondary => Err(Error::ClipboardKindNotSupported { kind }),
    }
}

fn read_text(kind: ClipboardKind) -> Result<String, Error> {
    let clipboard_type = clipboard_type(kind)?;
    match paste::get_contents(clipboard_type, Seat::Unspecified, paste::MimeType::Text) {
        Ok((mut pipe, _mime)) => {
            let mut text = String::new();
            let _n = pipe.read_to_string(&mut text).map_err(|source| Error::ReadData { source })?;
            Ok(text)
        }
        Err(source) => Err(Error::Read { source }),
    }
}

fn read_image(kind: ClipboardKind) -> Result<(usize, usize, Bytes), Error> {
    let clipboard_type = clipboard_type(kind)?;
    match paste::get_contents(
        clipboard_type,
        Seat::Unspecified,
        paste::MimeType::Specific("image/png"),
    ) {
        Ok((mut pipe, _mime)) => {
            let mut bytes = Vec::new();
            let _n = pipe.read_to_end(&mut bytes).map_err(|source| Error::ReadData { source })?;
            // PNG size decode is not required by the trait; width/height are
            // not carried in bytes. Store as 0/0 and preserve bytes; callers
            // compare/store bytes.
            Ok((0, 0, Bytes::from(bytes)))
        }
        Err(source) => Err(Error::Read { source }),
    }
}

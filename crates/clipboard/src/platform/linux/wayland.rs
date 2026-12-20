use std::io::Read;

use bytes::Bytes;
use clipcat_base::ClipboardContent;
use snafu::Snafu;
use wl_clipboard_rs::{
    copy::{self, MimeSource, MimeType, Options as CopyOptions, ServeRequests, Source},
    paste::{self, ClipboardType, Error as PasteError, Seat},
};

use crate::ClipboardKind;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not read Wayland clipboard, error: {source}"))]
    Read { source: PasteError },

    #[snafu(display("Could not read Wayland clipboard data, error: {source}"))]
    ReadData { source: std::io::Error },

    #[snafu(display("Could not write Wayland clipboard, error: {source}"))]
    Write { source: copy::Error },

    #[snafu(display("Could not clear Wayland clipboard, error: {source}"))]
    Clear { source: copy::Error },

    #[snafu(display("Clipboard kind `{kind}` is not supported"))]
    ClipboardKindNotSupported { kind: ClipboardKind },
}

fn clipboard_type(kind: ClipboardKind) -> Result<ClipboardType, Error> {
    match kind {
        ClipboardKind::Clipboard => Ok(ClipboardType::Regular),
        ClipboardKind::Primary => match wl_clipboard_rs::utils::is_primary_selection_supported() {
            Ok(true) => Ok(ClipboardType::Primary),
            Ok(false) | Err(_) => {
                Err(Error::ClipboardKindNotSupported { kind: ClipboardKind::Primary })
            }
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

pub fn load(kind: ClipboardKind, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
    match mime {
        None => {
            load(kind, Some(mime::TEXT_PLAIN_UTF_8)).or_else(|_| load(kind, Some(mime::IMAGE_PNG)))
        }
        Some(mime) if mime.type_() == mime::TEXT => {
            read_text(kind).map(ClipboardContent::Plaintext)
        }
        Some(mime) if mime.type_() == mime::IMAGE => {
            let (width, height, bytes) = read_image(kind)?;
            Ok(ClipboardContent::Image { width, height, bytes })
        }
        Some(_) => Err(Error::Read { source: PasteError::NoMimeType }),
    }
}

pub fn store(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    let clipboard = match kind {
        ClipboardKind::Clipboard => copy::ClipboardType::Regular,
        ClipboardKind::Primary => copy::ClipboardType::Primary,
        ClipboardKind::Secondary => {
            return Err(Error::ClipboardKindNotSupported { kind });
        }
    };

    let mut opts = CopyOptions::new();
    let _ = opts.clipboard(clipboard).serve_requests(ServeRequests::Unlimited).foreground(false);

    let result = match content {
        ClipboardContent::Plaintext(text) => {
            opts.copy(Source::Bytes(text.into_bytes().into()), MimeType::Text)
        }
        ClipboardContent::Image { bytes, .. } => opts.copy_multi(vec![MimeSource {
            source: Source::Bytes(bytes.to_vec().into_boxed_slice()),
            mime_type: MimeType::Specific("image/png".to_owned()),
        }]),
    };
    result.map_err(|source| Error::Write { source })
}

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

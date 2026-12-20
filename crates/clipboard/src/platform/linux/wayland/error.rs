use snafu::Snafu;
use wl_clipboard_rs::{copy, paste};

use crate::ClipboardKind;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not read Wayland clipboard, error: {source}"))]
    Read { source: paste::Error },

    #[snafu(display("Could not read Wayland clipboard data, error: {source}"))]
    ReadData { source: std::io::Error },

    #[snafu(display("Could not write Wayland clipboard, error: {source}"))]
    Write { source: copy::Error },

    #[snafu(display("Could not clear Wayland clipboard, error: {source}"))]
    Clear { source: copy::Error },

    #[snafu(display("Clipboard kind `{kind}` is not supported"))]
    ClipboardKindNotSupported { kind: ClipboardKind },
}

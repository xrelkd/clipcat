use snafu::Snafu;
use wl_clipboard_rs::{copy, paste};

use crate::ClipboardKind;

/// Errors reported by the Wayland clipboard backend.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// Reading clipboard content from the Wayland backend failed.
    #[snafu(display("Could not read Wayland clipboard, error: {source}"))]
    Read {
        /// The underlying Wayland paste error.
        source: paste::Error,
    },

    /// Reading clipboard bytes from the Wayland data pipe failed.
    #[snafu(display("Could not read Wayland clipboard data, error: {source}"))]
    ReadData {
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// Writing clipboard content to the Wayland backend failed.
    #[snafu(display("Could not write Wayland clipboard, error: {source}"))]
    Write {
        /// The underlying Wayland copy error.
        source: copy::Error,
    },

    /// Clearing the Wayland clipboard failed.
    #[snafu(display("Could not clear Wayland clipboard, error: {source}"))]
    Clear {
        /// The underlying Wayland copy error.
        source: copy::Error,
    },

    /// The requested clipboard kind is not supported by the Wayland backend.
    #[snafu(display("Clipboard kind `{kind}` is not supported"))]
    ClipboardKindNotSupported {
        /// The unsupported clipboard kind.
        kind: ClipboardKind,
    },
}

use snafu::Snafu;
use wl_clipboard_rs::{copy, paste};

use crate::ClipboardKind;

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

/// Errors reported by the Wayland clipboard backend.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// Reading clipboard content from the Wayland backend failed.
    #[snafu(display("Could not read Wayland clipboard, error: {}", format_error_chain(source)))]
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
    #[snafu(display("Could not write Wayland clipboard, error: {}", format_error_chain(source)))]
    Write {
        /// The underlying Wayland copy error.
        source: copy::Error,
    },

    /// Clearing the Wayland clipboard failed.
    #[snafu(display("Could not clear Wayland clipboard, error: {}", format_error_chain(source)))]
    Clear {
        /// The underlying Wayland copy error.
        source: copy::Error,
    },

    /// Checking primary selection support on the Wayland backend failed.
    #[snafu(display("Could not check Wayland primary selection support, error: {message}"))]
    PrimarySelectionSupport {
        /// The underlying error message.
        message: String,
    },

    /// The requested clipboard kind is not supported by the Wayland backend.
    #[snafu(display("Clipboard kind `{kind}` is not supported"))]
    ClipboardKindNotSupported {
        /// The unsupported clipboard kind.
        kind: ClipboardKind,
    },
}

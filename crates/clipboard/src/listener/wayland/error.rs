use clipcat_base::ClipboardKind;
use snafu::Snafu;

/// Errors reported by the Wayland clipboard listener.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The requested clipboard kind is not supported by the Wayland listener.
    #[snafu(display("Clipboard kind `{kind}` is not supported"))]
    ClipboardKindNotSupported {
        /// The unsupported clipboard kind.
        kind: ClipboardKind,
    },

    /// The Wayland clipboard watcher failed to initialize or observe changes.
    #[snafu(display("Wayland watcher error: {message}"))]
    WaylandWatcher {
        /// The watcher error message.
        message: String,
    },
}

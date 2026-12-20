use snafu::Snafu;

/// Errors reported by the X11 clipboard backend.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// Connecting to the X11 server failed.
    #[snafu(display("Could not connect to X11 server, error: {source}"))]
    Connect {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectError,
    },

    /// Generating an X11 resource identifier failed.
    #[snafu(display("Could not generate X11 identifier, error: {source}"))]
    GenerateId {
        /// The underlying X11 identifier error.
        source: x11rb::errors::ReplyOrIdError,
    },

    /// An X11 protocol request failed.
    #[snafu(display("X11 connection error: {source}"))]
    Connection {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
    },

    /// An X11 reply could not be read or indicated failure.
    #[snafu(display("X11 reply error: {source}"))]
    Reply {
        /// The underlying X11 reply error.
        source: x11rb::errors::ReplyError,
    },

    /// No clipboard content was available for the requested selection or
    /// target.
    #[snafu(display("Clipboard content is not available"))]
    ContentNotAvailable,

    /// The requested clipboard content type is not supported by this backend.
    #[snafu(display("Clipboard content is not supported"))]
    UnsupportedContent,

    /// Creating the hidden X11 helper window failed.
    #[snafu(display("Could not create X11 window, error: {source}"))]
    CreateWindow {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
    },
}

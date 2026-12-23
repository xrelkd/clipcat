use snafu::Snafu;

pub type Result<T> = std::result::Result<T, Error>;

/// Errors produced by tray mode.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The system tray could not be spawned.
    #[snafu(display("Could not spawn system tray, error: {message}"))]
    SpawnTray {
        /// Human-readable error message.
        message: String,
    },

    /// Clipboard subscription failed.
    #[snafu(display("Clipboard subscription error: {message}"))]
    SubscribeClips {
        /// Human-readable error message.
        message: String,
    },

    /// Daemon gRPC client operation failed.
    #[snafu(display("{source}"))]
    Client {
        /// Underlying client error.
        source: crate::daemon::client::Error,
    },

    /// Daemon process monitoring/management failed.
    #[snafu(display("{source}"))]
    Monitor {
        /// Underlying monitor error.
        source: crate::daemon::monitor::Error,
    },
}

impl From<crate::daemon::client::Error> for Error {
    fn from(source: crate::daemon::client::Error) -> Self { Self::Client { source } }
}

impl From<crate::daemon::monitor::Error> for Error {
    fn from(source: crate::daemon::monitor::Error) -> Self { Self::Monitor { source } }
}

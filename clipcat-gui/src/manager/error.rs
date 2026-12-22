use snafu::Snafu;

pub type Result<T> = std::result::Result<T, Error>;

/// Errors produced by manager mode.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The native manager UI could not be created.
    #[snafu(display("Could not build UI, error: {message}"))]
    BuildUi {
        /// Human-readable error message.
        message: String,
    },

    /// The manager control socket failed.
    #[snafu(display("{source}"))]
    Control {
        /// Underlying control-socket error.
        source: crate::manager::control::Error,
    },
}

impl From<crate::manager::control::Error> for Error {
    fn from(source: crate::manager::control::Error) -> Self { Self::Control { source } }
}

use snafu::Snafu;

/// Errors produced by the GUI's gRPC clipboard client.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// Connecting to `clipcatd` failed.
    #[snafu(display("Could not connect to clipcatd, error: {source}"))]
    Connect {
        /// Underlying gRPC client error.
        source: clipcat_client::Error,
    },

    /// A `clipcatd` gRPC operation failed.
    #[snafu(display("Could not {operation} via clipcatd, error: {message}"))]
    Rpc {
        /// Operation name.
        operation: &'static str,
        /// Underlying error message.
        message: String,
    },

    /// The local clipboard client worker is unavailable.
    #[snafu(display("Clipboard client worker is not available"))]
    WorkerUnavailable,
}

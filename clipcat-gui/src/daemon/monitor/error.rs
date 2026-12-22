use std::path::PathBuf;

use snafu::Snafu;

pub type Result<T> = std::result::Result<T, Error>;

/// Errors produced by `clipcatd` process monitoring/management.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// Spawning the `clipcatd` daemon process failed.
    #[snafu(display("Could not spawn clipcatd program `{}`, error: {source}", program.display()))]
    SpawnDaemonProgram {
        /// Program path/name.
        program: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Waiting for the spawned `clipcatd` process failed.
    #[snafu(display("Could not wait for clipcatd process, error: {source}"))]
    WaitDaemonProcess {
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// The spawned `clipcatd` did not become ready in time.
    #[snafu(display("Timed out waiting for clipcatd to become ready at `{endpoint}`"))]
    WaitDaemonReadyTimeout {
        /// Daemon endpoint.
        endpoint: http::Uri,
    },

    /// The spawned `clipcatd` process exited before becoming ready.
    #[snafu(display("clipcatd exited before becoming ready (status: {status})"))]
    SpawnedDaemonExited {
        /// Process exit status.
        status: String,
    },
}

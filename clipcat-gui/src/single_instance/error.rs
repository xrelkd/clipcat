use std::path::PathBuf;

use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum Error {
    #[snafu(display("Could not determine runtime directory for singleton lock"))]
    RuntimeDirectoryUnavailable,

    #[snafu(display("Could not create lock directory {}: {source}", path.display()))]
    CreateLockDirectory { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not open lock file {}: {source}", path.display()))]
    OpenLockFile { path: PathBuf, source: std::io::Error },

    #[snafu(display("Another clipcat-gui {name} instance is already running for this user"))]
    AlreadyRunning { name: String },
}

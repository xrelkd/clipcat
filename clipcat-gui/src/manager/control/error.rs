use std::path::PathBuf;

use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum Error {
    #[snafu(display("Could not create control socket directory {}: {source}", path.display()))]
    CreateSocketDirectory { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not bind manager control socket {}: {source}", path.display()))]
    BindSocket { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not connect to manager control socket {}: {source}", path.display()))]
    ConnectSocket { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not send manager control command: {source}"))]
    SendCommand { source: std::io::Error },

    #[snafu(display("Could not read manager control response: {source}"))]
    ReadResponse { source: std::io::Error },

    #[snafu(display("Manager control command was rejected: {message}"))]
    Rejected { message: String },
}

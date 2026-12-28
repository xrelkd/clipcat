use snafu::Snafu;

use crate::finder::FinderError;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not create tokio runtime, error: {source}"))]
    InitializeTokioRuntime { source: std::io::Error },

    #[snafu(display("Could not write to stdout, error: {source}"))]
    WriteStdout { source: std::io::Error },

    #[snafu(display("Could not read configuration file {}, error: {source}", filename.display()))]
    ReadConfigFile { filename: std::path::PathBuf, source: std::io::Error },

    #[snafu(display("Could not serialize configuration, error: {source}"))]
    SerializeConfig { source: toml::ser::Error },

    #[snafu(display("Could not initialize configuration file {}, error: {source}", filename.display()))]
    InitConfig { filename: std::path::PathBuf, source: std::io::Error },

    #[snafu(display("Configuration file {} already exists (use --force to overwrite)", filename.display()))]
    ConfigFileExists { filename: std::path::PathBuf },

    #[snafu(display("Configuration file {} has {errors} validation error(s)", filename.display()))]
    ConfigValidation { filename: std::path::PathBuf, errors: usize },

    #[snafu(display("{source}"))]
    Config { source: crate::config::Error },

    #[snafu(display("Could not call external editor, error: {source}"))]
    CallEditor { source: clipcat_external_editor::Error },

    #[snafu(display("Could not call gRPC client, error: {source}"))]
    Client { source: Box<clipcat_client::Error> },

    #[snafu(display("{source}"))]
    Finder { source: FinderError },

    #[snafu(display("Could not run after-insert command `{program}`, error: {source}"))]
    RunAfterInsertCommand { program: String, source: std::io::Error },

    #[snafu(display("After-insert command `{program}` exited with {status}"))]
    AfterInsertCommandFailed { program: String, status: std::process::ExitStatus },

    #[snafu(display("Error occurs while interacting with server, error: {error}"))]
    Operation { error: String },
}

impl From<clipcat_external_editor::Error> for Error {
    fn from(source: clipcat_external_editor::Error) -> Self { Self::CallEditor { source } }
}

impl From<clipcat_client::Error> for Error {
    fn from(source: clipcat_client::Error) -> Self { Self::Client { source: Box::new(source) } }
}

impl From<clipcat_client::error::GetClipError> for Error {
    fn from(err: clipcat_client::error::GetClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<clipcat_client::error::UpdateClipError> for Error {
    fn from(err: clipcat_client::error::UpdateClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<clipcat_client::error::ListClipError> for Error {
    fn from(err: clipcat_client::error::ListClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<clipcat_client::error::RemoveClipError> for Error {
    fn from(err: clipcat_client::error::RemoveClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<clipcat_client::error::BatchRemoveClipError> for Error {
    fn from(err: clipcat_client::error::BatchRemoveClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<clipcat_client::error::MarkClipError> for Error {
    fn from(err: clipcat_client::error::MarkClipError) -> Self {
        Self::Operation { error: err.to_string() }
    }
}

impl From<FinderError> for Error {
    fn from(err: FinderError) -> Self { Self::Finder { source: err } }
}

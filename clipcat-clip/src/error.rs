use std::path::PathBuf;

use snafu::Snafu;

use crate::config;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not load config, error: {source}"))]
    LoadConfig { source: config::Error },

    #[snafu(display("Configuration file `{}` has {errors} validation error(s)", file_path.display()))]
    ConfigValidation { file_path: PathBuf, errors: usize },

    #[snafu(display("Configuration file `{}` already exists (use --force to overwrite)", file_path.display()))]
    ConfigFileExists { file_path: PathBuf },

    #[snafu(display("Could not serialize configuration, error: {source}"))]
    SerializeConfig { source: toml::ser::Error },

    #[snafu(display("Could not parse gRPC endpoint `{value}`, error: {source}"))]
    ParseEndpoint { value: String, source: http::uri::InvalidUri },

    #[snafu(display("Could not connect to daemon at `{endpoint}`, error: {source}"))]
    ConnectDaemon { endpoint: http::Uri, source: Box<clipcat_client::Error> },

    #[snafu(display("Daemon request timed out after {timeout_ms}ms ({operation})"))]
    DaemonTimeout { operation: String, timeout_ms: u64 },

    #[snafu(display("Clipboard daemon is unavailable: {reason}"))]
    DaemonUnavailable { reason: String },

    #[snafu(display("Direct clipboard backend is unavailable: {reason}"))]
    DirectUnavailable { reason: String },

    #[snafu(display("Direct clipboard operation failed: {message}"))]
    DirectOperation { message: String },

    #[snafu(display("Could not read from stdin, error: {source}"))]
    ReadStdin { source: std::io::Error },

    #[snafu(display("Could not read file `{}`, error: {source}", file_path.display()))]
    ReadFile { file_path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not write to stdout, error: {source}"))]
    WriteStdout { source: std::io::Error },

    #[snafu(display("Could not write file `{}`, error: {source}", file_path.display()))]
    WriteFile { file_path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not parse MIME type `{value}`, error: {source}"))]
    ParseMime { value: String, source: mime::FromStrError },

    #[snafu(display("{source}"))]
    Client { source: Box<clipcat_client::Error> },

    #[snafu(display("Daemon operation `{operation}` failed: {message}"))]
    ClientOperation { operation: String, message: String },

    #[snafu(display("Could not encode clipboard entry, error: {source}"))]
    EncodeClipEntry { source: clipcat_base::ClipEntryError },

    #[snafu(display("{source}"))]
    Clipboard { source: clipcat_clipboard::Error },

    #[snafu(display("Could not initialize tokio runtime, error: {source}"))]
    InitializeTokioRuntime { source: std::io::Error },

    #[snafu(display("Could not encode bytes as UTF-8, error: {source}"))]
    EncodeUtf8 { source: simdutf8::compat::Utf8Error },
}

impl Error {
    #[must_use]
    pub const fn error_code(&self) -> &'static str {
        match self {
            Self::LoadConfig { .. } => "clipcat_clip.config.load",
            Self::ConfigValidation { .. } => "clipcat_clip.config.validation",
            Self::ConfigFileExists { .. } => "clipcat_clip.config.exists",
            Self::SerializeConfig { .. } => "clipcat_clip.config.serialize",
            Self::ParseEndpoint { .. } => "clipcat_clip.endpoint.invalid",
            Self::ConnectDaemon { .. } => "clipcat_clip.daemon.connect",
            Self::DaemonTimeout { .. } => "clipcat_clip.daemon.timeout",
            Self::DaemonUnavailable { .. } => "clipcat_clip.daemon.unavailable",
            Self::DirectUnavailable { .. } => "clipcat_clip.direct.unavailable",
            Self::DirectOperation { .. } => "clipcat_clip.direct.operation",
            Self::ReadStdin { .. } => "clipcat_clip.io.read_stdin",
            Self::ReadFile { .. } => "clipcat_clip.io.read_file",
            Self::WriteStdout { .. } => "clipcat_clip.io.write_stdout",
            Self::WriteFile { .. } => "clipcat_clip.io.write_file",
            Self::ParseMime { .. } => "clipcat_clip.mime.invalid",
            Self::Client { .. } | Self::ClientOperation { .. } => "clipcat_clip.daemon.request",
            Self::EncodeClipEntry { .. } => "clipcat_clip.daemon.encode",
            Self::Clipboard { .. } => "clipcat_clip.direct.error",
            Self::InitializeTokioRuntime { .. } => "clipcat_clip.runtime.init",
            Self::EncodeUtf8 { .. } => "clipcat_clip.encoding.utf8",
        }
    }
}

impl From<config::Error> for Error {
    fn from(source: config::Error) -> Self { Self::LoadConfig { source } }
}

impl From<clipcat_client::Error> for Error {
    fn from(source: clipcat_client::Error) -> Self { Self::Client { source: Box::new(source) } }
}

impl From<clipcat_clipboard::Error> for Error {
    fn from(source: clipcat_clipboard::Error) -> Self { Self::Clipboard { source } }
}

use snafu::Snafu;

use crate::{config, pid_file};

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not initialize tokio runtime, error: {source}"))]
    InitializeTokioRuntime { source: tokio::io::Error },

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
    Application { source: Box<clipcat_server::Error> },

    #[snafu(display("{source}"))]
    Config { source: config::Error },

    #[snafu(display("{source}"))]
    PidFile { source: pid_file::Error },

    #[snafu(display("Failed to daemonize, error: {source}"))]
    Daemonize { source: daemonize::Error },

    #[snafu(display("Failed to send signal `{signal}` to PID `{pid}`"))]
    SendSignal { pid: libc::pid_t, signal: libc::c_int },

    #[snafu(display("Previous instance (PID: {pid}) did not exit during replacement"))]
    ReplaceTimeout { pid: libc::pid_t },
}

impl From<daemonize::Error> for Error {
    fn from(source: daemonize::Error) -> Self { Self::Daemonize { source } }
}

impl From<clipcat_server::Error> for Error {
    fn from(source: clipcat_server::Error) -> Self {
        Self::Application { source: Box::new(source) }
    }
}

impl From<config::Error> for Error {
    fn from(source: config::Error) -> Self { Self::Config { source } }
}

impl From<pid_file::Error> for Error {
    fn from(source: pid_file::Error) -> Self { Self::PidFile { source } }
}

pub trait CommandError {
    fn exit_code(&self) -> exitcode::ExitCode;
}

impl CommandError for Error {
    fn exit_code(&self) -> exitcode::ExitCode {
        match self {
            Self::Application { .. } | Self::SerializeConfig { .. } => exitcode::SOFTWARE,
            Self::Config { .. } | Self::ConfigValidation { .. } => exitcode::CONFIG,
            Self::InitializeTokioRuntime { .. }
            | Self::WriteStdout { .. }
            | Self::ReadConfigFile { .. }
            | Self::InitConfig { .. }
            | Self::ConfigFileExists { .. }
            | Self::Daemonize { .. }
            | Self::SendSignal { .. }
            | Self::ReplaceTimeout { .. }
            | Self::PidFile { .. } => exitcode::IOERR,
        }
    }
}

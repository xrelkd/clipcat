use std::path::PathBuf;

use snafu::Snafu;

use crate::{config, daemon, manager, tray};

/// Top-level application errors for `clipcat-gui`.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The Tokio runtime could not be initialized.
    #[snafu(display("Could not initialize tokio runtime, error: {source}"))]
    InitializeTokioRuntime {
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Writing to standard output failed.
    #[snafu(display("Could not write to stdout, error: {source}"))]
    WriteStdout {
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Reading a configuration file failed.
    #[snafu(display("Could not read configuration file `{}`, error: {source}", filename.display()))]
    ReadConfigFile {
        /// Configuration file path.
        filename: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Serializing configuration failed.
    #[snafu(display("Could not serialize configuration, error: {source}"))]
    SerializeConfig {
        /// Underlying TOML serialization error.
        source: toml::ser::Error,
    },

    /// Initializing configuration file failed.
    #[snafu(display("Could not initialize configuration file `{}`, error: {source}", filename.display()))]
    InitializeConfig {
        /// Target file path.
        filename: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Configuration file already exists.
    #[snafu(display("Configuration file `{}` already exists (use --force to overwrite)", filename.display()))]
    ConfigFileExists {
        /// Existing file path.
        filename: PathBuf,
    },

    /// Configuration loading failed.
    #[snafu(display("{source}"))]
    Config {
        /// Underlying configuration error.
        source: config::Error,
    },

    /// Configuration validation failed.
    #[snafu(display("Configuration file `{}` has {errors} validation error(s)", filename.display()))]
    ConfigValidation {
        /// Config path.
        filename: PathBuf,
        /// Number of validation errors.
        errors: usize,
    },

    /// Another GUI instance is already running.
    #[snafu(display("{source}"))]
    SingleInstance {
        /// Underlying singleton lock error.
        source: crate::single_instance::Error,
    },

    /// Daemon gRPC client operation failed.
    #[snafu(display("{source}"))]
    DaemonClient {
        /// Underlying client error.
        source: daemon::client::Error,
    },

    /// Daemon process monitoring/management failed.
    #[snafu(display("{source}"))]
    DaemonMonitor {
        /// Underlying monitor error.
        source: daemon::monitor::Error,
    },

    /// Manager window operation failed.
    #[snafu(display("{source}"))]
    Manager {
        /// Underlying manager error.
        source: manager::Error,
    },

    /// Tray mode operation failed.
    #[snafu(display("{source}"))]
    Tray {
        /// Underlying tray error.
        source: tray::Error,
    },

    /// The requested feature is not supported on this platform.
    #[snafu(display("Feature is not supported on this platform: {feature}"))]
    UnsupportedPlatform {
        /// Feature name.
        feature: &'static str,
    },
}

impl From<config::Error> for Error {
    fn from(source: config::Error) -> Self { Self::Config { source } }
}

impl From<crate::single_instance::Error> for Error {
    fn from(source: crate::single_instance::Error) -> Self { Self::SingleInstance { source } }
}

impl From<daemon::client::Error> for Error {
    fn from(source: daemon::client::Error) -> Self { Self::DaemonClient { source } }
}

impl From<daemon::monitor::Error> for Error {
    fn from(source: daemon::monitor::Error) -> Self { Self::DaemonMonitor { source } }
}

impl From<manager::Error> for Error {
    fn from(source: manager::Error) -> Self { Self::Manager { source } }
}

impl From<tray::Error> for Error {
    fn from(source: tray::Error) -> Self { Self::Tray { source } }
}

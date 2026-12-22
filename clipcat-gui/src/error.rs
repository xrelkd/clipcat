use snafu::Snafu;

use crate::config;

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

    /// Initializing configuration file failed.
    #[snafu(display("Could not initialize configuration file {}, error: {source}", filename.display()))]
    InitConfig {
        /// Target file path.
        filename: std::path::PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// Configuration file already exists.
    #[snafu(display("Configuration file {} already exists (use --force to overwrite)", filename.display()))]
    ConfigFileExists {
        /// Existing file path.
        filename: std::path::PathBuf,
    },

    /// The native manager UI could not be created.
    #[snafu(display("Could not build UI, error: {error}"))]
    BuildUi {
        /// Human-readable error message.
        error: String,
    },

    /// Clip listing failed.
    #[snafu(display("Could not list clips, error: {error}"))]
    ListClips {
        /// Human-readable error message.
        error: String,
    },

    /// Clipboard subscription failed.
    #[snafu(display("Could not subscribe clipboard events, error: {error}"))]
    SubscribeClips {
        /// Human-readable error message.
        error: String,
    },

    /// Clip promotion failed.
    #[snafu(display("Could not promote clip, error: {error}"))]
    PromoteClip {
        /// Human-readable error message.
        error: String,
    },

    /// Clip retrieval failed.
    #[snafu(display("Could not get clip, error: {error}"))]
    GetClip {
        /// Human-readable error message.
        error: String,
    },

    /// Clip removal failed.
    #[snafu(display("Could not remove clip, error: {error}"))]
    RemoveClip {
        /// Human-readable error message.
        error: String,
    },

    /// Clip update failed.
    #[snafu(display("Could not update clip, error: {error}"))]
    UpdateClip {
        /// Human-readable error message.
        error: String,
    },

    /// Clipboard client service failed.
    #[snafu(display("Clipboard service error: {error}"))]
    ClipboardService {
        /// Human-readable error message.
        error: String,
    },

    /// Connecting to `clipcatd` failed.
    #[snafu(display("Could not connect to clipcatd, error: {source}"))]
    ConnectDaemon {
        /// Underlying client error.
        source: clipcat_client::Error,
    },

    /// Configuration loading failed.
    #[snafu(display("{source}"))]
    Config {
        /// Underlying configuration error.
        source: config::Error,
    },

    /// Configuration validation failed.
    #[snafu(display("Configuration file {} has {errors} validation error(s)", filename.display()))]
    ConfigValidation {
        /// Config path.
        filename: std::path::PathBuf,
        /// Number of validation errors.
        errors: usize,
    },

    /// Another GUI instance is already running.
    #[snafu(display("{source}"))]
    SingleInstance {
        /// Underlying singleton lock error.
        source: crate::single_instance::Error,
    },

    /// The system tray could not be spawned.
    #[snafu(display("Could not spawn system tray, error: {source}"))]
    SpawnTray {
        /// Underlying ksni error.
        source: ksni::Error,
    },

    /// Spawning the `clipcatd` daemon process failed.
    #[snafu(display("Could not spawn clipcatd program `{}`, error: {source}", program.display()))]
    SpawnDaemonProgram {
        /// Program path/name.
        program: std::path::PathBuf,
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

impl From<config::Error> for Error {
    fn from(source: config::Error) -> Self { Self::Config { source } }
}

impl From<crate::single_instance::Error> for Error {
    fn from(source: crate::single_instance::Error) -> Self { Self::SingleInstance { source } }
}

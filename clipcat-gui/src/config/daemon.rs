use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

/// Whether `clipcat-gui` should auto-start `clipcatd`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum DaemonAutostart {
    /// Never start `clipcatd` automatically.
    Never,

    /// Start `clipcatd` when no daemon is reachable.
    #[default]
    #[serde(alias = "if-needed", alias = "ifneeded")]
    #[value(name = "if-needed", alias = "if_needed", alias = "ifneeded")]
    IfNeeded,
}

impl DaemonAutostart {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::IfNeeded => "if_needed",
        }
    }
}

impl std::fmt::Display for DaemonAutostart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for DaemonAutostart {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "never" => Ok(Self::Never),
            "if_needed" | "if-needed" | "ifneeded" => Ok(Self::IfNeeded),
            other => Err(format!(
                "invalid daemon autostart mode `{other}`, expected one of: never, if_needed (or \
                 if-needed)"
            )),
        }
    }
}

/// Daemon connection settings.
#[serde_as]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct DaemonConfig {
    /// gRPC endpoint of the `clipcatd` daemon.
    #[serde_as(as = "DisplayFromStr")]
    pub endpoint: http::Uri,

    /// Optional access token for authenticating with `clipcatd`.
    pub access_token: Option<String>,

    /// Optional path to a file containing the access token.
    pub access_token_file_path: Option<PathBuf>,

    /// Maximum gRPC message size (in bytes) accepted from the server.
    pub grpc_max_message_size: usize,

    /// Maximum number of characters shown in clip previews.
    pub preview_length: usize,

    /// Auto-start mode for `clipcatd` when no daemon is reachable.
    pub autostart: DaemonAutostart,

    /// Program used to start `clipcatd`.
    pub program: PathBuf,
}

impl DaemonConfig {
    /// Returns the configured access token, if any.
    #[must_use]
    pub fn access_token(&self) -> Option<String> { self.access_token.clone() }
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            endpoint: clipcat_base::config::default_server_endpoint(),
            access_token: None,
            access_token_file_path: None,
            grpc_max_message_size: 16 * 1024 * 1024,
            preview_length: 80,
            autostart: DaemonAutostart::default(),
            program: PathBuf::from(clipcat_base::DAEMON_PROGRAM_NAME),
        }
    }
}

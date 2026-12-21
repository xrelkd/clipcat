use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};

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
    pub access_token_file_path: Option<std::path::PathBuf>,

    /// Maximum gRPC message size (in bytes) accepted from the server.
    pub grpc_max_message_size: usize,

    /// Maximum number of characters shown in clip previews.
    pub preview_length: usize,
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
        }
    }
}

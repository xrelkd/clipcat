use crate::config;

/// gRPC backend configuration required by clipboard operations.
#[derive(Clone, Debug)]
pub struct Config {
    /// gRPC endpoint of the `clipcatd` daemon.
    pub server_endpoint: http::Uri,

    /// Optional access token for authenticating with `clipcatd`.
    pub access_token: Option<String>,

    /// Maximum gRPC message size (in bytes) accepted from the server.
    pub grpc_max_message_size: usize,

    /// Maximum number of characters shown in clip previews.
    pub preview_length: usize,
}

impl Config {
    /// Returns the configured access token, if any.
    #[must_use]
    pub fn access_token(&self) -> Option<String> { self.access_token.clone() }
}

impl From<&config::Config> for Config {
    fn from(config: &config::Config) -> Self {
        Self {
            server_endpoint: config.server_endpoint.clone(),
            access_token: config.access_token(),
            grpc_max_message_size: config.grpc_max_message_size,
            preview_length: config.preview_length,
        }
    }
}

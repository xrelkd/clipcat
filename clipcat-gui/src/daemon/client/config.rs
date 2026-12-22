use crate::config;

/// gRPC daemon configuration required by clipboard operations.
#[derive(Clone, Debug)]
pub struct ClientConfig {
    /// gRPC endpoint of the `clipcatd` daemon.
    pub server_endpoint: http::Uri,

    /// Optional access token for authenticating with `clipcatd`.
    pub access_token: Option<String>,

    /// Maximum gRPC message size (in bytes) accepted from the server.
    pub grpc_max_message_size: usize,

    /// Maximum number of characters shown in clip previews.
    pub preview_length: usize,
}

impl ClientConfig {
    /// Returns the configured access token, if any.
    #[must_use]
    pub fn access_token(&self) -> Option<String> { self.access_token.clone() }
}

impl From<&config::Config> for ClientConfig {
    fn from(config: &config::Config) -> Self {
        Self {
            server_endpoint: config.daemon.endpoint.clone(),
            access_token: config.daemon.access_token(),
            grpc_max_message_size: config.daemon.grpc_max_message_size,
            preview_length: config.daemon.preview_length,
        }
    }
}

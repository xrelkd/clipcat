use std::path::PathBuf;

use crate::config::DaemonAutostart;

/// Configuration for starting/monitoring `clipcatd`.
#[derive(Clone, Debug)]
pub struct MonitorConfig {
    /// gRPC endpoint of the `clipcatd` daemon.
    pub endpoint: http::Uri,

    /// Optional access token.
    pub access_token: Option<String>,

    /// Maximum gRPC message size.
    pub grpc_max_message_size: usize,

    /// Auto-start mode.
    pub autostart: DaemonAutostart,

    /// Program to start.
    pub program: PathBuf,
}

impl MonitorConfig {
    #[must_use]
    pub fn from_tray_config(config: &crate::tray::Config) -> Self {
        Self {
            endpoint: config.daemon.server_endpoint.clone(),
            access_token: config.daemon.access_token(),
            grpc_max_message_size: config.daemon.grpc_max_message_size,
            autostart: config.autostart_daemon,
            program: config.daemon_program.clone(),
        }
    }
}

use crate::{
    config::{self, DaemonAutostart},
    daemon,
};

/// Tray-mode configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Daemon client settings used for list/promote/remove and subscription.
    pub daemon: daemon::ClientConfig,
    /// Maximum number of clips displayed in the tray menu.
    pub menu_length: usize,
    /// Auto-start mode for `clipcatd` when no daemon is reachable.
    pub autostart_daemon: DaemonAutostart,
    /// Program used to start `clipcatd`.
    pub daemon_program: std::path::PathBuf,
}

impl From<&config::Config> for Config {
    fn from(config: &config::Config) -> Self {
        Self {
            daemon: daemon::ClientConfig::from(config),
            menu_length: config.tray.menu_length,
            autostart_daemon: config.daemon.autostart,
            daemon_program: config.daemon.program.clone(),
        }
    }
}

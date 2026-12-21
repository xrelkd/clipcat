use crate::{config, daemon};

/// Tray-mode configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Daemon client settings used for list/promote/remove and subscription.
    pub daemon: daemon::Config,
    /// Maximum number of clips displayed in the tray menu.
    pub menu_length: usize,
    /// `StatusNotifier` icon name.
    pub icon_name: String,
}

impl From<&config::Config> for Config {
    fn from(config: &config::Config) -> Self {
        Self {
            daemon: daemon::Config::from(config),
            menu_length: config.tray.menu_length,
            icon_name: config.tray.icon_name.clone(),
        }
    }
}

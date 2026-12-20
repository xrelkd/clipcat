use crate::{backend, config};

/// Tray-mode configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Backend/client settings used for list/promote/remove and subscription.
    pub backend: backend::Config,
    /// Maximum number of clips displayed in the tray menu.
    pub menu_length: usize,
    /// `StatusNotifier` icon name.
    pub icon_name: String,
}

impl From<&config::Config> for Config {
    fn from(config: &config::Config) -> Self {
        Self {
            backend: backend::Config::from(config),
            menu_length: config.menu_length,
            icon_name: config.icon_name.clone(),
        }
    }
}

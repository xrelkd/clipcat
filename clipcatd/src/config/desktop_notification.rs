use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopNotificationConfig {
    #[serde(default = "DesktopNotificationConfig::default_enable")]
    pub enable: bool,

    #[serde(default = "DesktopNotificationConfig::default_timeout_ms")]
    pub timeout_ms: u64,

    #[serde(default = "DesktopNotificationConfig::default_long_plaintext_length")]
    pub long_plaintext_length: usize,
}

impl DesktopNotificationConfig {
    pub const fn default_enable() -> bool { true }

    pub const fn default_timeout_ms() -> u64 { 2000 }

    pub const fn default_long_plaintext_length() -> usize { 2000 }
}

impl Default for DesktopNotificationConfig {
    fn default() -> Self {
        Self {
            enable: Self::default_enable(),
            timeout_ms: Self::default_timeout_ms(),
            long_plaintext_length: Self::default_long_plaintext_length(),
        }
    }
}

impl From<DesktopNotificationConfig> for clipcat_server::config::DesktopNotificationConfig {
    fn from(config: DesktopNotificationConfig) -> Self {
        let DesktopNotificationConfig { enable, timeout_ms, long_plaintext_length } = config;
        Self { enable, timeout: Duration::from_millis(timeout_ms), long_plaintext_length }
    }
}

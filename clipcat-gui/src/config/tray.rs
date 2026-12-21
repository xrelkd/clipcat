use serde::{Deserialize, Serialize};

/// Tray mode settings.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TrayConfig {
    /// Maximum number of recent clips shown in the tray menu.
    pub menu_length: usize,
}

impl Default for TrayConfig {
    fn default() -> Self { Self { menu_length: 20 } }
}

use serde::{Deserialize, Serialize};

/// Tray mode settings.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct TrayConfig {
    /// `StatusNotifier` icon name used by the tray item.
    pub icon_name: String,

    /// Maximum number of recent clips shown in the tray menu.
    pub menu_length: usize,
}

impl Default for TrayConfig {
    fn default() -> Self { Self { icon_name: String::from("edit-paste"), menu_length: 20 } }
}

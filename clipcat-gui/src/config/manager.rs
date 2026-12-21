use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Manager window settings.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct ManagerConfig {
    /// Ordered save-file dialog backends to try for "Save As".
    pub save_dialog_backends: Vec<SaveDialogBackend>,

    /// Font settings for the manager window.
    pub font: FontConfig,
}

impl Default for ManagerConfig {
    fn default() -> Self {
        Self {
            save_dialog_backends: vec![
                SaveDialogBackend::Rfd,
                SaveDialogBackend::Zenity,
                SaveDialogBackend::Kdialog,
                SaveDialogBackend::Yad,
            ],
            font: FontConfig::default(),
        }
    }
}

/// Font settings for the manager window.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct FontConfig {
    /// Font family names to try first for fallback/proportional rendering.
    pub families: Vec<String>,

    /// Extra font file paths to load (absolute or `~`/env-expanded).
    pub paths: Vec<PathBuf>,
}

/// Save-file dialog backend used by the manager "Save As" action.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SaveDialogBackend {
    /// Use `rfd` (XDG desktop portal / native system dialog when available).
    Rfd,
    /// Use `zenity --file-selection --save`.
    Zenity,
    /// Use `kdialog --getsavefilename`.
    Kdialog,
    /// Use `yad --file-selection --save`.
    Yad,
}

impl SaveDialogBackend {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rfd => "rfd",
            Self::Zenity => "zenity",
            Self::Kdialog => "kdialog",
            Self::Yad => "yad",
        }
    }
}

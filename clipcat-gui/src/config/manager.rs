use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Manager window settings.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ManagerConfig {
    /// Ordered save-file dialog backends to try for "Save As".
    pub save_dialog_backends: Vec<SaveDialogBackend>,

    /// Separator inserted between clips when combining multiple text clips.
    ///
    /// Supports `\n`, `\r`, `\t`, and `\\` escape sequences.
    pub combine_separator: String,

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
            combine_separator: String::from(r"\n"),
            font: FontConfig::default(),
        }
    }
}

impl ManagerConfig {
    /// Returns the separator with escape sequences resolved.
    #[must_use]
    pub fn resolved_combine_separator(&self) -> String {
        let mut resolved = String::with_capacity(self.combine_separator.len());
        let mut chars = self.combine_separator.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                resolved.push(ch);
                continue;
            }
            match chars.next() {
                Some('n') => resolved.push('\n'),
                Some('r') => resolved.push('\r'),
                Some('t') => resolved.push('\t'),
                Some('\\') | None => resolved.push('\\'),
                Some(other) => {
                    resolved.push('\\');
                    resolved.push(other);
                }
            }
        }
        resolved
    }
}

/// Font settings for the manager window.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct FontConfig {
    /// Font family names to try first for fallback/proportional rendering.
    pub families: Vec<String>,

    /// Extra font file paths to load (absolute or `~`/env-expanded).
    pub paths: Vec<PathBuf>,
}

/// Save-file dialog backend used by the manager "Save As" action.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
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

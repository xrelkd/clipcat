use std::{
    fs, io,
    path::{Path, PathBuf},
};

use clipcat_base::ClipEntryMetadata;
use serde::{Deserialize, Serialize};

use crate::cli::ManagerPage;

const MANAGER_STATE_FILE_NAME: &str = "clipcat-gui-manager-state.toml";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum ClipSortKey {
    #[default]
    Timestamp,
    Type,
    Content,
}

impl ClipSortKey {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Timestamp => "Timestamp",
            Self::Type => "Type",
            Self::Content => "Content",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum SortDirection {
    #[default]
    Descending,
    Ascending,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) enum ClipTypeFilter {
    #[default]
    All,
    Text,
    Image,
}

impl ClipTypeFilter {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Image => "Image",
        }
    }

    pub(super) fn matches(self, metadata: &ClipEntryMetadata) -> bool {
        match self {
            Self::All => true,
            Self::Text => metadata.mime.type_() == mime::TEXT,
            Self::Image => metadata.mime.type_() == mime::IMAGE,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ManagerUiState {
    pub type_filter: ClipTypeFilter,
    pub sort_key: ClipSortKey,
    pub sort_direction: SortDirection,
    pub page: ManagerPage,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
}

impl ManagerUiState {
    #[must_use]
    pub fn path() -> PathBuf { clipcat_base::PROJECT_STATE_DIR.join(MANAGER_STATE_FILE_NAME) }

    #[must_use]
    pub fn load() -> Self {
        let path = Self::path();
        match Self::load_from(&path) {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!("Failed to load manager UI state from {}: {err}", path.display());
                Self::default()
            }
        }
    }

    fn load_from(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(Box::new(err)),
        };
        Ok(toml::from_str(&content)?)
    }

    /// Saves manager UI state.
    ///
    /// # Errors
    ///
    /// Returns an error if the state directory or file cannot be created or
    /// written.
    pub fn save(&self) -> Result<(), Box<dyn std::error::Error>> { self.save_to(&Self::path()) }

    fn save_to(&self, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)?;
        Ok(())
    }
}

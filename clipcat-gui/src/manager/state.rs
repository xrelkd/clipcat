use std::{
    fs, io,
    path::{Path, PathBuf},
};

use clipcat_base::ClipEntryMetadata;
use serde::{Deserialize, Serialize};

use crate::cli::ManagerPage;

const MANAGER_STATE_FILE_NAME: &str = "manager-state.toml";
const LEGACY_MANAGER_STATE_FILE_NAME: &str = "clipcat-gui-manager-state.toml";

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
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
    pub fn path() -> PathBuf {
        clipcat_base::paths::program_state_dir(clipcat_base::GUI_PROGRAM_NAME)
            .join(MANAGER_STATE_FILE_NAME)
    }

    #[must_use]
    fn legacy_path() -> PathBuf {
        clipcat_base::PROJECT_STATE_DIR.join(LEGACY_MANAGER_STATE_FILE_NAME)
    }

    #[must_use]
    pub fn load() -> Self {
        let path = Self::path();
        match Self::load_from(&path) {
            Ok(Some(state)) => return state,
            Ok(None) => {}
            Err(err) => {
                tracing::warn!("Failed to load manager UI state from {}: {err}", path.display());
                return Self::default();
            }
        }

        let legacy_path = Self::legacy_path();
        match Self::load_from(&legacy_path) {
            Ok(Some(state)) => state,
            Ok(None) => Self::default(),
            Err(err) => {
                tracing::warn!(
                    "Failed to load manager UI state from {}: {err}",
                    legacy_path.display()
                );
                Self::default()
            }
        }
    }

    fn load_from(path: &Path) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        let content = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(Box::new(err)),
        };
        Ok(Some(toml::from_str(&content)?))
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub(super) enum ClipSortKey {
    #[default]
    RecentActivity,
    Timestamp,
    Id,
    Type,
    Content,
}

impl ClipSortKey {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::RecentActivity => "Recent activity",
            Self::Timestamp => "Timestamp",
            Self::Id => "ID",
            Self::Type => "Type",
            Self::Content => "Content",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub(super) enum SortDirection {
    #[default]
    Descending,
    Ascending,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub(super) enum ClipTypeFilter {
    #[default]
    All,
    Text,
    Image,
    Snippet,
}

impl ClipTypeFilter {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Text => "Text",
            Self::Image => "Image",
            Self::Snippet => "Snippets",
        }
    }

    pub(super) fn matches(self, metadata: &ClipEntryMetadata) -> bool {
        match self {
            Self::All => true,
            Self::Text => metadata.mime.type_() == mime::TEXT,
            Self::Image => metadata.mime.type_() == mime::IMAGE,
            Self::Snippet => metadata.category.is_snippet(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ManagerUiState;
    use crate::cli::ManagerPage;

    #[test]
    fn window_size_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("state.toml");

        let state = ManagerUiState {
            window_width: Some(1234.5),
            window_height: Some(789.0),
            page: ManagerPage::Status,
            ..ManagerUiState::default()
        };
        state.save_to(&path).expect("save should succeed");

        let loaded = ManagerUiState::load_from(&path)
            .expect("load should succeed")
            .expect("state should exist");
        assert_eq!(loaded.window_width, Some(1234.5));
        assert_eq!(loaded.window_height, Some(789.0));
        assert_eq!(loaded.page, ManagerPage::Status);
    }

    #[test]
    fn missing_state_file_returns_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("missing.toml");
        let loaded = ManagerUiState::load_from(&path).expect("missing file should not error");
        assert!(loaded.is_none());
    }
}

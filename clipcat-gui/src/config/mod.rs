mod daemon;
mod error;
mod manager;
mod tray;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use snafu::ResultExt;

use self::error::{ExpandPathSnafu, OpenConfigSnafu, ParseConfigSnafu};
pub use self::{
    daemon::DaemonConfig,
    error::Error,
    manager::{FontConfig, ManagerConfig, SaveDialogBackend},
    tray::TrayConfig,
};

pub const DEFAULT_CONFIG_TOML: &[u8] = include_bytes!("examples/default.toml");

/// Runtime configuration for `clipcat-gui`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    /// Daemon connection settings.
    pub daemon: DaemonConfig,

    /// Tray mode settings.
    pub tray: TrayConfig,

    /// Manager window settings.
    pub manager: ManagerConfig,

    /// Logging configuration.
    pub log: clipcat_cli::config::LogConfig,
}

impl Config {
    /// Returns the first existing GUI config path, falling back to the default
    /// path.
    #[must_use]
    pub fn search_config_file_path() -> PathBuf {
        for path in std::iter::once(Self::default_path()).chain(
            clipcat_base::fallback_project_config_directories().into_iter().map(|mut path| {
                path.push(clipcat_base::GUI_CONFIG_NAME);
                path
            }),
        ) {
            let Ok(exists) = path.try_exists() else {
                continue;
            };
            if exists {
                return path;
            }
        }
        Self::default_path()
    }

    /// Returns the default GUI config file path.
    #[must_use]
    pub fn default_path() -> PathBuf {
        [
            clipcat_base::PROJECT_CONFIG_DIR.to_path_buf(),
            PathBuf::from(clipcat_base::GUI_CONFIG_NAME),
        ]
        .into_iter()
        .collect()
    }

    /// Loads configuration from `path`.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read, parsed, or if configured
    /// paths cannot be expanded.
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, Error> {
        let mut config: Self = {
            let path = expand_path(&path)?;
            let data = std::fs::read_to_string(&path)
                .with_context(|_| OpenConfigSnafu { filename: path.clone() })?;
            toml::from_str(&data).with_context(|_| ParseConfigSnafu { filename: path })?
        };

        config.log.file_path = config.log.file_path.as_ref().map(expand_path).transpose()?;
        config.manager.font.paths =
            config.manager.font.paths.iter().map(expand_path).collect::<Result<Vec<_>, _>>()?;

        if let Some(ref file_path) = config.daemon.access_token_file_path {
            let file_path = expand_path(file_path)?;
            if let Ok(token) = std::fs::read_to_string(file_path) {
                config.daemon.access_token = Some(token.trim_end().to_string());
            }
        }

        Ok(config)
    }

    /// Loads configuration from `path`, returning defaults on failure.
    #[must_use]
    pub fn load_or_default<P: AsRef<Path>>(path: P) -> Self {
        match Self::load(&path) {
            Ok(config) => config,
            Err(err) => {
                tracing::warn!(
                    "Failed to read config file ({}), error: {err}",
                    path.as_ref().display()
                );
                Self::default()
            }
        }
    }
}

fn expand_path<P: AsRef<Path>>(path: P) -> Result<PathBuf, Error> {
    shellexpand::full(&path.as_ref().display().to_string())
        .map(|expanded| PathBuf::from(expanded.into_owned()))
        .context(ExpandPathSnafu)
}

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};
use snafu::{ResultExt, Snafu};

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

/// Runtime configuration for `clipcat-gui`.
#[serde_as]
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    /// gRPC endpoint of the `clipcatd` daemon.
    #[serde_as(as = "DisplayFromStr")]
    pub server_endpoint: http::Uri,

    /// Optional access token for authenticating with `clipcatd`.
    pub access_token: Option<String>,

    /// Optional path to a file containing the access token.
    pub access_token_file_path: Option<PathBuf>,

    /// Maximum number of characters shown in clip previews.
    pub preview_length: usize,

    /// Maximum number of recent clips shown in the tray menu.
    pub menu_length: usize,

    /// Maximum gRPC message size (in bytes) accepted from the server.
    pub grpc_max_message_size: usize,

    /// `StatusNotifier` icon name used by the tray item.
    pub icon_name: String,

    /// Ordered save-file dialog backends to try for "Save As".
    pub save_dialog_backends: Vec<SaveDialogBackend>,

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

        if let Some(ref file_path) = config.access_token_file_path {
            let file_path = expand_path(file_path)?;
            if let Ok(token) = std::fs::read_to_string(file_path) {
                config.access_token = Some(token.trim_end().to_string());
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

    /// Returns the configured access token, if any.
    #[must_use]
    pub fn access_token(&self) -> Option<String> { self.access_token.clone() }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_endpoint: clipcat_base::config::default_server_endpoint(),
            access_token: None,
            access_token_file_path: None,
            preview_length: 80,
            menu_length: 20,
            grpc_max_message_size: 16 * 1024 * 1024,
            icon_name: String::from("edit-paste"),
            save_dialog_backends: vec![
                SaveDialogBackend::Rfd,
                SaveDialogBackend::Zenity,
                SaveDialogBackend::Kdialog,
                SaveDialogBackend::Yad,
            ],
            log: clipcat_cli::config::LogConfig::default(),
        }
    }
}

/// Configuration loading errors.
#[derive(Debug, Snafu)]
pub enum Error {
    /// The configuration file could not be opened.
    #[snafu(display("Could not open config from {}: {source}", filename.display()))]
    OpenConfig {
        /// Path to the configuration file.
        filename: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// The configuration file could not be parsed.
    #[snafu(display("Could not parse config from {}: {source}", filename.display()))]
    ParseConfig {
        /// Path to the configuration file.
        filename: PathBuf,
        /// TOML parse error.
        source: toml::de::Error,
    },

    /// A configured path could not be expanded.
    #[snafu(display("Could not expand path: {source}"))]
    ExpandPath {
        /// Environment variable lookup/expansion error.
        source: shellexpand::LookupError<std::env::VarError>,
    },
}

fn expand_path<P: AsRef<Path>>(path: P) -> Result<PathBuf, Error> {
    shellexpand::full(&path.as_ref().display().to_string())
        .map(|expanded| PathBuf::from(expanded.into_owned()))
        .context(ExpandPathSnafu)
}

#[cfg(test)]
mod tests {
    use super::{Config, SaveDialogBackend};

    #[test]
    fn default_save_dialog_backends_prefer_rfd() {
        let config = Config::default();
        assert_eq!(
            config.save_dialog_backends,
            vec![
                SaveDialogBackend::Rfd,
                SaveDialogBackend::Zenity,
                SaveDialogBackend::Kdialog,
                SaveDialogBackend::Yad,
            ]
        );
    }

    #[test]
    fn deserialize_save_dialog_backends_from_config() {
        let config: Config = toml::from_str(
            r#"
            save_dialog_backends = ["kdialog", "rfd", "zenity"]
            "#,
        )
        .unwrap_or_else(|err| panic!("config should parse: {err}"));
        assert_eq!(
            config.save_dialog_backends,
            vec![SaveDialogBackend::Kdialog, SaveDialogBackend::Rfd, SaveDialogBackend::Zenity]
        );
    }
}

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_with::{DisplayFromStr, serde_as};
use snafu::{ResultExt, Snafu};

/// Runtime configuration for `clipcat-tray`.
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

    /// Logging configuration.
    pub log: clipcat_cli::config::LogConfig,
}

impl Config {
    /// Returns the first existing tray config path, falling back to the default
    /// path.
    #[must_use]
    pub fn search_config_file_path() -> PathBuf {
        for path in std::iter::once(Self::default_path()).chain(
            clipcat_base::fallback_project_config_directories().into_iter().map(|mut path| {
                path.push(clipcat_base::TRAY_CONFIG_NAME);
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

    /// Returns the default tray config file path.
    #[must_use]
    pub fn default_path() -> PathBuf {
        [
            clipcat_base::PROJECT_CONFIG_DIR.to_path_buf(),
            PathBuf::from(clipcat_base::TRAY_CONFIG_NAME),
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

    /// Builds a `clipcat` gRPC client using this configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if the gRPC client cannot be constructed.
    pub async fn build_client(&self) -> Result<clipcat_client::Client, clipcat_client::Error> {
        clipcat_client::Client::builder()
            .grpc_endpoint(self.server_endpoint.clone())
            .access_token(self.access_token())
            .max_decoding_message_size(self.grpc_max_message_size)
            .build()
            .await
    }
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

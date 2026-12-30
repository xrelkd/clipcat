mod error;
mod validate;

use std::path::{Path, PathBuf};

use clipcat_base::ClipboardKind;
use serde::{Deserialize, Serialize};
use snafu::ResultExt;

pub use self::error::Error;
use self::error::{OpenConfigSnafu, ParseConfigSnafu, ResolveFilePathSnafu};

pub const DEFAULT_CONFIG_TOML: &[u8] = include_bytes!("examples/default.toml");

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Auto,
    Daemon,
    Direct,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum OnUnavailable {
    #[default]
    Fail,
    FallbackDirect,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum DirectCopyMode {
    #[default]
    Background,
    Foreground,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub endpoint: Option<String>,

    pub ssh_endpoint: Option<String>,

    pub access_token: Option<String>,

    pub access_token_file_path: Option<PathBuf>,

    pub timeout_ms: u64,

    pub mode: Mode,

    pub on_unavailable: OnUnavailable,

    pub selection: ClipboardKind,

    pub grpc_max_message_size: usize,

    pub direct_copy_mode: DirectCopyMode,

    pub log: clipcat_cli::config::LogConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            endpoint: None,
            ssh_endpoint: None,
            access_token: None,
            access_token_file_path: None,
            timeout_ms: 150,
            mode: Mode::Auto,
            on_unavailable: OnUnavailable::Fail,
            selection: ClipboardKind::Clipboard,
            grpc_max_message_size: default_grpc_max_message_size(),
            direct_copy_mode: DirectCopyMode::Background,
            log: clipcat_cli::config::LogConfig::default(),
        }
    }
}

impl Config {
    #[must_use]
    pub fn search_config_file_path() -> PathBuf {
        let paths = vec![Self::default_path()]
            .into_iter()
            .chain(clipcat_base::fallback_project_config_directories().into_iter().map(
                |mut path| {
                    path.push(clipcat_base::CLIP_CONFIG_NAME);
                    path
                },
            ))
            .collect::<Vec<_>>();
        for path in paths {
            let Ok(exists) = path.try_exists() else {
                continue;
            };
            if exists {
                return path;
            }
        }
        Self::default_path()
    }

    #[inline]
    #[must_use]
    pub fn default_path() -> PathBuf {
        [
            clipcat_base::PROJECT_CONFIG_DIR.to_path_buf(),
            PathBuf::from(clipcat_base::CLIP_CONFIG_NAME),
        ]
        .into_iter()
        .collect()
    }

    /// # Errors
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, Error> {
        let mut config: Self = {
            let path = expand_path(&path)?;
            let data = std::fs::read_to_string(&path)
                .context(OpenConfigSnafu { filename: path.clone() })?;
            toml::from_str(&data).context(ParseConfigSnafu { filename: path })?
        };

        config.log.file_path = match config.log.file_path.map(|p| expand_path(&p)) {
            Some(Ok(path)) => Some(path),
            Some(Err(err)) => return Err(err),
            None => None,
        };

        if let Some(ref file_path) = config.access_token_file_path {
            let file_path = expand_path(file_path)?;

            if let Ok(token) = std::fs::read_to_string(file_path) {
                config.access_token = Some(token.trim_end().to_string());
            }
        }

        Ok(config)
    }

    #[must_use]
    pub fn access_token(&self) -> Option<String> { self.access_token.clone() }
}

const fn default_grpc_max_message_size() -> usize { 8 * 1024 * 1024 }

pub use self::validate::validate_file;

fn expand_path<P: AsRef<Path>>(path: P) -> Result<PathBuf, Error> {
    shellexpand::path::full(path.as_ref())
        .map(|p| PathBuf::from(p.as_ref()))
        .with_context(|_| ResolveFilePathSnafu { file_path: path.as_ref().to_path_buf() })
}

#[cfg(test)]
mod tests {
    use super::{Config, Mode, OnUnavailable};

    #[test]
    fn defaults_match_mvp_expectations() {
        let config = Config::default();
        assert_eq!(config.mode, Mode::Auto);
        assert_eq!(config.on_unavailable, OnUnavailable::Fail);
        assert_eq!(config.timeout_ms, 150);
        assert!(config.endpoint.is_none());
        assert!(config.ssh_endpoint.is_none());
    }

    #[test]
    fn load_default_config_template() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clipcat-clip.toml");
        std::fs::write(&path, super::DEFAULT_CONFIG_TOML).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.mode, Mode::Auto);
        assert_eq!(config.timeout_ms, 150);
    }

    #[test]
    fn validate_default_config_template() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clipcat-clip.toml");
        std::fs::write(&path, super::DEFAULT_CONFIG_TOML).unwrap();
        let report = super::validate_file(&path).unwrap();
        assert!(!report.has_errors(), "errors: {:?}", report.lines());
    }
}

mod dbus;
mod desktop_notification;
mod error;
mod grpc;
mod metrics;
mod snippet;
mod validate;
mod watcher;

#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use snafu::ResultExt;

use self::{
    dbus::DBusConfig, desktop_notification::DesktopNotificationConfig, grpc::GrpcConfig,
    metrics::MetricsConfig, snippet::SnippetConfig, watcher::WatcherConfig,
};
pub use self::{error::Error, validate::validate_file};

pub const DEFAULT_CONFIG_TOML: &[u8] = include_bytes!("examples/default.toml");

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub daemonize: bool,

    pub pid_file: PathBuf,

    /// Time window (ms) for collapsing incremental selection updates of the
    /// same clipboard kind. Within this window, a
    /// prefix/suffix-growing-or-shrinking plaintext update replaces the
    /// previous current entry instead of creating a new history item.
    /// Set to 0 to disable time-based deduplication.
    pub primary_threshold_ms: i64,

    /// Maximum character-count difference allowed when collapsing incremental
    /// selection updates. Omit for no limit (default); only the time window and
    /// prefix/suffix relation apply. Set to a small number (e.g. 1) to
    /// collapse only single-character incremental updates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_incremental_change_chars: Option<usize>,

    pub max_history: usize,

    pub clear_history_on_start: bool,

    pub synchronize_selection_with_clipboard: bool,

    /// Fine-grained selection synchronization rules.
    ///
    /// When set, this takes precedence over
    /// `synchronize_selection_with_clipboard`. Each field lists target
    /// selections to update when a clip is captured from that source selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_sync: Option<SelectionSyncConfig>,

    pub history_file_path: PathBuf,

    #[serde(default = "Config::default_snippet_directory")]
    pub snippet_directory: PathBuf,

    #[serde(default = "Config::default_history_flush_interval_seconds")]
    pub history_flush_interval_seconds: u64,

    pub log: clipcat_cli::config::LogConfig,

    pub watcher: WatcherConfig,

    pub grpc: GrpcConfig,

    pub dbus: DBusConfig,

    pub metrics: MetricsConfig,

    pub desktop_notification: DesktopNotificationConfig,

    pub snippets: Vec<SnippetConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            daemonize: true,
            pid_file: Self::default_pid_file_path(),
            primary_threshold_ms: Self::default_primary_threshold_ms(),
            max_incremental_change_chars: Self::default_max_incremental_change_chars(),
            max_history: Self::default_max_history(),
            clear_history_on_start: false,
            history_file_path: Self::default_history_file_path(),
            snippet_directory: Self::default_snippet_directory(),
            synchronize_selection_with_clipboard:
                Self::default_synchronize_selection_with_clipboard(),
            selection_sync: Some(SelectionSyncConfig {
                clipboard: vec![
                    clipcat_base::ClipboardKind::Primary,
                    clipcat_base::ClipboardKind::Secondary,
                ],
                primary: vec![
                    clipcat_base::ClipboardKind::Clipboard,
                    clipcat_base::ClipboardKind::Secondary,
                ],
                secondary: vec![
                    clipcat_base::ClipboardKind::Clipboard,
                    clipcat_base::ClipboardKind::Primary,
                ],
            }),
            history_flush_interval_seconds: Self::default_history_flush_interval_seconds(),
            log: clipcat_cli::config::LogConfig::default(),
            watcher: WatcherConfig::default(),
            grpc: GrpcConfig::default(),
            desktop_notification: DesktopNotificationConfig::default(),
            dbus: DBusConfig::default(),
            metrics: MetricsConfig::default(),
            snippets: Vec::new(),
        }
    }
}

impl Config {
    pub fn search_config_file_path() -> PathBuf {
        let paths = vec![Self::default_path()]
            .into_iter()
            .chain(clipcat_base::fallback_project_config_directories().into_iter().map(
                |mut path| {
                    path.push(clipcat_base::DAEMON_CONFIG_NAME);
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
    pub fn default_path() -> PathBuf {
        [
            clipcat_base::PROJECT_CONFIG_DIR.to_path_buf(),
            PathBuf::from(clipcat_base::DAEMON_CONFIG_NAME),
        ]
        .into_iter()
        .collect()
    }

    #[inline]
    pub fn default_history_file_path() -> PathBuf {
        let base_dirs = BaseDirs::new().expect("`BaseDirs::new` always success");
        [
            PathBuf::from(base_dirs.cache_dir()),
            PathBuf::from(clipcat_base::PROJECT_NAME),
            PathBuf::from(clipcat_base::DAEMON_HISTORY_FILE_NAME),
        ]
        .into_iter()
        .collect()
    }

    #[inline]
    pub fn default_snippet_directory() -> PathBuf {
        const DEFAULT_SNIPPET_DIRECTORY_NAME: &str = "snippets";
        let base_dirs = BaseDirs::new().expect("`BaseDirs::new` always success");
        [
            PathBuf::from(base_dirs.data_dir()),
            PathBuf::from(clipcat_base::PROJECT_NAME),
            PathBuf::from(DEFAULT_SNIPPET_DIRECTORY_NAME),
        ]
        .into_iter()
        .collect()
    }

    #[inline]
    pub const fn default_synchronize_selection_with_clipboard() -> bool { true }

    #[inline]
    pub const fn default_primary_threshold_ms() -> i64 { 5000 }

    #[inline]
    pub const fn default_max_incremental_change_chars() -> Option<usize> { None }

    #[inline]
    pub const fn default_max_history() -> usize { 50 }

    #[inline]
    pub const fn default_history_flush_interval_seconds() -> u64 { 30 }

    #[inline]
    pub fn default_pid_file_path() -> PathBuf {
        let base_dirs = BaseDirs::new().expect("`BaseDirs::new` always success");
        [
            base_dirs.runtime_dir().map_or_else(std::env::temp_dir, PathBuf::from),
            PathBuf::from(format!("{}.pid", clipcat_base::DAEMON_PROGRAM_NAME)),
        ]
        .into_iter()
        .collect()
    }

    #[inline]
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self, Error> {
        let mut config: Self = {
            let data = std::fs::read_to_string(&path)
                .context(error::OpenConfigSnafu { filename: path.as_ref().to_path_buf() })?;

            toml::from_str(&data)
                .context(error::ParseConfigSnafu { filename: path.as_ref().to_path_buf() })?
        };

        config.log.file_path = match config.log.file_path.map(|p| expand_path(&p)) {
            Some(Ok(path)) => Some(path),
            Some(Err(err)) => return Err(err),
            None => None,
        };
        config.log.registry();

        config.snippets = config
            .snippets
            .into_iter()
            .filter_map(|snippet| {
                snippet.try_resolve_path().map_err(|err| tracing::warn!("{err}")).ok()
            })
            .collect();

        config.grpc.access_token_file_path =
            match config.grpc.access_token_file_path.map(expand_path) {
                Some(Ok(path)) => Some(path),
                Some(Err(err)) => return Err(err),
                None => None,
            };

        config.history_file_path = expand_path(&config.history_file_path)?;

        if let Some(x11_atoms) = config.watcher.sensitive_x11_atoms {
            tracing::warn!(
                "Found deprecated config key sensitive_x11_atoms, use sensitive_mime_types instead"
            );
            if config.watcher.sensitive_mime_types == WatcherConfig::default_sensitive_mime_types()
            {
                tracing::info!("Overwriting sensitive_mime_types with sensitive_x11_atoms");
                config.watcher.sensitive_mime_types = x11_atoms;
            }
            config.watcher.sensitive_x11_atoms = None;
        }

        Ok(config)
    }
}

impl Config {
    #[must_use]
    pub fn resolved_selection_sync_targets(
        &self,
    ) -> [Vec<clipcat_base::ClipboardKind>; clipcat_base::ClipboardKind::MAX_LENGTH] {
        if let Some(selection_sync) = &self.selection_sync {
            return selection_sync.clone().into_targets();
        }

        if self.synchronize_selection_with_clipboard {
            [
                vec![clipcat_base::ClipboardKind::Primary],
                vec![clipcat_base::ClipboardKind::Clipboard],
                Vec::new(),
            ]
        } else {
            [Vec::new(), Vec::new(), Vec::new()]
        }
    }
}

impl From<Config> for clipcat_server::Config {
    fn from(
        Config {
            grpc,
            primary_threshold_ms,
            max_incremental_change_chars,
            max_history,
            clear_history_on_start,
            synchronize_selection_with_clipboard,
            selection_sync,
            history_file_path,
            snippet_directory,
            history_flush_interval_seconds,
            watcher,
            desktop_notification,
            dbus,
            metrics,
            snippets,
            ..
        }: Config,
    ) -> Self {
        let primary_threshold = time::Duration::milliseconds(primary_threshold_ms);
        let grpc_listen_address = grpc.enable_http.then_some(grpc.socket_address());
        let grpc_local_socket = grpc.enable_local_socket.then_some(grpc.local_socket);
        let grpc_access_token = if let Some(file_path) = grpc.access_token_file_path {
            if let Ok(token) = std::fs::read_to_string(file_path) {
                Some(token.trim_end().to_string())
            } else {
                grpc.access_token
            }
        } else {
            grpc.access_token
        };
        let watcher = clipcat_server::ClipboardWatcherOptions::from(watcher);
        let desktop_notification =
            clipcat_server::config::DesktopNotificationConfig::from(desktop_notification);
        let dbus = clipcat_server::config::DBusConfig::from(dbus);
        let metrics = clipcat_server::config::MetricsConfig::from(metrics);
        let snippets =
            snippets.into_iter().map(clipcat_server::config::SnippetConfig::from).collect();
        let history_flush_interval = Duration::from_secs(history_flush_interval_seconds);
        let selection_sync_targets = selection_sync.map_or_else(
            || {
                if synchronize_selection_with_clipboard {
                    [
                        vec![clipcat_base::ClipboardKind::Primary],
                        vec![clipcat_base::ClipboardKind::Clipboard],
                        Vec::new(),
                    ]
                } else {
                    [Vec::new(), Vec::new(), Vec::new()]
                }
            },
            SelectionSyncConfig::into_targets,
        );

        Self {
            grpc_listen_address,
            grpc_local_socket,
            grpc_access_token,
            primary_threshold,
            max_incremental_change_chars,
            max_history,
            clear_history_on_start,
            selection_sync_targets,
            history_file_path,
            snippet_directory,
            history_flush_interval,
            watcher,
            dbus,
            desktop_notification,
            metrics,
            snippets,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectionSyncConfig {
    #[serde(default)]
    pub clipboard: Vec<clipcat_base::ClipboardKind>,
    #[serde(default)]
    pub primary: Vec<clipcat_base::ClipboardKind>,
    #[serde(default)]
    pub secondary: Vec<clipcat_base::ClipboardKind>,
}

impl SelectionSyncConfig {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.clipboard.is_empty() && self.primary.is_empty() && self.secondary.is_empty()
    }

    #[must_use]
    pub fn into_targets(
        self,
    ) -> [Vec<clipcat_base::ClipboardKind>; clipcat_base::ClipboardKind::MAX_LENGTH] {
        [self.clipboard, self.primary, self.secondary]
    }
}

fn expand_path<P>(path: P) -> Result<PathBuf, Error>
where
    P: AsRef<Path>,
{
    shellexpand::path::full(path.as_ref())
        .map(|p| PathBuf::from(p.as_ref()))
        .with_context(|_| error::ResolveFilePathSnafu { file_path: path.as_ref().to_path_buf() })
}

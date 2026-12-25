use std::{net::SocketAddr, path::PathBuf, time::Duration};

use clipcat_base::ClipboardKind;

use crate::ClipboardWatcherOptions;

pub const DEFAULT_MAX_HISTORY: usize = 50;
pub const DEFAULT_HISTORY_FLUSH_INTERVAL: time::Duration = time::Duration::seconds(30);

#[derive(Clone, Debug)]
pub struct Config {
    pub grpc_listen_address: Option<SocketAddr>,

    pub grpc_local_socket: Option<PathBuf>,

    pub grpc_access_token: Option<String>,

    pub primary_threshold: time::Duration,

    /// Maximum character-count difference to treat as an incremental selection
    /// update. `None` means no limit (any prefix/suffix change within
    /// `primary_threshold` is collapsed).
    pub max_incremental_change_chars: Option<usize>,

    pub max_history: usize,

    pub clear_history_on_start: bool,

    pub selection_sync_targets: [Vec<ClipboardKind>; ClipboardKind::MAX_LENGTH],

    pub history_file_path: PathBuf,

    pub snippet_directory: PathBuf,

    pub history_flush_interval: Duration,

    pub watcher: ClipboardWatcherOptions,

    pub dbus: DBusConfig,

    pub desktop_notification: DesktopNotificationConfig,

    pub metrics: MetricsConfig,

    pub snippets: Vec<SnippetConfig>,
}

#[derive(Clone, Debug)]
pub struct DBusConfig {
    pub enable: bool,

    pub identifier: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DesktopNotificationConfig {
    pub enable: bool,

    pub timeout: Duration,

    pub long_plaintext_length: usize,
}

#[derive(Clone, Debug)]
pub struct MetricsConfig {
    pub enable: bool,

    pub listen_address: SocketAddr,
}

#[derive(Clone, Debug)]
pub enum SnippetConfig {
    Inline { name: String, content: String },
    File { name: String, path: PathBuf },
    Directory { name: String, path: PathBuf },
}

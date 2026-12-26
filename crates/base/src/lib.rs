pub mod config;
mod entry;
mod filter;
mod kind;
pub mod serde;
pub mod utils;
mod watcher_state;

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use bytes::Bytes;
use directories::ProjectDirs;

pub use self::{
    entry::{
        ClipEntryCategory, DeferredImageMeta, Entry as ClipEntry, Error as ClipEntryError,
        Metadata as ClipEntryMetadata, SnippetMeta as ClipSnippetMeta, encode_raw_rgba_as_png,
    },
    filter::Filter as ClipFilter,
    kind::{Kind as ClipboardKind, SnippetSourceKind},
    watcher_state::WatcherState as ClipboardWatcherState,
};

pub const PROJECT_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const DBUS_SERVICE_NAME: &str = "org.clipcat.clipcat";
pub const DBUS_OBJECT_PATH_PREFIX: &str = "/org/clipcat/clipcat";
pub const DBUS_SYSTEM_OBJECT_PATH: &str = "/org/clipcat/clipcat/system";
pub const DBUS_WATCHER_OBJECT_PATH: &str = "/org/clipcat/clipcat/watcher";
pub const DBUS_CLIPS_OBJECT_PATH: &str = "/org/clipcat/clipcat/clips";

pub static PROJECT_SEMVER: LazyLock<semver::Version> = LazyLock::new(|| {
    semver::Version::parse(PROJECT_VERSION).unwrap_or(semver::Version {
        major: 0,
        minor: 0,
        patch: 0,
        pre: semver::Prerelease::EMPTY,
        build: semver::BuildMetadata::EMPTY,
    })
});

pub const PROJECT_NAME: &str = "clipcat";
pub const PROJECT_NAME_WITH_INITIAL_CAPITAL: &str = "Clipcat";
pub const NOTIFICATION_SUMMARY: &str = "Clipcat - Clipboard Manager";

pub const DAEMON_PROGRAM_NAME: &str = "clipcatd";
pub const DAEMON_CONFIG_NAME: &str = "clipcatd.toml";
pub const DAEMON_HISTORY_FILE_NAME: &str = "clipcatd-history";

pub const CTL_PROGRAM_NAME: &str = "clipcatctl";
pub const CTL_CONFIG_NAME: &str = "clipcatctl.toml";

pub const MENU_PROGRAM_NAME: &str = "clipcat-menu";
pub const MENU_CONFIG_NAME: &str = "clipcat-menu.toml";

pub const GUI_PROGRAM_NAME: &str = "clipcat-gui";
pub const GUI_CONFIG_NAME: &str = "clipcat-gui.toml";

pub const NOTIFY_PROGRAM_NAME: &str = "clipcat-notify";

pub const DEFAULT_GRPC_PORT: u16 = 45045;
pub const DEFAULT_GRPC_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

pub const DEFAULT_WEBUI_PORT: u16 = 45046;
pub const DEFAULT_WEBUI_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

pub const DEFAULT_METRICS_PORT: u16 = 45047;
pub const DEFAULT_METRICS_HOST: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

pub const DEFAULT_MENU_PROMPT: &str = "Clipcat";

/// User configuration directory for Clipcat.
pub static PROJECT_CONFIG_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    ProjectDirs::from("", PROJECT_NAME, PROJECT_NAME).map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME),
        |dirs| dirs.config_dir().to_path_buf(),
    )
});

/// User state directory for Clipcat.
pub static PROJECT_STATE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    ProjectDirs::from("", PROJECT_NAME, PROJECT_NAME).map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME).join("state"),
        |dirs| dirs.state_dir().unwrap_or_else(|| dirs.data_local_dir()).to_path_buf(),
    )
});

#[must_use]
pub fn fallback_project_config_directories() -> Vec<PathBuf> {
    let Some(user_dirs) = directories::UserDirs::new() else {
        return Vec::new();
    };
    vec![
        [user_dirs.home_dir(), Path::new(".config"), Path::new(PROJECT_NAME)].iter().collect(),
        [user_dirs.home_dir(), Path::new(&format!(".{PROJECT_NAME}"))].iter().collect(),
    ]
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ClipboardContent {
    Plaintext(String),
    /// Image content stored as encoded bytes (e.g. PNG/JPEG) in the original
    /// format when available.
    Image {
        width: usize,
        height: usize,
        bytes: Bytes,
        mime: mime::Mime,
    },
}

impl Default for ClipboardContent {
    fn default() -> Self { Self::Plaintext(String::new()) }
}

impl ClipboardContent {
    #[inline]
    pub const fn is_empty(&self) -> bool {
        match self {
            Self::Plaintext(s) => s.is_empty(),
            Self::Image { bytes, .. } => bytes.is_empty(),
        }
    }

    #[inline]
    pub const fn len(&self) -> usize {
        match self {
            Self::Plaintext(s) => s.len(),
            Self::Image { bytes, .. } => bytes.len(),
        }
    }

    #[inline]
    pub const fn is_plaintext(&self) -> bool { matches!(&self, Self::Plaintext(_)) }

    #[inline]
    pub const fn is_image(&self) -> bool { matches!(&self, Self::Image { .. }) }

    #[inline]
    pub fn mime(&self) -> mime::Mime {
        match self {
            Self::Plaintext(_) => mime::TEXT_PLAIN_UTF_8,
            Self::Image { mime, .. } => mime.clone(),
        }
    }

    #[inline]
    pub fn basic_information(&self) -> String {
        let content_type = self.mime();
        let size = humansize::format_size(self.len(), humansize::BINARY);
        format!("{content_type}, {size}")
    }

    #[inline]
    #[must_use]
    pub fn id(&self) -> u64 {
        let mut s = DefaultHasher::new();
        self.hash(&mut s);
        s.finish()
    }
}

impl AsRef<Self> for ClipboardContent {
    fn as_ref(&self) -> &Self { self }
}

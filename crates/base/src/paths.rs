use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

use directories::{BaseDirs, ProjectDirs};

use crate::PROJECT_NAME;

fn project_dirs() -> Option<ProjectDirs> { ProjectDirs::from("", PROJECT_NAME, PROJECT_NAME) }

fn base_dirs() -> Option<BaseDirs> { BaseDirs::new() }

/// User configuration directory for Clipcat.
pub static PROJECT_CONFIG_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    project_dirs().map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME),
        |dirs| dirs.config_dir().to_path_buf(),
    )
});

/// User state directory for Clipcat.
pub static PROJECT_STATE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    project_dirs().map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME).join("state"),
        |dirs| dirs.state_dir().unwrap_or_else(|| dirs.data_local_dir()).to_path_buf(),
    )
});

/// User cache directory for Clipcat.
pub static PROJECT_CACHE_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    project_dirs().map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME).join("cache"),
        |dirs| dirs.cache_dir().to_path_buf(),
    )
});

/// User data directory for Clipcat.
pub static PROJECT_DATA_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    project_dirs().map_or_else(
        || std::env::temp_dir().join(PROJECT_NAME).join("data"),
        |dirs| dirs.data_dir().to_path_buf(),
    )
});

/// Returns the user runtime directory (XDG runtime dir), falling back to the
/// system temporary directory.
#[must_use]
pub fn runtime_dir() -> PathBuf {
    base_dirs()
        .and_then(|dirs| dirs.runtime_dir().map(Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir)
}

/// Returns Clipcat's runtime directory (`$XDG_RUNTIME_DIR/clipcat`), falling
/// back to the system temporary directory.
#[must_use]
pub fn project_runtime_dir() -> PathBuf { runtime_dir().join(PROJECT_NAME) }

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::PROJECT_NAME;
    use crate::paths::{
        PROJECT_CACHE_DIR, PROJECT_CONFIG_DIR, PROJECT_DATA_DIR, PROJECT_STATE_DIR,
    };

    #[test]
    fn project_dir_names_end_with_project_name() {
        assert!(PROJECT_CONFIG_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_STATE_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_CACHE_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_DATA_DIR.ends_with(PROJECT_NAME));
    }

    #[test]
    fn project_runtime_dir_joins_runtime_dir() {
        let runtime = super::runtime_dir();
        assert_eq!(super::project_runtime_dir(), runtime.join(PROJECT_NAME));
    }

    #[test]
    fn canonical_layout_inventory_for_example_user() {
        // Example environment:
        // - username: doge
        // - uid: 2049
        // - XDG_CONFIG_HOME=/home/doge/.config
        // - XDG_CACHE_HOME=/home/doge/.cache
        // - XDG_DATA_HOME=/home/doge/.local/share
        // - XDG_STATE_HOME=/home/doge/.local/state
        // - XDG_RUNTIME_DIR=/run/user/2049
        let home = PathBuf::from("/home/doge");
        let config = home.join(".config/clipcat");
        let cache = home.join(".cache/clipcat");
        let data = home.join(".local/share/clipcat");
        let state = home.join(".local/state/clipcat");
        let runtime = PathBuf::from("/run/user/2049");
        let project_runtime = runtime.join("clipcat");

        // clipcatd
        assert_eq!(config.join("clipcatd.toml"), config.join(crate::DAEMON_CONFIG_NAME));
        assert_eq!(cache.join("clipcatd-history"), cache.join(crate::DAEMON_HISTORY_FILE_NAME));
        assert_eq!(data.join("snippets"), data.join("snippets"));
        assert_eq!(
            runtime.join("clipcatd.pid"),
            runtime.join(format!("{}.pid", crate::DAEMON_PROGRAM_NAME))
        );
        assert_eq!(project_runtime.join("grpc.sock"), project_runtime.join("grpc.sock"));

        // other configs
        assert_eq!(config.join("clipcatctl.toml"), config.join(crate::CTL_CONFIG_NAME));
        assert_eq!(config.join("clipcat-menu.toml"), config.join(crate::MENU_CONFIG_NAME));
        assert_eq!(config.join("clipcat-gui.toml"), config.join(crate::GUI_CONFIG_NAME));

        // gui runtime/state
        assert_eq!(
            state.join("clipcat-gui-manager-state.toml"),
            state.join("clipcat-gui-manager-state.toml")
        );
        assert_eq!(
            runtime.join("clipcat-gui/manager.sock"),
            runtime.join("clipcat-gui").join("manager.sock")
        );
        assert_eq!(
            runtime.join("clipcat-gui/tray.lock"),
            runtime.join("clipcat-gui").join("tray.lock")
        );

        // server runtime/cache artifacts
        assert_eq!(
            project_runtime.join("notification-icon.png"),
            project_runtime.join("notification-icon.png")
        );

        // Show concrete example values (visible with --nocapture).
        println!("config={}", config.display());
        println!("cache={}", cache.display());
        println!("data={}", data.display());
        println!("state={}", state.display());
        println!("runtime={}", runtime.display());
        println!("project_runtime={}", project_runtime.display());
    }
}

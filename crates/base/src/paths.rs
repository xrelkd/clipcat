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

/// Returns Clipcat's project runtime directory (`$XDG_RUNTIME_DIR/clipcat`),
/// falling back to the system temporary directory.
#[must_use]
pub fn project_runtime_dir() -> PathBuf { runtime_dir().join(PROJECT_NAME) }

/// Returns a program-scoped cache directory:
/// `$XDG_CACHE_HOME/clipcat/<program>`.
#[must_use]
pub fn program_cache_dir(program: &str) -> PathBuf { PROJECT_CACHE_DIR.join(program) }

/// Returns a program-scoped data directory: `$XDG_DATA_HOME/clipcat/<program>`.
#[must_use]
pub fn program_data_dir(program: &str) -> PathBuf { PROJECT_DATA_DIR.join(program) }

/// Returns a program-scoped state directory:
/// `$XDG_STATE_HOME/clipcat/<program>`.
#[must_use]
pub fn program_state_dir(program: &str) -> PathBuf { PROJECT_STATE_DIR.join(program) }

/// Returns a program-scoped runtime directory:
/// `$XDG_RUNTIME_DIR/clipcat/<program>`.
#[must_use]
pub fn program_runtime_dir(program: &str) -> PathBuf { project_runtime_dir().join(program) }

/// Default history file path for clipcatd.
#[must_use]
pub fn daemon_history_file_path() -> PathBuf {
    program_state_dir(crate::DAEMON_PROGRAM_NAME).join("history")
}

/// Legacy default history file path for clipcatd (pre-migration).
#[must_use]
pub fn legacy_daemon_history_file_path() -> PathBuf {
    PROJECT_CACHE_DIR.join(crate::DAEMON_HISTORY_FILE_NAME)
}

/// Default gRPC local socket path for clipcatd.
#[must_use]
pub fn daemon_grpc_socket_path() -> PathBuf {
    program_runtime_dir(crate::DAEMON_PROGRAM_NAME).join("grpc.sock")
}

/// Default PID file path for clipcatd.
#[must_use]
pub fn daemon_pid_file_path() -> PathBuf {
    program_runtime_dir(crate::DAEMON_PROGRAM_NAME).join("pid")
}

/// Default snippets directory for clipcatd.
#[must_use]
pub fn daemon_snippets_dir() -> PathBuf {
    program_data_dir(crate::DAEMON_PROGRAM_NAME).join("snippets")
}

/// Legacy (pre-migration) default gRPC local socket path for clipcatd.
#[must_use]
pub fn legacy_daemon_grpc_socket_path() -> PathBuf { project_runtime_dir().join("grpc.sock") }

/// Legacy (pre-migration) default PID file path for clipcatd.
#[must_use]
pub fn legacy_daemon_pid_file_path() -> PathBuf {
    runtime_dir().join(format!("{}.pid", crate::DAEMON_PROGRAM_NAME))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::PROJECT_NAME;
    use crate::paths::{
        PROJECT_CACHE_DIR, PROJECT_CONFIG_DIR, PROJECT_DATA_DIR, PROJECT_STATE_DIR,
        daemon_grpc_socket_path, daemon_history_file_path, daemon_pid_file_path,
        daemon_snippets_dir, legacy_daemon_grpc_socket_path, legacy_daemon_history_file_path,
        legacy_daemon_pid_file_path, program_cache_dir, program_data_dir, program_runtime_dir,
        program_state_dir,
    };

    #[test]
    fn project_dir_names_end_with_project_name() {
        assert!(PROJECT_CONFIG_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_STATE_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_CACHE_DIR.ends_with(PROJECT_NAME));
        assert!(PROJECT_DATA_DIR.ends_with(PROJECT_NAME));
    }

    #[test]
    fn program_scoped_dirs_follow_project_program_layout() {
        let program = "clipcatd";
        assert_eq!(program_cache_dir(program), PROJECT_CACHE_DIR.join(program));
        assert_eq!(program_data_dir(program), PROJECT_DATA_DIR.join(program));
        assert_eq!(program_state_dir(program), PROJECT_STATE_DIR.join(program));
        assert_eq!(program_runtime_dir(program), super::project_runtime_dir().join(program));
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

        // Config (flat by design)
        assert_eq!(config.join("clipcatd.toml"), config.join(crate::DAEMON_CONFIG_NAME));
        assert_eq!(config.join("clipcatctl.toml"), config.join(crate::CTL_CONFIG_NAME));
        assert_eq!(config.join("clipcat-menu.toml"), config.join(crate::MENU_CONFIG_NAME));
        assert_eq!(config.join("clipcat-gui.toml"), config.join(crate::GUI_CONFIG_NAME));

        // Daemon (program-scoped)
        assert_eq!(state.join("clipcatd/history"), state.join("clipcatd").join("history"));
        assert_eq!(data.join("clipcatd/snippets"), data.join("clipcatd").join("snippets"));
        assert_eq!(cache.join("clipcatd"), cache.join("clipcatd"));
        assert_eq!(
            project_runtime.join("clipcatd/grpc.sock"),
            project_runtime.join("clipcatd").join("grpc.sock")
        );
        assert_eq!(
            project_runtime.join("clipcatd/pid"),
            project_runtime.join("clipcatd").join("pid")
        );

        // GUI (program-scoped)
        assert_eq!(
            state.join("clipcat-gui/manager-state.toml"),
            state.join("clipcat-gui").join("manager-state.toml")
        );
        assert_eq!(
            project_runtime.join("clipcat-gui/manager.sock"),
            project_runtime.join("clipcat-gui").join("manager.sock")
        );
        assert_eq!(
            project_runtime.join("clipcat-gui/tray.lock"),
            project_runtime.join("clipcat-gui").join("tray.lock")
        );

        // Legacy paths (fallback/migration only)
        assert_eq!(cache.join("clipcatd-history"), cache.join(crate::DAEMON_HISTORY_FILE_NAME));
        assert_eq!(project_runtime.join("grpc.sock"), project_runtime.join("grpc.sock"));
        assert_eq!(
            runtime.join("clipcatd.pid"),
            runtime.join(format!("{}.pid", crate::DAEMON_PROGRAM_NAME))
        );

        // Show concrete example values (visible with --nocapture).
        println!("config={}", config.display());
        println!("cache={}", cache.display());
        println!("data={}", data.display());
        println!("state={}", state.display());
        println!("runtime={}", runtime.display());
        println!("project_runtime={}", project_runtime.display());
    }

    #[test]
    fn daemon_default_paths_use_program_scoped_layout() {
        assert_eq!(
            daemon_history_file_path(),
            program_state_dir(crate::DAEMON_PROGRAM_NAME).join("history")
        );
        assert_eq!(
            legacy_daemon_history_file_path(),
            PROJECT_CACHE_DIR.join(crate::DAEMON_HISTORY_FILE_NAME)
        );
        assert_eq!(
            daemon_grpc_socket_path(),
            program_runtime_dir(crate::DAEMON_PROGRAM_NAME).join("grpc.sock")
        );
        assert_eq!(
            daemon_pid_file_path(),
            program_runtime_dir(crate::DAEMON_PROGRAM_NAME).join("pid")
        );
        assert_eq!(
            daemon_snippets_dir(),
            program_data_dir(crate::DAEMON_PROGRAM_NAME).join("snippets")
        );
        assert_eq!(
            legacy_daemon_grpc_socket_path(),
            super::project_runtime_dir().join("grpc.sock")
        );
        assert_eq!(
            legacy_daemon_pid_file_path(),
            super::runtime_dir().join(format!("{}.pid", crate::DAEMON_PROGRAM_NAME))
        );
    }
}

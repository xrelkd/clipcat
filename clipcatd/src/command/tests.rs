use std::{
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, ExitStatus},
    time::{Duration, Instant},
};

use clap::Parser;

use super::{
    Cli, Commands, ConfigCommand, PidFile, existing_clipcatd_pid, init_config_file,
    is_running_clipcatd, pid_file_candidates_for, terminate_instance,
};

const FAKE_DAEMON_ENV: &str = "CLIPCATD_TEST_FAKE_DAEMON";
const FAKE_DAEMON_READY_FILE_ENV: &str = "CLIPCATD_TEST_FAKE_DAEMON_READY_FILE";
const FAKE_DAEMON_TEST: &str = "command::tests::fake_daemon_process";
const FAKE_DAEMON_READY_TIMEOUT: Duration = Duration::from_secs(5);

/// Runs the current test binary as a child process named `clipcatd-<hash>`,
/// whose `/proc/<pid>/cmdline` satisfies `is_running_clipcatd`.
struct FakeDaemon(Child);

impl FakeDaemon {
    fn spawn(arg0: Option<&str>, ready_file: &Path) -> Self {
        let mut cmd = Command::new(std::env::current_exe().expect("current exe"));
        let _unused = cmd
            .arg("--exact")
            .arg(FAKE_DAEMON_TEST)
            .env(FAKE_DAEMON_ENV, "1")
            .env(FAKE_DAEMON_READY_FILE_ENV, ready_file);
        if let Some(arg0) = arg0 {
            let _unused = cmd.arg0(arg0);
        }
        let daemon = Self(cmd.spawn().expect("spawn fake daemon"));
        wait_for_ready_file(ready_file);
        daemon
    }

    fn pid(&self) -> libc::pid_t { libc::pid_t::try_from(self.0.id()).expect("pid fits") }

    fn wait(&mut self) -> ExitStatus { self.0.wait().expect("wait fake daemon") }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        let _unused = self.0.kill();
        let _unused = self.0.wait();
    }
}

fn wait_for_ready_file(path: &Path) {
    let deadline = Instant::now() + FAKE_DAEMON_READY_TIMEOUT;
    while !path.exists() {
        assert!(Instant::now() < deadline, "fake daemon did not become ready: {}", path.display());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Helper test: with `FAKE_DAEMON_ENV` set, stays alive until signalled.
#[test]
fn fake_daemon_process() {
    if std::env::var_os(FAKE_DAEMON_ENV).is_some() {
        if let Some(ready_file) = std::env::var_os(FAKE_DAEMON_READY_FILE_ENV) {
            std::fs::write(ready_file, b"ready").expect("write fake daemon ready file");
        }
        loop {
            std::thread::park();
        }
    }
}

#[test]
fn stale_pid_file_is_removed() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = PidFile::from(dir.path().join("clipcatd.pid"));
    let stale_pid = libc::pid_t::MAX;
    std::fs::write(pid_file.path(), stale_pid.to_string()).expect("write pid file");

    assert!(!is_running_clipcatd(stale_pid));
    assert_eq!(existing_clipcatd_pid(&pid_file).expect("check pid file"), None);
    assert!(!pid_file.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn unrelated_live_process_is_not_terminated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pid_file = PidFile::from(dir.path().join("clipcatd.pid"));
    let mut daemon = FakeDaemon::spawn(Some("unrelated-process"), &dir.path().join("ready"));
    let pid = daemon.pid();
    std::fs::write(pid_file.path(), pid.to_string()).expect("write pid file");

    assert_eq!(existing_clipcatd_pid(&pid_file).expect("check pid file"), None);
    assert!(!pid_file.exists());
    assert_eq!(daemon.0.try_wait().expect("wait"), None);
}

#[test]
fn pid_file_candidates_include_legacy_only_for_new_default() {
    let new_default = std::path::PathBuf::from("/run/user/2049/clipcat/clipcatd/pid");
    let legacy = std::path::PathBuf::from("/run/user/2049/clipcatd.pid");

    let candidates = pid_file_candidates_for(&new_default, &new_default, &legacy);
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].path(), new_default.as_path());
    assert_eq!(candidates[1].path(), legacy.as_path());

    let custom = std::path::PathBuf::from("/tmp/custom.pid");
    let candidates = pid_file_candidates_for(&custom, &new_default, &legacy);
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].path(), custom.as_path());
}

#[test]
fn terminate_instance_kills_previous_clipcatd_and_removes_pid_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut daemon = FakeDaemon::spawn(None, &dir.path().join("ready"));
    let pid = daemon.pid();
    let pid_file = PidFile::from(dir.path().join("clipcatd.pid"));
    std::fs::write(pid_file.path(), pid.to_string()).expect("write pid file");

    assert!(is_running_clipcatd(pid));
    assert_eq!(existing_clipcatd_pid(&pid_file).expect("check pid file"), Some(pid));
    terminate_instance(pid, &pid_file).expect("terminate instance");

    assert!(!pid_file.exists());
    assert!(!daemon.wait().success());
}

#[test]
fn parse_config_show() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "show"]).unwrap();
    assert!(matches!(cli.subcommand, Some(Commands::Config { command: ConfigCommand::Show })));
}

#[test]
fn parse_config_default() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "default"]).unwrap();
    assert!(matches!(
        cli.subcommand,
        Some(Commands::Config { command: ConfigCommand::DefaultTemplate })
    ));
}

#[test]
fn parse_config_cat() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "cat"]).unwrap();
    assert!(matches!(cli.subcommand, Some(Commands::Config { command: ConfigCommand::Cat })));
}

#[test]
fn parse_config_path() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "path"]).unwrap();
    assert!(matches!(cli.subcommand, Some(Commands::Config { command: ConfigCommand::Path })));
}

#[test]
fn parse_config_init_force() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "init", "--force"]).unwrap();
    assert!(matches!(
        cli.subcommand,
        Some(Commands::Config { command: ConfigCommand::Init { force: true } })
    ));
}

#[test]
fn parse_config_check() {
    let cli = Cli::try_parse_from(["clipcatd", "config", "check"]).unwrap();
    assert!(matches!(cli.subcommand, Some(Commands::Config { command: ConfigCommand::Check })));
}

#[test]
fn init_config_file_creates_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    init_config_file(&path, false).unwrap();
    let content = std::fs::read(&path).unwrap();
    assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
}

#[test]
fn init_config_file_refuses_overwrite_without_force() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("clipcatd.toml");
    std::fs::write(&path, b"old").unwrap();
    let err = init_config_file(&path, false).unwrap_err();
    assert!(err.to_string().contains("already exists"));
}

#[test]
fn init_config_file_replaces_symlink() {
    let dir = tempfile::tempdir().expect("tempdir");
    let target = dir.path().join("target.toml");
    std::fs::write(&target, b"old").unwrap();
    let link = dir.path().join("clipcatd.toml");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    init_config_file(&link, true).unwrap();
    assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    let content = std::fs::read(&link).unwrap();
    assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
}

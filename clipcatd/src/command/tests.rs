use std::{
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus},
};

use clap::Parser;

use super::{
    Cli, Commands, ConfigCommand, PidFile, existing_clipcatd_pid, init_config_file,
    is_running_clipcatd, terminate_instance,
};

const FAKE_DAEMON_ENV: &str = "CLIPCATD_TEST_FAKE_DAEMON";
const FAKE_DAEMON_TEST: &str = "command::tests::fake_daemon_process";

/// Runs the current test binary as a child process named `clipcatd-<hash>`,
/// whose `/proc/<pid>/cmdline` satisfies `is_running_clipcatd`.
struct FakeDaemon(Child);

impl FakeDaemon {
    fn spawn(arg0: Option<&str>) -> Self {
        let mut cmd = Command::new(std::env::current_exe().expect("current exe"));
        let _unused = cmd.arg("--exact").arg(FAKE_DAEMON_TEST).env(FAKE_DAEMON_ENV, "1");
        if let Some(arg0) = arg0 {
            let _unused = cmd.arg0(arg0);
        }
        Self(cmd.spawn().expect("spawn fake daemon"))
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

/// Helper test: with `FAKE_DAEMON_ENV` set, stays alive until signalled.
#[test]
fn fake_daemon_process() {
    if std::env::var_os(FAKE_DAEMON_ENV).is_some() {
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
    let mut daemon = FakeDaemon::spawn(Some("unrelated-process"));
    let pid = daemon.pid();
    std::fs::write(pid_file.path(), pid.to_string()).expect("write pid file");

    assert_eq!(existing_clipcatd_pid(&pid_file).expect("check pid file"), None);
    assert!(!pid_file.exists());
    assert_eq!(daemon.0.try_wait().expect("wait"), None);
}

#[test]
fn terminate_instance_kills_previous_clipcatd_and_removes_pid_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut daemon = FakeDaemon::spawn(None);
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

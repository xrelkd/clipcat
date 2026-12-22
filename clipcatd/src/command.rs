use std::{io::Write, net::IpAddr, path::PathBuf, time::Duration};

use clap::{CommandFactory, Parser, Subcommand};
use snafu::ResultExt;
use tokio::runtime::Runtime;

use crate::{
    config::{self, Config},
    error,
    error::Error,
    pid_file::PidFile,
    shadow,
};

#[derive(Parser)]
#[command(
    name = clipcat_base::DAEMON_PROGRAM_NAME,
    author,
    version,
    long_version = shadow::CLAP_LONG_VERSION,
    about,
    long_about = None
)]
pub struct Cli {
    #[clap(subcommand)]
    subcommand: Option<Commands>,

    #[clap(long = "no-daemon", help = "Do not run as daemon")]
    no_daemon: bool,

    #[clap(long = "replace", short = 'r', help = "Try to replace existing daemon")]
    replace: bool,

    #[clap(
        long = "config",
        short = 'c',
        env = "CLIPCATD_CONFIG_FILE_PATH",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[clap(
        long = "history-file",
        env = "CLIPCATD_HISTORY_FILE_PATH",
        help = "Specify a history file"
    )]
    history_file_path: Option<PathBuf>,

    #[clap(long = "grpc-host", env = "CLIPCATD_GRPC_HOST", help = "Specify gRPC host address")]
    grpc_host: Option<IpAddr>,

    #[clap(long = "grpc-port", env = "CLIPCATD_GRPC_PORT", help = "Specify gRPC port number")]
    grpc_port: Option<u16>,

    #[clap(
        long = "grpc-socket-path",
        env = "CLIPCATD_GRPC_SOCKET_PATH",
        help = "Specify gRPC local socket path"
    )]
    grpc_socket_path: Option<PathBuf>,
}

#[derive(Clone, Subcommand)]
pub enum Commands {
    #[clap(about = "Print version information")]
    Version,

    #[clap(about = "Output shell completion code for the specified shell (bash, zsh, fish)")]
    Completions { shell: clap_complete::Shell },

    #[clap(about = "Manage configuration file")]
    Config {
        #[clap(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Clone, Subcommand)]
pub enum ConfigCommand {
    #[clap(about = "Print the built-in default configuration template")]
    Show,

    #[clap(about = "Print the resolved configuration file path")]
    Path,

    #[clap(about = "Validate the configuration file")]
    Check,

    #[clap(about = "Write the default configuration file")]
    Init {
        #[clap(long, help = "Overwrite existing file")]
        force: bool,
    },
}

impl Default for Cli {
    #[inline]
    fn default() -> Self { Self::parse() }
}

impl Cli {
    pub fn run(self) -> Result<(), Error> {
        match self.subcommand {
            Some(Commands::Version) => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                Ok(())
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                clap_complete::generate(shell, &mut app, bin_name, &mut std::io::stdout());
                Ok(())
            }
            Some(Commands::Config { command }) => match command {
                ConfigCommand::Show => {
                    std::io::stdout()
                        .write_all(config::DEFAULT_CONFIG_TOML)
                        .context(error::WriteStdoutSnafu)?;
                    Ok(())
                }
                ConfigCommand::Path => {
                    let path = self
                        .config_file
                        .as_ref()
                        .map_or_else(Config::search_config_file_path, Clone::clone);
                    std::io::stdout()
                        .write_all(format!("{}\n", path.display()).as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                    Ok(())
                }
                ConfigCommand::Check => {
                    let path = self
                        .config_file
                        .as_ref()
                        .map_or_else(Config::search_config_file_path, Clone::clone);
                    let report = config::validate_file(&path)?;
                    let mut out = std::io::stdout();
                    for line in report.lines() {
                        out.write_all(line.as_bytes()).context(error::WriteStdoutSnafu)?;
                        out.write_all(b"\n").context(error::WriteStdoutSnafu)?;
                    }
                    if report.has_errors() {
                        return Err(Error::ConfigValidation {
                            filename: path,
                            errors: report.error_count(),
                        });
                    }
                    Ok(())
                }
                ConfigCommand::Init { force } => {
                    let path =
                        self.config_file.as_ref().map_or_else(Config::default_path, Clone::clone);
                    init_config_file(&path, force)?;
                    std::io::stdout()
                        .write_all(
                            format!("Configuration file written to {}\n", path.display())
                                .as_bytes(),
                        )
                        .context(error::WriteStdoutSnafu)?;
                    Ok(())
                }
            },
            None => {
                let config = self.load_config()?;
                run_clipcatd(config, self.replace)
            }
        }
    }

    fn load_config(&self) -> Result<Config, Error> {
        let (config_file, explicit) = self.config_file.as_ref().map_or_else(
            || (Config::search_config_file_path(), false),
            |path| (path.clone(), true),
        );

        let mut config = match Config::load(&config_file) {
            Ok(config) => config,
            Err(err) => {
                if !explicit && err.is_not_found() {
                    let config = Config::default();
                    config.log.registry();
                    tracing::warn!(
                        "Config file {} not found, using built-in defaults. Run `clipcatd config \
                         init` to create one.",
                        config_file.display()
                    );
                    eprintln!(
                        "Warning: config file {} not found, using built-in defaults. Run \
                         `clipcatd config init` to create one.",
                        config_file.display()
                    );
                    config
                } else {
                    return Err(err.into());
                }
            }
        };

        config.daemonize = !self.no_daemon;

        if let Some(history_file_path) = &self.history_file_path {
            config.history_file_path.clone_from(history_file_path);
        }

        if let Some(host) = self.grpc_host {
            config.grpc.enable_http = true;
            config.grpc.host = host;
        }

        if let Some(port) = self.grpc_port {
            config.grpc.port = port;
        }

        if let Some(path) = &self.grpc_socket_path {
            config.grpc.enable_local_socket = true;
            config.grpc.local_socket.clone_from(path);
        }

        if !config.grpc.enable_http && !config.grpc.enable_local_socket {
            tracing::warn!(
                "gRPC over HTTP and gRPC over local socket are disabled, force enable gRPC over \
                 local socket",
            );
            config.grpc.enable_local_socket = true;
            config.grpc.local_socket = clipcat_base::config::default_unix_domain_socket();
        }

        Ok(config)
    }
}

fn init_config_file(path: &std::path::Path, force: bool) -> Result<(), Error> {
    if path.exists() && !force {
        return Err(Error::ConfigFileExists { filename: path.to_path_buf() });
    }

    if let Ok(metadata) = std::fs::symlink_metadata(path)
        && metadata.file_type().is_symlink()
    {
        eprintln!(
            "Warning: removing existing symlink {} before writing config file.",
            path.display()
        );
        std::fs::remove_file(path)
            .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    }
    std::fs::write(path, config::DEFAULT_CONFIG_TOML)
        .context(error::InitConfigSnafu { filename: path.to_path_buf() })?;
    Ok(())
}

fn run_clipcatd(config: Config, replace: bool) -> Result<(), Error> {
    let pid_file = PidFile::from(config.pid_file.clone());
    if pid_file.exists() {
        let pid = pid_file.try_load()?;
        if replace {
            if let Err(err) = kill_other(pid) {
                tracing::warn!(
                    "Error occurs while trying to terminate another instance, error: {err}"
                );
            }

            let polling_interval = Duration::from_millis(200);
            while pid_file.exists() {
                tracing::warn!(
                    "PID file `{path}` exists, another instance (PID: {pid}) is still running, \
                     sleep for {dur}ms",
                    path = pid_file.path().display(),
                    dur = polling_interval.as_millis()
                );
                // sleep for a while
                std::thread::sleep(polling_interval);
            }
        } else {
            tracing::warn!(
                "Another instance (PID: {pid}) is running, please terminate `{pid}` first"
            );
            return Ok(());
        }
    }

    if config.daemonize {
        daemonize::Daemonize::new().pid_file(pid_file.path()).start()?;
    } else {
        pid_file.create()?;
    }

    let config = clipcat_server::Config::from(config);

    tracing::info!(
        "{} is initializing, pid: {}",
        clipcat_base::DAEMON_PROGRAM_NAME,
        std::process::id()
    );

    tracing::info!("Initializing Tokio runtime");

    let exit_status = match Runtime::new().context(error::InitializeTokioRuntimeSnafu) {
        Ok(runtime) => {
            runtime.block_on(clipcat_server::serve_with_shutdown(config)).map_err(Error::from)
        }
        Err(err) => Err(err),
    };

    if let Err(err) = pid_file.remove() {
        tracing::error!("{err}");
    }

    tracing::info!("{} is shutdown", clipcat_base::DAEMON_PROGRAM_NAME);
    exit_status
}

#[expect(unsafe_code, reason = "Process signal requires unsafe syscall")]
#[inline]
fn kill_other(pid: libc::pid_t) -> Result<(), Error> {
    tracing::info!("Try to terminate another instance (PID: {pid})");
    let ret = unsafe { libc::kill(pid, libc::SIGTERM) };
    if ret != 0 {
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => {
                tracing::warn!("Previous instance (PID: {pid}) did not remove its PID file");
            }
            _ => return Err(Error::SendSignalTermination { pid }),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Commands, ConfigCommand, init_config_file};

    #[test]
    fn parse_config_show() {
        let cli = Cli::try_parse_from(["clipcatd", "config", "show"]).unwrap();
        assert!(matches!(cli.subcommand, Some(Commands::Config { command: ConfigCommand::Show })));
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
        let dir = std::env::temp_dir().join("clipcatd-test-init-creates");
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clipcatd.toml");
        init_config_file(&path, false).unwrap();
        let content = std::fs::read(&path).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn init_config_file_refuses_overwrite_without_force() {
        let dir = std::env::temp_dir().join("clipcatd-test-init-noforce");
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clipcatd.toml");
        std::fs::write(&path, b"old").unwrap();
        let err = init_config_file(&path, false).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn init_config_file_replaces_symlink() {
        let dir = std::env::temp_dir().join("clipcatd-test-init-symlink");
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.toml");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.join("clipcatd.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        init_config_file(&link, true).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let content = std::fs::read(&link).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
        drop(std::fs::remove_dir_all(&dir));
    }
}

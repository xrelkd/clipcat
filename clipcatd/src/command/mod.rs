#[cfg(test)]
mod tests;

use std::{
    io::Write,
    net::IpAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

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

const REPLACE_POLL_INTERVAL: Duration = Duration::from_millis(200);
const REPLACE_SIGTERM_TIMEOUT: Duration = Duration::from_secs(15);
const REPLACE_SIGKILL_TIMEOUT: Duration = Duration::from_secs(3);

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

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },

    #[clap(about = "Manage configuration file")]
    Config {
        #[clap(subcommand)]
        command: ConfigCommand,
    },
}

#[derive(Clone, Subcommand)]
pub enum ConfigCommand {
    #[clap(about = "Print the current effective configuration")]
    Show,

    #[clap(about = "Print the raw configuration file contents")]
    Cat,

    #[clap(name = "default", about = "Print the built-in default configuration template")]
    DefaultTemplate,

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
        match &self.subcommand {
            Some(Commands::Version) => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                Ok(())
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                Ok(())
            }
            Some(Commands::Config { command }) => match command {
                ConfigCommand::Show => {
                    let config = self.load_config()?;
                    let toml =
                        toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
                    std::io::stdout()
                        .write_all(toml.as_bytes())
                        .context(error::WriteStdoutSnafu)?;
                    Ok(())
                }
                ConfigCommand::Cat => {
                    let path = self
                        .config_file
                        .as_ref()
                        .map_or_else(Config::search_config_file_path, Clone::clone);
                    let data = std::fs::read(&path)
                        .context(error::ReadConfigFileSnafu { filename: path })?;
                    std::io::stdout().write_all(&data).context(error::WriteStdoutSnafu)?;
                    if !data.ends_with(b"\n") {
                        std::io::stdout().write_all(b"\n").context(error::WriteStdoutSnafu)?;
                    }
                    Ok(())
                }
                ConfigCommand::DefaultTemplate => {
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
                    init_config_file(&path, *force)?;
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

fn pid_file_candidates_for(
    configured: &std::path::Path,
    new_default: &std::path::Path,
    legacy_default: &std::path::Path,
) -> Vec<PidFile> {
    let mut candidates = vec![PidFile::from(configured.to_path_buf())];
    if configured == new_default && legacy_default != configured {
        candidates.push(PidFile::from(legacy_default.to_path_buf()));
    }
    candidates
}

fn pid_file_candidates(configured: &PidFile) -> Vec<PidFile> {
    pid_file_candidates_for(
        configured.path(),
        &clipcat_base::paths::daemon_pid_file_path(),
        &clipcat_base::paths::legacy_daemon_pid_file_path(),
    )
}

fn find_existing_clipcatd_pid(configured: &PidFile) -> Result<Option<(i32, PidFile)>, Error> {
    for pid_file in pid_file_candidates(configured) {
        if let Some(pid) = existing_clipcatd_pid(&pid_file)? {
            return Ok(Some((pid, pid_file)));
        }
    }
    Ok(None)
}

fn run_clipcatd(config: Config, replace: bool) -> Result<(), Error> {
    let pid_file = PidFile::from(config.pid_file.clone());
    if let Some((pid, stale_pid_file)) = find_existing_clipcatd_pid(&pid_file)? {
        if !replace {
            tracing::warn!(
                "Another instance (PID: {pid}) is running, please terminate `{pid}` first"
            );
            return Ok(());
        }
        terminate_instance(pid, &stale_pid_file)?;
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

fn existing_clipcatd_pid(pid_file: &PidFile) -> Result<Option<libc::pid_t>, Error> {
    if !pid_file.exists() {
        return Ok(None);
    }

    let pid = pid_file.try_load()?;
    if is_running_clipcatd(pid) {
        return Ok(Some(pid));
    }

    tracing::warn!(
        "PID file `{path}` contains a stale PID {pid}, removing it",
        path = pid_file.path().display()
    );
    pid_file.remove()?;
    Ok(None)
}

fn terminate_instance(pid: libc::pid_t, pid_file: &PidFile) -> Result<(), Error> {
    tracing::info!("Try to terminate another instance (PID: {pid})");
    send_signal(pid, libc::SIGTERM)?;

    if wait_for_instance_exit(pid, pid_file, REPLACE_SIGTERM_TIMEOUT) {
        remove_pid_file_if_exists(pid_file)?;
        return Ok(());
    }

    tracing::warn!(
        "Previous instance (PID: {pid}) did not exit within {}s, sending SIGKILL",
        REPLACE_SIGTERM_TIMEOUT.as_secs()
    );
    send_signal(pid, libc::SIGKILL)?;

    if !wait_for_instance_exit(pid, pid_file, REPLACE_SIGKILL_TIMEOUT) {
        return Err(Error::ReplaceTimeout { pid });
    }
    remove_pid_file_if_exists(pid_file)
}

fn wait_for_instance_exit(pid: libc::pid_t, pid_file: &PidFile, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if !is_running_clipcatd(pid) {
            return true;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return false;
        }
        tracing::warn!(
            "PID file `{path}` exists, another instance (PID: {pid}) is still running, sleep for \
             {dur}ms",
            path = pid_file.path().display(),
            dur = REPLACE_POLL_INTERVAL.as_millis()
        );
        std::thread::sleep(REPLACE_POLL_INTERVAL.min(remaining));
    }
}

fn remove_pid_file_if_exists(pid_file: &PidFile) -> Result<(), Error> {
    if pid_file.exists() {
        pid_file.remove()?;
    }
    Ok(())
}

#[expect(unsafe_code, reason = "Process signal requires unsafe syscall")]
#[inline]
fn send_signal(pid: libc::pid_t, signal: libc::c_int) -> Result<(), Error> {
    let ret = unsafe { libc::kill(pid, signal) };
    if ret != 0 {
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => {
                tracing::warn!("Previous instance (PID: {pid}) does not exist");
            }
            _ => return Err(Error::SendSignal { pid, signal }),
        }
    }
    Ok(())
}

#[expect(unsafe_code, reason = "Process liveness check requires unsafe syscall")]
#[inline]
fn is_process_alive(pid: libc::pid_t) -> bool {
    if pid <= 0 {
        return false;
    }
    let ret = unsafe { libc::kill(pid, 0) };
    ret == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn is_running_clipcatd(pid: libc::pid_t) -> bool {
    if !is_process_alive(pid) {
        return false;
    }

    #[cfg(target_os = "linux")]
    {
        let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some(after_comm) = stat.rsplit_once(')').map(|(_, rest)| rest) else {
            return false;
        };
        if after_comm.split_whitespace().next() == Some("Z") {
            return false;
        }

        let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        cmdline.split(|&byte| byte == 0).take(2).enumerate().any(|(index, arg)| {
            (index == 0 || arg.starts_with(b"/"))
                && std::str::from_utf8(arg)
                    .ok()
                    .and_then(|arg| std::path::Path::new(arg).file_name())
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(clipcat_base::DAEMON_PROGRAM_NAME))
        })
    }

    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

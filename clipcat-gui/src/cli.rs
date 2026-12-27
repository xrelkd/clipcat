use std::{io::Write, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use snafu::ResultExt;

use crate::{
    config::{self, Config, DaemonAutostart},
    daemon,
    error::{self, Error},
    manager, shadow,
    single_instance::SingleInstance,
    tray,
};

pub const TRAY_SUBCOMMAND: &str = "tray";
pub const MANAGER_SUBCOMMAND: &str = "manager";

#[derive(Parser)]
#[command(
    name = clipcat_base::GUI_PROGRAM_NAME,
    author,
    version,
    long_version = shadow::CLAP_LONG_VERSION,
    about,
    long_about = None
)]
pub struct Cli {
    #[command(subcommand)]
    commands: Option<Commands>,

    #[arg(
        long = "config",
        short = 'c',
        env = "CLIPCAT_GUI_CONFIG_FILE_PATH",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[arg(long = "log-level", env = "CLIPCAT_GUI_LOG_LEVEL", help = "Specify a log level")]
    log_level: Option<tracing::Level>,
}

#[derive(Subcommand)]
enum Commands {
    #[clap(about = "Print version information")]
    Version {
        #[clap(long = "client", help = "If true, shows client version only (no server required).")]
        client: bool,
    },

    #[clap(about = "Output shell completion code for the specified shell (bash, elvish, fish, \
                    powershell, zsh, nushell)")]
    Completions { shell: clipcat_cli::completions::Shell },

    #[clap(name = TRAY_SUBCOMMAND, alias = "systray", about = "Run system tray (default)")]
    Tray {
        #[arg(
            long = "autostart-daemon",
            value_enum,
            value_name = "MODE",
            help = "Auto-start clipcatd when no daemon is reachable (overrides config)"
        )]
        autostart_daemon: Option<DaemonAutostart>,
    },

    #[clap(name = MANAGER_SUBCOMMAND, about = "Open clipboard manager window")]
    Manager {
        #[arg(
            long = "page",
            value_enum,
            default_value_t = ManagerPage::Clips,
            help = "Open manager on a specific page"
        )]
        page: ManagerPage,
    },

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

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    clap::ValueEnum,
    serde::Deserialize,
    serde::Serialize,
)]
pub enum ManagerPage {
    #[default]
    Clips,
    Status,
    About,
}

impl ManagerPage {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clips => "clips",
            Self::Status => "status",
            Self::About => "about",
        }
    }
}

impl Cli {
    /// Runs the GUI application.
    ///
    /// # Errors
    ///
    /// Returns an error if configuration serialization, I/O, runtime
    /// initialization, or UI startup fails.
    pub fn run(self) -> Result<(), Error> {
        let Self { commands, config_file, log_level } = self;

        match &commands {
            Some(Commands::Version { .. }) => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                return Ok(());
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                shell.generate(&mut app, &bin_name, &mut std::io::stdout());
                return Ok(());
            }
            Some(Commands::Config { command }) => {
                return run_config_command(command, config_file, log_level);
            }
            _ => {}
        }

        if let Some(Commands::Manager { page }) = commands {
            if try_activate_running_manager(page)? {
                return Ok(());
            }

            let _instance = SingleInstance::try_acquire("manager")?;
            let config_file_path =
                config_file.clone().unwrap_or_else(Config::search_config_file_path);
            let config = load_config(config_file, log_level)?;
            config.log.registry();
            let runtime =
                tokio::runtime::Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
            let _runtime_guard = runtime.enter();
            manager::run(
                runtime.handle(),
                manager::RunOptions {
                    daemon: daemon::ClientConfig::from(&config),
                    save_dialog_backends: config.manager.save_dialog_backends.clone(),
                    font: config.manager.font.clone(),
                    combine_separator: config.manager.resolved_combine_separator(),
                    page,
                    server_endpoint: config.daemon.endpoint.to_string(),
                    config_file: config_file_path.display().to_string(),
                },
            )?;
            return Ok(());
        }

        let tray_autostart_override = match commands {
            Some(Commands::Tray { autostart_daemon }) => autostart_daemon,
            _ => None,
        };

        let _instance = SingleInstance::try_acquire("tray")?;
        let config = load_config(config_file, log_level)?;
        config.log.registry();
        run_tray_mode(&config, tray_autostart_override)
    }
}

impl Default for Cli {
    fn default() -> Self { Self::parse() }
}

fn run_config_command(
    command: &ConfigCommand,
    config_file: Option<PathBuf>,
    log_level: Option<tracing::Level>,
) -> Result<(), Error> {
    match command {
        ConfigCommand::Show => {
            let config = load_config(config_file, log_level)?;
            let toml = toml::to_string_pretty(&config).context(error::SerializeConfigSnafu)?;
            std::io::stdout().write_all(toml.as_bytes()).context(error::WriteStdoutSnafu)?;
        }
        ConfigCommand::Cat => {
            let path =
                config_file.as_ref().map_or_else(Config::search_config_file_path, Clone::clone);
            let data =
                std::fs::read(&path).context(error::ReadConfigFileSnafu { filename: path })?;
            std::io::stdout().write_all(&data).context(error::WriteStdoutSnafu)?;
            if !data.ends_with(b"\n") {
                std::io::stdout().write_all(b"\n").context(error::WriteStdoutSnafu)?;
            }
        }
        ConfigCommand::DefaultTemplate => {
            std::io::stdout()
                .write_all(config::DEFAULT_CONFIG_TOML)
                .context(error::WriteStdoutSnafu)?;
        }
        ConfigCommand::Path => {
            let path =
                config_file.as_ref().map_or_else(Config::search_config_file_path, Clone::clone);
            std::io::stdout()
                .write_all(format!("{}\n", path.display()).as_bytes())
                .context(error::WriteStdoutSnafu)?;
        }
        ConfigCommand::Check => {
            let path =
                config_file.as_ref().map_or_else(Config::search_config_file_path, Clone::clone);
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
        }
        ConfigCommand::Init { force } => {
            let path = config_file.as_ref().map_or_else(Config::default_path, Clone::clone);
            init_config_file(&path, *force)?;
            std::io::stdout()
                .write_all(format!("Configuration file written to {}\n", path.display()).as_bytes())
                .context(error::WriteStdoutSnafu)?;
        }
    }
    Ok(())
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
            .context(error::InitializeConfigSnafu { filename: path.to_path_buf() })?;
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .context(error::InitializeConfigSnafu { filename: path.to_path_buf() })?;
    }
    std::fs::write(path, config::DEFAULT_CONFIG_TOML)
        .context(error::InitializeConfigSnafu { filename: path.to_path_buf() })?;
    Ok(())
}

fn load_config(
    config_file: Option<PathBuf>,
    log_level: Option<tracing::Level>,
) -> Result<Config, Error> {
    let (config_path, explicit) =
        config_file.map_or_else(|| (Config::search_config_file_path(), false), |path| (path, true));

    let mut config = match Config::load(&config_path) {
        Ok(config) => config,
        Err(err) => {
            if !explicit && err.is_not_found() {
                eprintln!(
                    "Warning: config file {} not found, using built-in defaults. Run `clipcat-gui \
                     config init` to create one.",
                    config_path.display()
                );
                Config::default()
            } else {
                return Err(Error::Config { source: err });
            }
        }
    };

    if let Some(log_level) = log_level {
        config.log.level = log_level;
    }

    Ok(config)
}

fn run_tray_mode(
    config: &Config,
    autostart_override: Option<DaemonAutostart>,
) -> Result<(), Error> {
    let mut tray_config = tray::Config::from(config);
    if let Some(autostart) = autostart_override {
        tray_config.autostart_daemon = autostart;
    }
    let runtime = tokio::runtime::Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
    runtime.block_on(run_tray(tray_config))?;
    Ok(())
}

#[cfg(target_os = "linux")]
async fn run_tray(config: tray::Config) -> Result<(), Error> {
    let backend = crate::platform::linux::tray::LinuxTrayBackend::new(&config);
    tray::run(config, backend).await.map_err(Error::from)
}

#[cfg(not(target_os = "linux"))]
async fn run_tray(_config: tray::Config) -> Result<(), Error> {
    Err(Error::UnsupportedPlatform { feature: "tray mode" })
}

fn try_activate_running_manager(page: ManagerPage) -> Result<bool, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(error::InitializeTokioRuntimeSnafu)?;
    match runtime.block_on(manager::control::send_show_page(page)) {
        Ok(()) => Ok(true),
        Err(manager::control::Error::ConnectSocket { .. }) => Ok(false),
        Err(err) => {
            tracing::warn!("Failed to activate running manager instance: {err}");
            Ok(false)
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::{Cli, Commands, ConfigCommand, init_config_file};

    #[test]
    fn parse_config_show() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "show"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Show })));
    }

    #[test]
    fn parse_config_default() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "default"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::DefaultTemplate })
        ));
    }

    #[test]
    fn parse_config_cat() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "cat"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Cat })));
    }

    #[test]
    fn parse_config_path() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "path"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Path })));
    }

    #[test]
    fn parse_config_init_force() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "init", "--force"]).unwrap();
        assert!(matches!(
            cli.commands,
            Some(Commands::Config { command: ConfigCommand::Init { force: true } })
        ));
    }

    #[test]
    fn parse_config_check() {
        let cli = Cli::try_parse_from(["clipcat-gui", "config", "check"]).unwrap();
        assert!(matches!(cli.commands, Some(Commands::Config { command: ConfigCommand::Check })));
    }

    #[test]
    fn parse_tray_autostart_daemon_if_needed() {
        let cli = Cli::try_parse_from(["clipcat-gui", "tray", "--autostart-daemon=if_needed"])
            .expect("parse should succeed");
        match cli.commands {
            Some(Commands::Tray { autostart_daemon }) => {
                assert_eq!(autostart_daemon, Some(crate::config::DaemonAutostart::IfNeeded));
            }
            _ => panic!("unexpected command"),
        }
    }

    #[test]
    fn parse_tray_autostart_daemon_never() {
        let cli = Cli::try_parse_from(["clipcat-gui", "tray", "--autostart-daemon=never"])
            .expect("parse should succeed");
        match cli.commands {
            Some(Commands::Tray { autostart_daemon }) => {
                assert_eq!(autostart_daemon, Some(crate::config::DaemonAutostart::Never));
            }
            _ => panic!("unexpected command"),
        }
    }

    #[test]
    fn init_config_file_replaces_symlink() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("target.toml");
        std::fs::write(&target, b"old").unwrap();
        let link = dir.path().join("clipcat-gui.toml");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        init_config_file(&link, true).unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        let content = std::fs::read(&link).unwrap();
        assert_eq!(content, crate::config::DEFAULT_CONFIG_TOML);
    }
}

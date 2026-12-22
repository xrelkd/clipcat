use std::{io::Write, path::PathBuf};

use clap::{CommandFactory, Parser, Subcommand};
use snafu::ResultExt;

use crate::{
    config::Config,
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

    #[clap(about = "Output shell completion code for the specified shell (bash, zsh, fish)")]
    Completions { shell: clap_complete::Shell },

    #[clap(about = "Output default configuration")]
    DefaultConfig,

    #[clap(name = TRAY_SUBCOMMAND, alias = "systray", about = "Run system tray (default)")]
    Tray,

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
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, clap::ValueEnum)]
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

        match commands {
            Some(Commands::Version { .. }) => {
                std::io::stdout()
                    .write_all(Self::command().render_long_version().as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                return Ok(());
            }
            Some(Commands::Completions { shell }) => {
                let mut app = Self::command();
                let bin_name = app.get_name().to_string();
                clap_complete::generate(shell, &mut app, bin_name, &mut std::io::stdout());
                return Ok(());
            }
            Some(Commands::DefaultConfig) => {
                let config_text = toml::to_string_pretty(&Config::default())
                    .context(error::SerializeConfigSnafu)?;
                std::io::stdout()
                    .write_all(config_text.as_bytes())
                    .context(error::WriteStdoutSnafu)?;
                return Ok(());
            }
            Some(Commands::Manager { page }) => {
                if try_activate_running_manager(page)? {
                    return Ok(());
                }

                let _instance = SingleInstance::try_acquire("manager")?;
                let config_file_path = config_file.unwrap_or_else(Config::search_config_file_path);
                let config = load_config(Some(config_file_path.clone()), log_level);
                config.log.registry();
                let runtime =
                    tokio::runtime::Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
                let _runtime_guard = runtime.enter();
                return manager::run(
                    runtime.handle(),
                    manager::RunOptions {
                        daemon: daemon::Config::from(&config),
                        save_dialog_backends: config.manager.save_dialog_backends.clone(),
                        font: config.manager.font.clone(),
                        page,
                        server_endpoint: config.daemon.endpoint.to_string(),
                        config_file: config_file_path.display().to_string(),
                    },
                );
            }
            Some(Commands::Tray) | None => {}
        }

        let _instance = SingleInstance::try_acquire("tray")?;
        let config = load_config(config_file, log_level);
        config.log.registry();
        let runtime = tokio::runtime::Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
        runtime.block_on(tray::run(tray::Config::from(&config)))
    }
}

impl Default for Cli {
    fn default() -> Self { Self::parse() }
}

fn load_config(config_file: Option<PathBuf>, log_level: Option<tracing::Level>) -> Config {
    let mut config =
        Config::load_or_default(config_file.unwrap_or_else(Config::search_config_file_path));
    if let Some(log_level) = log_level {
        config.log.level = log_level;
    }
    config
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

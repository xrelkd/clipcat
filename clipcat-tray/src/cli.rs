use std::{io::Write, path::PathBuf, time::Duration};

use clap::{CommandFactory, Parser, Subcommand};
use snafu::ResultExt;
use tokio::{runtime::Runtime, sync::mpsc as tokio_mpsc};

use crate::{
    backend::ClipboardBackend,
    config::Config,
    error::{self, Error},
    event::Event,
    picker, shadow,
    tray::ClipcatTray,
};

#[derive(Parser)]
#[command(
    name = clipcat_base::TRAY_PROGRAM_NAME,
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
        env = "CLIPCAT_TRAY_CONFIG_FILE_PATH",
        help = "Specify a configuration file"
    )]
    config_file: Option<PathBuf>,

    #[arg(long = "log-level", env = "CLIPCAT_TRAY_LOG_LEVEL", help = "Specify a log level")]
    log_level: Option<tracing::Level>,
}

const PICKER_SUBCOMMAND: &str = "picker";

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

    #[clap(name = PICKER_SUBCOMMAND, about = "Open clipboard picker window")]
    Picker,
}

impl Default for Cli {
    fn default() -> Self { Self::parse() }
}

impl Cli {
    /// Runs the tray application.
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
            Some(Commands::Picker) => {
                let config = load_config(config_file, log_level);
                config.log.registry();
                return picker::run(config);
            }
            None => {}
        }

        let config = load_config(config_file, log_level);
        config.log.registry();
        run_tray(config)
    }
}

fn load_config(config_file: Option<PathBuf>, log_level: Option<tracing::Level>) -> Config {
    let mut config =
        Config::load_or_default(config_file.unwrap_or_else(Config::search_config_file_path));
    if let Some(log_level) = log_level {
        config.log.level = log_level;
    }
    config
}

fn run_tray(config: Config) -> Result<(), Error> {
    let runtime = Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
    runtime.block_on(async move {
        let lifecycle_manager = sigfinn::LifecycleManager::<Error>::new();
        let _handle = lifecycle_manager
            .spawn("Tray", move |shutdown_signal| run_backend(config, shutdown_signal));

        if let Err(err) = lifecycle_manager.serve().await {
            tracing::error!("Tray service exited with error: {err}");
        }

        Ok(())
    })
}

async fn run_backend(
    config: Config,
    shutdown_signal: sigfinn::Shutdown,
) -> sigfinn::ExitStatus<Error> {
    let (event_tx, mut event_rx) = tokio_mpsc::unbounded_channel::<Event>();

    let tray = ClipcatTray {
        clips: Vec::new(),
        preview_length: config.preview_length,
        menu_length: config.menu_length,
        icon_name: config.icon_name.clone(),
        event_tx: event_tx.clone(),
    };

    let service = ksni::TrayService::new(tray);
    let handle = service.handle();
    service.spawn();

    spawn_shutdown_producer(shutdown_signal, event_tx.clone());
    spawn_tick_producer(event_tx.clone());
    drop(event_tx.send(Event::Refresh));

    let mut backend = ClipboardBackend::new(config);

    while let Some(event) = event_rx.recv().await {
        match event {
            Event::Refresh | Event::Tick => match backend.list_clips().await {
                Ok(clips) => update_state(&handle, clips),
                Err(err) => {
                    tracing::warn!("Failed to fetch clips: {err}");
                }
            },
            Event::PromoteClip { id } => match backend.promote_clip(id).await {
                Ok(()) => {
                    drop(event_tx.send(Event::Refresh));
                }
                Err(err) => {
                    tracing::warn!("Failed to promote clip {id}: {err}");
                }
            },
            Event::OpenPicker => {
                spawn_picker_process();
            }
            Event::Quit => {
                tracing::info!("Quit requested from tray menu");
                handle.shutdown();
                break;
            }
            Event::Shutdown => {
                tracing::info!("Shutdown signal received, exiting tray");
                handle.shutdown();
                break;
            }
        }
    }

    sigfinn::ExitStatus::Success
}

fn spawn_shutdown_producer(
    shutdown_signal: sigfinn::Shutdown,
    event_tx: tokio_mpsc::UnboundedSender<Event>,
) {
    drop(tokio::spawn(async move {
        shutdown_signal.await;
        drop(event_tx.send(Event::Shutdown));
    }));
}

fn spawn_tick_producer(event_tx: tokio_mpsc::UnboundedSender<Event>) {
    drop(tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let _ = interval.tick().await;
        loop {
            let _ = interval.tick().await;
            if event_tx.send(Event::Tick).is_err() {
                break;
            }
        }
    }));
}

fn update_state(handle: &ksni::Handle<ClipcatTray>, clips: Vec<clipcat_base::ClipEntryMetadata>) {
    handle.update(|tray: &mut ClipcatTray| {
        tray.clips = clips;
    });
}

fn spawn_picker_process() {
    let Ok(exe) = std::env::current_exe() else {
        tracing::warn!("Failed to resolve current executable for picker");
        return;
    };

    match tokio::process::Command::new(exe).arg(PICKER_SUBCOMMAND).spawn() {
        Ok(mut child) => {
            drop(tokio::spawn(async move {
                match child.wait().await {
                    Ok(status) if !status.success() => {
                        tracing::warn!("Picker process exited with status: {status}");
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!("Failed to wait for picker process: {err}");
                    }
                }
            }));
        }
        Err(err) => {
            tracing::warn!("Failed to spawn picker window: {err}");
        }
    }
}

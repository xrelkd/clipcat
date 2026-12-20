use std::{io::Write, path::PathBuf, process, time::Duration};

use clap::{CommandFactory, Parser, Subcommand};
use clipcat_base::ClipboardKind;
use clipcat_client::{Client, Clips};
use snafu::ResultExt;
use tokio::{runtime::Runtime, sync::mpsc as tokio_mpsc};

use crate::{
    app::PickerApp,
    command::Command,
    config::Config,
    error::{self, Error},
    shadow,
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

    #[clap(about = "Open clipboard picker window")]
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
                    .map_err(|source| Error::WriteStdout { source })?;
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
                    .map_err(|source| Error::SerializeConfig { source })?;
                std::io::stdout()
                    .write_all(config_text.as_bytes())
                    .map_err(|source| Error::WriteStdout { source })?;
                return Ok(());
            }
            Some(Commands::Picker) => {
                let config = load_config(config_file, log_level);
                config.log.registry();
                return run_picker(config);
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

fn run_picker(config: Config) -> Result<(), Error> {
    let clips = Runtime::new()
        .context(error::InitializeTokioRuntimeSnafu)?
        .block_on(async { fetch_clips_for_picker(&config).await });

    let native_options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Clipcat")
            .with_inner_size([560.0, 420.0])
            .with_visible(true),
        ..eframe::NativeOptions::default()
    };

    eframe::run_native(
        "Clipcat",
        native_options,
        Box::new(move |cc| Ok(Box::new(PickerApp::new(cc, config, clips)))),
    )
    .map_err(|err| Error::BuildUi { error: err.to_string() })
}

async fn fetch_clips_for_picker(config: &Config) -> Vec<clipcat_base::ClipEntryMetadata> {
    let Ok(client) = build_client(config).await else {
        return Vec::new();
    };
    client.list(config.preview_length).await.unwrap_or_default()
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
    let (command_tx, mut command_rx) = tokio_mpsc::unbounded_channel::<Command>();

    let tray = ClipcatTray {
        clips: Vec::new(),
        preview_length: config.preview_length,
        menu_length: config.menu_length,
        icon_name: config.icon_name.clone(),
        command_tx: command_tx.clone(),
    };

    let service = ksni::TrayService::new(tray);
    let handle = service.handle();
    service.spawn();

    let mut client: Option<Client> = None;

    drop(command_tx.send(Command::Refresh));

    let mut interval = tokio::time::interval(Duration::from_secs(5));
    let mut shutdown_signal = std::pin::pin!(shutdown_signal);
    loop {
        tokio::select! {
            () = &mut shutdown_signal => {
                tracing::info!("Shutdown signal received, exiting tray");
                handle.shutdown();
                break;
            }
            _ = interval.tick() => {
                let c = ensure_client(&config, &mut client).await;
                if let Some(c) = c
                    && let Ok(clips) = fetch_clips(c, config.preview_length).await
                {
                    update_state(&handle, clips);
                }
            }
            cmd = command_rx.recv() => {
                match cmd {
                    Some(Command::Refresh) => {
                        let c = ensure_client(&config, &mut client).await;
                        if let Some(c) = c {
                            match fetch_clips(c, config.preview_length).await {
                                Ok(clips) => update_state(&handle, clips),
                                Err(err) => {
                                    tracing::warn!("Failed to fetch clips: {err}");
                                    client = None;
                                }
                            }
                        }
                    }
                    Some(Command::Promote(id)) => {
                        let c = ensure_client(&config, &mut client).await;
                        if let Some(c) = c {
                            match c.mark(id, ClipboardKind::Clipboard).await {
                                Ok(_) => {
                                    drop(command_tx.send(Command::Refresh));
                                }
                                Err(err) => {
                                    tracing::warn!("Failed to promote clip {id}: {err}");
                                    client = None;
                                }
                            }
                        }
                    }
                    Some(Command::OpenPicker) => {
                        spawn_picker_process();
                    }
                    Some(Command::Quit) => {
                        tracing::info!("Quit requested from tray menu");
                        handle.shutdown();
                        break;
                    }
                    None => {
                        tracing::warn!("Command channel closed, exiting tray");
                        handle.shutdown();
                        break;
                    }
                }
            }
        }
    }

    sigfinn::ExitStatus::Success
}

async fn build_client(config: &Config) -> Result<Client, clipcat_client::Error> {
    Client::builder()
        .grpc_endpoint(config.server_endpoint.clone())
        .access_token(config.access_token())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await
}

async fn ensure_client<'a>(config: &Config, client: &'a mut Option<Client>) -> Option<&'a Client> {
    if client.is_none() {
        match build_client(config).await {
            Ok(c) => {
                *client = Some(c);
            }
            Err(err) => {
                tracing::warn!("Failed to connect to clipcatd: {err}");
                return None;
            }
        }
    }
    client.as_ref()
}

async fn fetch_clips(
    client: &Client,
    preview_length: usize,
) -> Result<Vec<clipcat_base::ClipEntryMetadata>, Error> {
    client.list(preview_length).await.map_err(|err| Error::ListClips { error: err.to_string() })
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

    match process::Command::new(exe).arg("picker").spawn() {
        Ok(_child) => {}
        Err(err) => {
            tracing::warn!("Failed to spawn picker window: {err}");
        }
    }
}

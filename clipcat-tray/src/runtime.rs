use std::time::Duration;

use snafu::ResultExt;
use tokio::{runtime::Runtime, sync::mpsc as tokio_mpsc};

use crate::{
    backend::ClipboardBackend,
    config::Config,
    error::{self, Error},
    event::Event,
    tray::ClipcatTray,
};

pub fn run_tray(config: Config) -> Result<(), Error> {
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

    match tokio::process::Command::new(exe).arg(crate::cli::PICKER_SUBCOMMAND).spawn() {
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

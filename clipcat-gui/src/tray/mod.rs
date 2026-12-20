mod config;
mod event;
mod menu;

use std::time::Duration;

use snafu::ResultExt;
use tokio::{runtime::Runtime, sync::mpsc as tokio_mpsc};

pub use self::config::Config;
use self::{event::Event, menu::ClipcatTray};
use crate::{
    backend::{self, ClipboardBackend},
    error::{self, Error},
};

pub fn run(config: Config) -> Result<(), Error> {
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
        preview_length: config.backend.preview_length,
        menu_length: config.menu_length,
        icon_name: config.icon_name.clone(),
        event_tx: event_tx.clone(),
    };

    let service = ksni::TrayService::new(tray);
    let handle = service.handle();
    service.spawn();

    spawn_shutdown_producer(shutdown_signal, event_tx.clone());
    spawn_subscription_producer(config.backend.clone(), event_tx.clone());
    drop(event_tx.send(Event::Refresh));

    let mut backend = ClipboardBackend::new(config.backend);

    while let Some(event) = event_rx.recv().await {
        match event {
            Event::Refresh | Event::SubscriptionDisconnected => match backend.list_clips().await {
                Ok(clips) => update_state(&handle, clips),
                Err(err) => {
                    tracing::warn!("Failed to fetch clips: {err}");
                }
            },
            Event::ClipSubscription(clip_event) => {
                apply_clip_event(&handle, clip_event);
            }
            Event::PromoteClip { id } => match backend.promote_clip(id).await {
                Ok(()) => {
                    // State will be updated by subscription Marked event /
                    // resync if needed.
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

fn spawn_subscription_producer(
    config: backend::Config,
    event_tx: tokio_mpsc::UnboundedSender<Event>,
) {
    drop(tokio::spawn(async move {
        let mut backoff = Duration::from_millis(200);
        let max_backoff = Duration::from_secs(5);
        loop {
            match subscribe_once(&config, &event_tx).await {
                Ok(()) => {
                    return;
                }
                Err(err) => {
                    tracing::warn!("Clipboard subscription disconnected: {err}");
                    if event_tx.send(Event::SubscriptionDisconnected).is_err() {
                        return;
                    }
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(max_backoff);
                }
            }
        }
    }));
}

async fn subscribe_once(
    config: &backend::Config,
    event_tx: &tokio_mpsc::UnboundedSender<Event>,
) -> Result<(), Error> {
    use clipcat_client::{Client, Clips};
    use futures::StreamExt;

    let client = Client::builder()
        .grpc_endpoint(config.server_endpoint.clone())
        .access_token(config.access_token())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await
        .context(error::ConnectDaemonSnafu)?;

    let mut stream = client
        .subscribe(config.preview_length)
        .await
        .map_err(|err| Error::SubscribeClips { error: err.to_string() })?;

    // Resync after (re)connect to avoid missing events around subscription
    // setup.
    if event_tx.send(Event::Refresh).is_err() {
        return Ok(());
    }

    while let Some(item) = stream.next().await {
        let event = item.map_err(|err| Error::SubscribeClips { error: err.to_string() })?;
        if event_tx.send(Event::ClipSubscription(event)).is_err() {
            return Ok(());
        }
    }

    Err(Error::SubscribeClips { error: String::from("subscription stream ended") })
}

fn update_state(handle: &ksni::Handle<ClipcatTray>, clips: Vec<clipcat_base::ClipEntryMetadata>) {
    handle.update(|tray: &mut ClipcatTray| {
        tray.clips = clips;
    });
}

fn apply_clip_event(handle: &ksni::Handle<ClipcatTray>, event: clipcat_client::ClipEvent) {
    handle.update(|tray: &mut ClipcatTray| match event {
        clipcat_client::ClipEvent::Inserted { metadata } => {
            tray.clips.retain(|clip| clip.id != metadata.id);
            tray.clips.insert(0, metadata);
        }
        clipcat_client::ClipEvent::Removed { id } => {
            tray.clips.retain(|clip| clip.id != id);
        }
        clipcat_client::ClipEvent::BatchRemoved { ids } => {
            tray.clips.retain(|clip| !ids.contains(&clip.id));
        }
        clipcat_client::ClipEvent::Cleared => {
            tray.clips.clear();
        }
        clipcat_client::ClipEvent::Marked { .. } => {}
        clipcat_client::ClipEvent::Replaced { old_id, new_metadata } => {
            tray.clips.retain(|clip| clip.id != old_id && clip.id != new_metadata.id);
            tray.clips.insert(0, new_metadata);
        }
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

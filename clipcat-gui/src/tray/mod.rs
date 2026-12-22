mod config;
pub mod error;
mod event;
mod menu;

use std::time::Duration;

use ksni::TrayMethods as _;
use snafu::ResultExt;
use tokio::sync::mpsc as tokio_mpsc;

pub use self::{
    config::Config,
    error::{Error, Result},
};
use self::{event::Event, menu::ClipcatTray};
use crate::{
    cli::ManagerPage,
    daemon::{
        self, Client,
        monitor::{DaemonMonitor, MonitorConfig},
    },
};

/// Runs the tray mode event loop.
///
/// # Errors
///
/// Returns an error if the tray cannot be initialized.
pub async fn run(config: Config) -> Result<()> {
    let monitor_config = MonitorConfig::from_tray_config(&config);
    let mut daemon_monitor = DaemonMonitor::ensure_running(&monitor_config).await?;
    tracing::info!("clipcatd ownership: {}", daemon_monitor.ownership().as_str());

    let (event_tx, mut event_rx) = tokio_mpsc::unbounded_channel::<Event>();

    let tray = ClipcatTray {
        clips: Vec::new(),
        preview_length: config.daemon.preview_length,
        menu_length: config.menu_length,
        event_tx: event_tx.clone(),
    };

    let handle = match tray.spawn().await.context(error::SpawnTraySnafu) {
        Ok(handle) => handle,
        Err(err) => {
            daemon_monitor.shutdown().await;
            return Err(err);
        }
    };

    spawn_shutdown_producer(event_tx.clone());
    spawn_subscription_producer(config.daemon.clone(), event_tx.clone());
    drop(event_tx.send(Event::Refresh));

    let client = Client::new(&tokio::runtime::Handle::current(), config.daemon.clone());

    while let Some(event) = event_rx.recv().await {
        match event {
            Event::Refresh | Event::SubscriptionDisconnected => match client.list().await {
                Ok(clips) => update_state(&handle, clips).await,
                Err(err) => {
                    tracing::warn!("Failed to fetch clips: {err}");
                }
            },
            Event::ClipSubscription(clip_event) => {
                apply_clip_event(&handle, clip_event).await;
            }
            Event::PromoteClip { id } => match client.promote(id).await {
                Ok(()) => {
                    // State will be updated by subscription Marked event /
                    // resync if needed.
                }
                Err(err) => {
                    tracing::warn!("Failed to promote clip {id}: {err}");
                }
            },
            Event::OpenManager { page } => {
                spawn_manager_process(page);
            }
            Event::Quit => {
                tracing::info!("Quit requested from tray menu");
                handle.shutdown().await;
                break;
            }
            Event::Shutdown => {
                tracing::info!("Shutdown signal received, exiting tray");
                handle.shutdown().await;
                break;
            }
        }
    }

    daemon_monitor.shutdown().await;
    Ok(())
}

fn spawn_shutdown_producer(event_tx: tokio_mpsc::UnboundedSender<Event>) {
    drop(tokio::spawn(async move {
        wait_for_shutdown_signal().await;
        drop(event_tx.send(Event::Shutdown));
    }));
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::warn!("Failed to listen for Ctrl+C: {err}");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                let _ = signal.recv().await;
            }
            Err(err) => {
                tracing::warn!("Failed to install SIGTERM handler: {err}");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

fn spawn_subscription_producer(
    config: daemon::ClientConfig,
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
    config: &daemon::ClientConfig,
    event_tx: &tokio_mpsc::UnboundedSender<Event>,
) -> Result<()> {
    use clipcat_client::{Client, Clips};
    use futures::StreamExt;

    let client = Client::builder()
        .grpc_endpoint(config.server_endpoint.clone())
        .access_token(config.access_token())
        .max_decoding_message_size(config.grpc_max_message_size)
        .build()
        .await
        .context(daemon::client::error::ConnectSnafu)?;

    let mut stream = client
        .subscribe(config.preview_length)
        .await
        .map_err(|err| Error::SubscribeClips { message: err.to_string() })?;

    // Resync after (re)connect to avoid missing events around subscription
    // setup.
    if event_tx.send(Event::Refresh).is_err() {
        return Ok(());
    }

    while let Some(item) = stream.next().await {
        let event = item.map_err(|err| Error::SubscribeClips { message: err.to_string() })?;
        if event_tx.send(Event::ClipSubscription(event)).is_err() {
            return Ok(());
        }
    }

    Err(Error::SubscribeClips { message: String::from("subscription stream ended") })
}

async fn update_state(
    handle: &ksni::Handle<ClipcatTray>,
    clips: Vec<clipcat_base::ClipEntryMetadata>,
) {
    let _ = handle
        .update(|tray: &mut ClipcatTray| {
            tray.clips = clips;
        })
        .await;
}

async fn apply_clip_event(handle: &ksni::Handle<ClipcatTray>, event: clipcat_client::ClipEvent) {
    let _ = handle
        .update(|tray: &mut ClipcatTray| match event {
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
        })
        .await;
}

fn spawn_manager_process(page: ManagerPage) {
    let Ok(exe) = std::env::current_exe() else {
        tracing::warn!("Failed to resolve current executable for manager");
        return;
    };

    match tokio::process::Command::new(exe)
        .arg(crate::cli::MANAGER_SUBCOMMAND)
        .arg("--page")
        .arg(page.as_str())
        .spawn()
    {
        Ok(mut child) => {
            drop(tokio::spawn(async move {
                match child.wait().await {
                    Ok(status) if !status.success() => {
                        tracing::warn!("Manager process exited with status: {status}");
                    }
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!("Failed to wait for manager process: {err}");
                    }
                }
            }));
        }
        Err(err) => {
            tracing::warn!("Failed to spawn manager window: {err}");
        }
    }
}

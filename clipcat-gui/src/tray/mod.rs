pub mod config;
pub mod error;
pub mod event;

use std::time::Duration;

use snafu::ResultExt;
use tokio::sync::mpsc as tokio_mpsc;

pub use self::{
    config::Config,
    error::{Error, Result},
    event::Event,
};
use crate::{
    cli::ManagerPage,
    daemon::{
        self, Client,
        monitor::{DaemonMonitor, MonitorConfig},
    },
};

/// Platform-specific tray backend.
pub trait Backend: Send + Sync {
    /// Backend handle type.
    type Handle: Send;

    /// Spawns the tray backend.
    fn spawn(
        &self,
        tx: tokio_mpsc::UnboundedSender<Event>,
    ) -> impl Future<Output = std::result::Result<Self::Handle, String>> + Send;

    /// Replaces the current clip list shown by the tray.
    fn set_clips(
        handle: &Self::Handle,
        clips: Vec<clipcat_base::ClipEntryMetadata>,
    ) -> impl Future<Output = ()> + Send;

    /// Applies a single clip event to the tray state.
    fn apply_event(
        handle: &Self::Handle,
        event: clipcat_client::ClipEvent,
    ) -> impl Future<Output = ()> + Send;

    /// Shuts down the tray backend.
    fn shutdown(handle: Self::Handle) -> impl Future<Output = ()> + Send;
}

/// Runs the tray mode event loop.
///
/// # Errors
///
/// Returns an error if the tray cannot be initialized.
pub async fn run<B>(config: Config, backend: B) -> Result<()>
where
    B: Backend,
{
    let monitor_config = MonitorConfig::from_tray_config(&config);
    let mut daemon_monitor = DaemonMonitor::ensure_running(&monitor_config).await?;
    tracing::info!("clipcatd ownership: {}", daemon_monitor.ownership().as_str());

    let (event_tx, mut event_rx) = tokio_mpsc::unbounded_channel::<Event>();

    let handle = match backend.spawn(event_tx.clone()).await {
        Ok(handle) => handle,
        Err(message) => {
            daemon_monitor.shutdown().await;
            return Err(Error::SpawnTray { message });
        }
    };

    spawn_shutdown_producer(event_tx.clone());
    spawn_subscription_producer(config.daemon.clone(), event_tx.clone());
    drop(event_tx.send(Event::Refresh));

    let client = Client::new(&tokio::runtime::Handle::current(), config.daemon.clone());

    while let Some(event) = event_rx.recv().await {
        match event {
            Event::Refresh | Event::SubscriptionDisconnected => match client.list().await {
                Ok(clips) => B::set_clips(&handle, clips).await,
                Err(err) => {
                    tracing::warn!("Failed to fetch clips: {err}");
                }
            },
            Event::ClipSubscription(clip_event) => {
                B::apply_event(&handle, clip_event).await;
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
                B::shutdown(handle).await;
                daemon_monitor.shutdown().await;
                return Ok(());
            }
            Event::Shutdown => {
                tracing::info!("Shutdown signal received, exiting tray");
                B::shutdown(handle).await;
                daemon_monitor.shutdown().await;
                return Ok(());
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

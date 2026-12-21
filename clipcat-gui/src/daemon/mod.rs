mod config;

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind, ClipboardWatcherState};
use clipcat_client::{Client as GrpcClient, ClipEvent, Clips, System, Watcher};
use futures::StreamExt;
use snafu::ResultExt;
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};

pub use self::config::Config;
use crate::error::{self, Error};

enum Command {
    List {
        reply: oneshot::Sender<Result<Vec<ClipEntryMetadata>, Error>>,
    },
    Get {
        id: u64,
        reply: oneshot::Sender<Result<ClipEntry, Error>>,
    },
    Promote {
        id: u64,
        reply: oneshot::Sender<Result<(), Error>>,
    },
    Remove {
        id: u64,
        reply: oneshot::Sender<Result<(), Error>>,
    },
    Update {
        id: u64,
        data: Vec<u8>,
        mime: mime::Mime,
        reply: oneshot::Sender<Result<(bool, u64), Error>>,
    },
    GetVersion {
        reply: oneshot::Sender<Result<String, Error>>,
    },
    GetWatcherState {
        reply: oneshot::Sender<Result<ClipboardWatcherState, Error>>,
    },
    GetLength {
        reply: oneshot::Sender<Result<usize, Error>>,
    },
    ToggleWatcher {
        reply: oneshot::Sender<Result<ClipboardWatcherState, Error>>,
    },
}

/// Channel-based clipboard client proxy.
///
/// The actual gRPC work runs on a Tokio runtime worker task.
#[derive(Clone, Debug)]
pub struct Client {
    tx: mpsc::UnboundedSender<Command>,
}

impl Client {
    /// Spawns a client worker on the given Tokio runtime handle.
    #[must_use]
    pub fn new(handle: &Handle, config: Config) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        drop(handle.spawn(run_worker(config, rx)));
        Self { tx }
    }

    /// Lists clips.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub async fn list(&self) -> Result<Vec<ClipEntryMetadata>, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::List { reply })?;
        rx.await.unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Lists clips, blocking the current thread until the worker replies.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn list_blocking(&self) -> Result<Vec<ClipEntryMetadata>, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::List { reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Gets a clip by ID, blocking the current thread until the worker replies.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn get_blocking(&self, id: u64) -> Result<ClipEntry, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::Get { id, reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Marks a clip as clipboard content.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub async fn promote(&self, id: u64) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::Promote { id, reply })?;
        rx.await.unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Marks a clip as clipboard content, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn promote_blocking(&self, id: u64) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::Promote { id, reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Removes a clip, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn remove_blocking(&self, id: u64) -> Result<(), Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::Remove { id, reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    /// Updates a clip, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn update_blocking(
        &self,
        id: u64,
        data: Vec<u8>,
        mime: mime::Mime,
    ) -> Result<(bool, u64), Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::Update { id, data, mime, reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    pub fn get_version_blocking(&self) -> Result<String, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::GetVersion { reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    pub fn get_watcher_state_blocking(&self) -> Result<ClipboardWatcherState, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::GetWatcherState { reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    pub fn get_length_blocking(&self) -> Result<usize, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::GetLength { reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    pub fn toggle_watcher_blocking(&self) -> Result<ClipboardWatcherState, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(Command::ToggleWatcher { reply })?;
        rx.blocking_recv().unwrap_or_else(|_| Err(worker_lost_error()))
    }

    fn send(&self, command: Command) -> Result<(), Error> {
        self.tx.send(command).map_err(|_| worker_lost_error())
    }
}

fn worker_lost_error() -> Error {
    Error::ClipboardService { error: String::from("clipboard client worker is not available") }
}

/// Spawns a background subscription task and returns a receiver for clipboard
/// events.
#[must_use]
pub fn spawn_subscription(
    handle: &Handle,
    config: Config,
    preview_length: usize,
) -> mpsc::UnboundedReceiver<ClipEvent> {
    let (tx, rx) = mpsc::unbounded_channel();
    drop(handle.spawn(run_subscription(config, preview_length, tx)));
    rx
}

async fn run_subscription(
    config: Config,
    preview_length: usize,
    tx: mpsc::UnboundedSender<ClipEvent>,
) {
    loop {
        let client = match GrpcClient::builder()
            .grpc_endpoint(config.server_endpoint.clone())
            .access_token(config.access_token())
            .max_decoding_message_size(config.grpc_max_message_size)
            .build()
            .await
        {
            Ok(client) => client,
            Err(err) => {
                tracing::warn!("Failed to connect clipboard subscription: {err}");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };

        let mut stream = match client.subscribe(preview_length).await {
            Ok(stream) => stream,
            Err(err) => {
                tracing::warn!("Failed to subscribe clipboard events: {err}");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                continue;
            }
        };

        while let Some(event) = stream.next().await {
            match event {
                Ok(event) => {
                    if tx.send(event).is_err() {
                        return;
                    }
                }
                Err(err) => {
                    tracing::warn!("Clipboard subscription error: {err}");
                    break;
                }
            }
        }

        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

async fn run_worker(config: Config, mut rx: mpsc::UnboundedReceiver<Command>) {
    let mut client: Option<GrpcClient> = None;
    while let Some(command) = rx.recv().await {
        match command {
            Command::List { reply } => {
                let result = handle_list(&config, &mut client).await;
                drop(reply.send(result));
            }
            Command::Get { id, reply } => {
                let result = handle_get(&config, &mut client, id).await;
                drop(reply.send(result));
            }
            Command::Promote { id, reply } => {
                let result = handle_promote(&config, &mut client, id).await;
                drop(reply.send(result));
            }
            Command::Remove { id, reply } => {
                let result = handle_remove(&config, &mut client, id).await;
                drop(reply.send(result));
            }
            Command::Update { id, data, mime, reply } => {
                let result = handle_update(&config, &mut client, id, data, mime).await;
                drop(reply.send(result));
            }
            Command::GetVersion { reply } => {
                let result = handle_get_version(&config, &mut client).await;
                drop(reply.send(result));
            }
            Command::GetWatcherState { reply } => {
                let result = handle_get_watcher_state(&config, &mut client).await;
                drop(reply.send(result));
            }
            Command::GetLength { reply } => {
                let result = handle_get_length(&config, &mut client).await;
                drop(reply.send(result));
            }
            Command::ToggleWatcher { reply } => {
                let result = handle_toggle_watcher(&config, &mut client).await;
                drop(reply.send(result));
            }
        }
    }
}

async fn ensure_client<'a>(
    config: &Config,
    client: &'a mut Option<GrpcClient>,
) -> Result<&'a GrpcClient, Error> {
    if client.is_none() {
        let grpc = GrpcClient::builder()
            .grpc_endpoint(config.server_endpoint.clone())
            .access_token(config.access_token())
            .max_decoding_message_size(config.grpc_max_message_size)
            .build()
            .await
            .context(error::ConnectDaemonSnafu)?;
        *client = Some(grpc);
    }
    Ok(client.as_ref().expect("client was just initialized"))
}

async fn handle_list(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<Vec<ClipEntryMetadata>, Error> {
    let preview_length = config.preview_length;
    let grpc = ensure_client(config, client).await?;
    grpc.list(preview_length).await.map_err(|err| {
        *client = None;
        Error::ListClips { error: err.to_string() }
    })
}

async fn handle_get(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<ClipEntry, Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.get(id).await.map_err(|err| {
        *client = None;
        Error::GetClip { error: err.to_string() }
    })
}

async fn handle_promote(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<(), Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.mark(id, ClipboardKind::Clipboard).await.map(|_ok| ()).map_err(|err| {
        *client = None;
        Error::PromoteClip { error: err.to_string() }
    })
}

async fn handle_remove(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<(), Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.remove(id).await.map(|_ok| ()).map_err(|err| {
        *client = None;
        Error::RemoveClip { error: err.to_string() }
    })
}

async fn handle_update(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
    data: Vec<u8>,
    mime: mime::Mime,
) -> Result<(bool, u64), Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.update(id, &data, mime).await.map_err(|err| {
        *client = None;
        Error::UpdateClip { error: err.to_string() }
    })
}

async fn handle_get_version(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<String, Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.get_version().await.map(|v| v.to_string()).map_err(|err| {
        *client = None;
        Error::ClipboardService { error: err.to_string() }
    })
}

async fn handle_get_watcher_state(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.get_watcher_state().await.map_err(|err| {
        *client = None;
        Error::ClipboardService { error: err.to_string() }
    })
}

async fn handle_get_length(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<usize, Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.length().await.map_err(|err| {
        *client = None;
        Error::ClipboardService { error: err.to_string() }
    })
}

async fn handle_toggle_watcher(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    let grpc = ensure_client(config, client).await?;
    grpc.toggle_watcher().await.map_err(|err| {
        *client = None;
        Error::ClipboardService { error: err.to_string() }
    })
}

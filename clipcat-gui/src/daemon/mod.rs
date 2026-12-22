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
        self.request(|reply| Command::List { reply }).await
    }

    /// Lists clips, blocking the current thread until the worker replies.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn list_blocking(&self) -> Result<Vec<ClipEntryMetadata>, Error> {
        self.request_blocking(|reply| Command::List { reply })
    }

    /// Gets a clip by ID, blocking the current thread until the worker replies.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn get_blocking(&self, id: u64) -> Result<ClipEntry, Error> {
        self.request_blocking(|reply| Command::Get { id, reply })
    }

    /// Marks a clip as clipboard content.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub async fn promote(&self, id: u64) -> Result<(), Error> {
        self.request(|reply| Command::Promote { id, reply }).await
    }

    /// Marks a clip as clipboard content, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn promote_blocking(&self, id: u64) -> Result<(), Error> {
        self.request_blocking(|reply| Command::Promote { id, reply })
    }

    /// Removes a clip, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn remove_blocking(&self, id: u64) -> Result<(), Error> {
        self.request_blocking(|reply| Command::Remove { id, reply })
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
        self.request_blocking(|reply| Command::Update { id, data, mime, reply })
    }

    pub fn get_version_blocking(&self) -> Result<String, Error> {
        self.request_blocking(|reply| Command::GetVersion { reply })
    }

    pub fn get_watcher_state_blocking(&self) -> Result<ClipboardWatcherState, Error> {
        self.request_blocking(|reply| Command::GetWatcherState { reply })
    }

    pub fn get_length_blocking(&self) -> Result<usize, Error> {
        self.request_blocking(|reply| Command::GetLength { reply })
    }

    pub fn toggle_watcher_blocking(&self) -> Result<ClipboardWatcherState, Error> {
        self.request_blocking(|reply| Command::ToggleWatcher { reply })
    }

    async fn request<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T, Error>>) -> Command,
    ) -> Result<T, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply))?;
        rx.await.unwrap_or_else(|_| Err(worker_lost_error()))
    }

    fn request_blocking<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<T, Error>>) -> Command,
    ) -> Result<T, Error> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply))?;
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
                drop(reply.send(handle_list(&config, &mut client).await));
            }
            Command::Get { id, reply } => {
                drop(reply.send(handle_get(&config, &mut client, id).await));
            }
            Command::Promote { id, reply } => {
                drop(reply.send(handle_promote(&config, &mut client, id).await));
            }
            Command::Remove { id, reply } => {
                drop(reply.send(handle_remove(&config, &mut client, id).await));
            }
            Command::Update { id, data, mime, reply } => {
                drop(reply.send(handle_update(&config, &mut client, id, data, mime).await));
            }
            Command::GetVersion { reply } => {
                drop(reply.send(handle_get_version(&config, &mut client).await));
            }
            Command::GetWatcherState { reply } => {
                drop(reply.send(handle_get_watcher_state(&config, &mut client).await));
            }
            Command::GetLength { reply } => {
                drop(reply.send(handle_get_length(&config, &mut client).await));
            }
            Command::ToggleWatcher { reply } => {
                drop(reply.send(handle_toggle_watcher(&config, &mut client).await));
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

    client.as_ref().ok_or_else(|| Error::ClipboardService {
        error: String::from("clipboard client is not initialized"),
    })
}

fn disconnected<T, E: std::fmt::Display>(
    client: &mut Option<GrpcClient>,
    err: E,
    make_error: impl FnOnce(String) -> Error,
) -> Result<T, Error> {
    *client = None;
    Err(make_error(err.to_string()))
}

macro_rules! rpc {
    ($config:expr, $client:expr, $make_error:expr, | $grpc:ident | $call:expr) => {{
        let $grpc = ensure_client($config, $client).await?;
        match $call.await {
            Ok(value) => Ok(value),
            Err(err) => disconnected($client, err, $make_error),
        }
    }};
}

async fn handle_list(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<Vec<ClipEntryMetadata>, Error> {
    let preview_length = config.preview_length;
    rpc!(config, client, |error| Error::ListClips { error }, |grpc| grpc.list(preview_length))
}

async fn handle_get(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<ClipEntry, Error> {
    rpc!(config, client, |error| Error::GetClip { error }, |grpc| grpc.get(id))
}

async fn handle_promote(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<(), Error> {
    rpc!(config, client, |error| Error::PromoteClip { error }, |grpc| async move {
        grpc.mark(id, ClipboardKind::Clipboard).await.map(|_ok| ())
    })
}

async fn handle_remove(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<(), Error> {
    rpc!(config, client, |error| Error::RemoveClip { error }, |grpc| async move {
        grpc.remove(id).await.map(|_ok| ())
    })
}

async fn handle_update(
    config: &Config,
    client: &mut Option<GrpcClient>,
    id: u64,
    data: Vec<u8>,
    mime: mime::Mime,
) -> Result<(bool, u64), Error> {
    rpc!(config, client, |error| Error::UpdateClip { error }, |grpc| grpc.update(id, &data, mime))
}

async fn handle_get_version(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<String, Error> {
    rpc!(config, client, |error| Error::ClipboardService { error }, |grpc| async move {
        grpc.get_version().await.map(|v| v.to_string())
    })
}

async fn handle_get_watcher_state(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    rpc!(config, client, |error| Error::ClipboardService { error }, |grpc| grpc.get_watcher_state())
}

async fn handle_get_length(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<usize, Error> {
    rpc!(config, client, |error| Error::ClipboardService { error }, |grpc| grpc.length())
}

async fn handle_toggle_watcher(
    config: &Config,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    rpc!(config, client, |error| Error::ClipboardService { error }, |grpc| grpc.toggle_watcher())
}

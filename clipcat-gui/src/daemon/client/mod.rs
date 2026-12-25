mod command;
mod config;
pub mod error;

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind, ClipboardWatcherState};
use clipcat_client::{Client as GrpcClient, ClipEvent, Clips, System, Watcher};
use futures::StreamExt;
use snafu::ResultExt;
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot},
};

use self::command::Command;
pub use self::{config::ClientConfig, error::Error};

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
    pub fn new(handle: &Handle, config: ClientConfig) -> Self {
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

    /// Removes multiple clips in one request, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn batch_remove_blocking(&self, ids: &[u64]) -> Result<Vec<u64>, Error> {
        self.request_blocking(|reply| Command::BatchRemove { ids: ids.to_vec(), reply })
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

    /// Inserts a new clip, blocking the current thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn insert_blocking(&self, data: Vec<u8>, mime: mime::Mime) -> Result<u64, Error> {
        self.request_blocking(|reply| Command::Insert { data, mime, reply })
    }

    /// Promotes an existing clip to a managed snippet, blocking the current
    /// thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the worker is unavailable or the request fails.
    pub fn promote_to_snippet_blocking(&self, id: u64, name: Option<String>) -> Result<u64, Error> {
        self.request_blocking(|reply| Command::PromoteToSnippet { id, name, reply })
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

const fn worker_lost_error() -> Error { Error::WorkerUnavailable }

/// Spawns a background subscription task and returns a receiver for clipboard
/// events.
#[must_use]
pub fn spawn_subscription(
    handle: &Handle,
    config: ClientConfig,
    preview_length: usize,
) -> mpsc::UnboundedReceiver<ClipEvent> {
    let (tx, rx) = mpsc::unbounded_channel();
    drop(handle.spawn(run_subscription(config, preview_length, tx)));
    rx
}

async fn run_subscription(
    config: ClientConfig,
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

async fn run_worker(config: ClientConfig, mut rx: mpsc::UnboundedReceiver<Command>) {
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
            Command::BatchRemove { ids, reply } => {
                drop(reply.send(handle_batch_remove(&config, &mut client, &ids).await));
            }
            Command::Update { id, data, mime, reply } => {
                drop(reply.send(handle_update(&config, &mut client, id, data, mime).await));
            }
            Command::Insert { data, mime, reply } => {
                drop(reply.send(handle_insert(&config, &mut client, data, mime).await));
            }
            Command::PromoteToSnippet { id, name, reply } => {
                drop(reply.send(handle_promote_to_snippet(&config, &mut client, id, name).await));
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
    config: &ClientConfig,
    client: &'a mut Option<GrpcClient>,
) -> Result<&'a GrpcClient, Error> {
    if client.is_none() {
        let grpc = GrpcClient::builder()
            .grpc_endpoint(config.server_endpoint.clone())
            .access_token(config.access_token())
            .max_decoding_message_size(config.grpc_max_message_size)
            .build()
            .await
            .context(error::ConnectSnafu)?;
        *client = Some(grpc);
    }

    client.as_ref().ok_or_else(|| Error::WorkerUnavailable)
}

fn disconnected<T, E: std::fmt::Display>(
    client: &mut Option<GrpcClient>,
    operation: &'static str,
    err: E,
) -> Result<T, Error> {
    *client = None;
    Err(Error::Rpc { operation, message: err.to_string() })
}

macro_rules! rpc {
    ($config:expr, $client:expr, $operation:expr, $call:expr) => {{
        let grpc = ensure_client($config, $client).await?;
        // Use a real async closure so call sites can borrow `grpc` naturally.
        let call = $call;
        match call(grpc).await {
            Ok(value) => Ok(value),
            Err(err) => disconnected($client, $operation, err),
        }
    }};
}

async fn handle_list(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
) -> Result<Vec<ClipEntryMetadata>, Error> {
    let preview_length = config.preview_length;
    rpc!(config, client, "list clips", async |grpc: &GrpcClient| {
        grpc.list(preview_length).await
    })
}

async fn handle_get(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<ClipEntry, Error> {
    rpc!(config, client, "get clip", async |grpc: &GrpcClient| grpc.get(id).await)
}

async fn handle_promote(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    id: u64,
) -> Result<(), Error> {
    rpc!(config, client, "promote clip", async |grpc: &GrpcClient| {
        grpc.mark(id, ClipboardKind::Clipboard).await.map(|_ok| ())
    })
}

async fn handle_batch_remove(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    ids: &[u64],
) -> Result<Vec<u64>, Error> {
    rpc!(config, client, "batch remove clips", async |grpc: &GrpcClient| {
        grpc.batch_remove(ids).await
    })
}

async fn handle_update(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    id: u64,
    data: Vec<u8>,
    mime: mime::Mime,
) -> Result<(bool, u64), Error> {
    rpc!(config, client, "update clip", async |grpc: &GrpcClient| {
        grpc.update(id, &data, mime).await
    })
}

async fn handle_insert(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    data: Vec<u8>,
    mime: mime::Mime,
) -> Result<u64, Error> {
    rpc!(config, client, "insert clip", async |grpc: &GrpcClient| {
        grpc.insert_clipboard(&data, mime).await
    })
}

async fn handle_promote_to_snippet(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
    id: u64,
    name: Option<String>,
) -> Result<u64, Error> {
    rpc!(config, client, "promote clip to snippet", async |grpc: &GrpcClient| {
        grpc.promote_to_snippet(id, name).await
    })
}

async fn handle_get_version(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
) -> Result<String, Error> {
    rpc!(config, client, "get daemon version", async |grpc: &GrpcClient| {
        grpc.get_version().await.map(|v| v.to_string())
    })
}

async fn handle_get_watcher_state(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    rpc!(config, client, "get watcher state", async |grpc: &GrpcClient| {
        grpc.get_watcher_state().await
    })
}

async fn handle_get_length(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
) -> Result<usize, Error> {
    rpc!(config, client, "get clip count", async |grpc: &GrpcClient| grpc.length().await)
}

async fn handle_toggle_watcher(
    config: &ClientConfig,
    client: &mut Option<GrpcClient>,
) -> Result<ClipboardWatcherState, Error> {
    rpc!(config, client, "toggle watcher", async |grpc: &GrpcClient| {
        grpc.toggle_watcher().await
    })
}

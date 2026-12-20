use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use clipcat_client::{Client, Clips};
use snafu::ResultExt;
use tokio::runtime::Runtime;

use crate::{
    config::Config,
    error::{self, Error},
};

/// Async clipboard backend that reuses a gRPC client connection.
pub struct ClipboardBackend {
    config: Config,
    client: Option<Client>,
}

impl ClipboardBackend {
    /// Creates a new backend with no active client connection.
    #[must_use]
    pub const fn new(config: Config) -> Self { Self { config, client: None } }

    /// Lists clips from `clipcatd`.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub async fn list_clips(&mut self) -> Result<Vec<ClipEntryMetadata>, Error> {
        let preview_length = self.config.preview_length;
        let client = self.ensure_client().await?;
        client.list(preview_length).await.map_err(|err| {
            self.client = None;
            Error::ListClips { error: err.to_string() }
        })
    }

    /// Promotes a clip into the clipboard.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub async fn promote_clip(&mut self, id: u64) -> Result<(), Error> {
        let client = self.ensure_client().await?;
        client.mark(id, ClipboardKind::Clipboard).await.map(|_ok| ()).map_err(|err| {
            self.client = None;
            Error::PromoteClip { error: err.to_string() }
        })
    }

    /// Gets a full clip entry by ID.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub async fn get_clip(&mut self, id: u64) -> Result<ClipEntry, Error> {
        let client = self.ensure_client().await?;
        client.get(id).await.map_err(|err| {
            self.client = None;
            Error::GetClip { error: err.to_string() }
        })
    }

    /// Removes a clip by ID.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub async fn remove_clip(&mut self, id: u64) -> Result<(), Error> {
        let client = self.ensure_client().await?;
        client.remove(id).await.map(|_ok| ()).map_err(|err| {
            self.client = None;
            Error::RemoveClip { error: err.to_string() }
        })
    }

    async fn ensure_client(&mut self) -> Result<&Client, Error> {
        if self.client.is_none() {
            let client = Client::builder()
                .grpc_endpoint(self.config.server_endpoint.clone())
                .access_token(self.config.access_token())
                .max_decoding_message_size(self.config.grpc_max_message_size)
                .build()
                .await
                .context(error::ConnectDaemonSnafu)?;
            self.client = Some(client);
        }

        Ok(self.client.as_ref().expect("client was just initialized"))
    }
}

/// Synchronous picker backend that owns a single Tokio runtime.
pub struct PickerBackend {
    runtime: Runtime,
    backend: ClipboardBackend,
}

impl PickerBackend {
    /// Creates a new picker backend.
    ///
    /// # Errors
    ///
    /// Returns an error if the Tokio runtime cannot be created.
    pub fn new(config: Config) -> Result<Self, Error> {
        let runtime = Runtime::new().context(error::InitializeTokioRuntimeSnafu)?;
        Ok(Self { runtime, backend: ClipboardBackend::new(config) })
    }

    /// Lists clips, returning an empty list on failure.
    pub fn list_clips(&mut self) -> Vec<ClipEntryMetadata> {
        self.runtime.block_on(self.backend.list_clips()).unwrap_or_default()
    }

    /// Promotes a clip into the clipboard.
    ///
    /// # Errors
    ///
    /// Returns an error string if the request fails.
    pub fn promote_clip(&mut self, id: u64) -> Result<(), String> {
        self.runtime.block_on(self.backend.promote_clip(id)).map_err(|err| err.to_string())
    }

    /// Gets a full clip entry by ID.
    ///
    /// # Errors
    ///
    /// Returns an error string if the request fails.
    pub fn get_clip(&mut self, id: u64) -> Result<ClipEntry, String> {
        self.runtime.block_on(self.backend.get_clip(id)).map_err(|err| err.to_string())
    }

    /// Removes a clip by ID.
    ///
    /// # Errors
    ///
    /// Returns an error string if the request fails.
    pub fn remove_clip(&mut self, id: u64) -> Result<(), String> {
        self.runtime.block_on(self.backend.remove_clip(id)).map_err(|err| err.to_string())
    }
}

use clipcat_base::{ClipEntry, ClipEntryMetadata};
use snafu::ResultExt;
use tokio::runtime::Runtime;

use crate::{
    backend::ClipboardBackend,
    config::Config,
    error::{self, Error},
};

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

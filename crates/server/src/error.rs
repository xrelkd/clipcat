use std::{net::SocketAddr, path::PathBuf};

use snafu::{Backtrace, Snafu};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display(
        "Error occurs while starting tonic server on `{listen_address}`, error: {source}"
    ))]
    StartTonicServer {
        listen_address: SocketAddr,
        source: tonic::transport::Error,
        backtrace: Backtrace,
    },

    #[snafu(display("Error occurs while starting tonic server on `{}`, error: {source}", socket_path.display()))]
    StartTonicLocalServer {
        socket_path: PathBuf,
        source: tonic::transport::Error,
        backtrace: Backtrace,
    },

    #[snafu(display("Error occurs while creating Unix domain socket listener on `{}`, error: {source}", socket_path.display()))]
    CreateUnixListener { socket_path: PathBuf, source: std::io::Error, backtrace: Backtrace },

    #[snafu(display("Could not create platform clipboard, error: {source}"))]
    CreatePlatformClipboard { source: crate::platform_clipboard::Error },

    #[snafu(display("Could not create HistoryRepository, error: {source}"))]
    CreateHistoryRepository { source: crate::persistence::Error },

    #[snafu(display("Could not persist history, error: {source}"))]
    PersistHistory { source: crate::persistence::Error },

    #[snafu(display("Could not create file watcher, error: {source}"))]
    CreateFileWatcher { source: notify::Error },

    #[snafu(display("Could not load HistoryRepository, error: {source}"))]
    LoadHistoryRepository { source: crate::persistence::Error },

    #[snafu(display("Could not clear HistoryRepository, error: {source}"))]
    ClearHistoryRepository { source: crate::persistence::Error },

    #[snafu(display("Could not serve ClipboardWatcherWorker, error: {source}"))]
    ServeClipboardWatcherWorker { source: crate::watcher::Error },

    #[snafu(display("Error occurs while starting dbus service, error: {source}"))]
    StartDBusService { source: zbus::Error },

    #[snafu(display("Could not generate clip filter, error: {source}"))]
    GenerateClipFilter { source: crate::watcher::ClipboardWatcherOptionsError },

    #[snafu(display("Could not generate text transformer, error: {source}"))]
    GenerateTextTransformer { source: crate::watcher::ClipboardWatcherOptionsError },

    #[snafu(display("Could not create managed snippet directory `{}`, error: {source}", path.display()))]
    CreateManagedSnippetDirectory { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not write snippet file `{}`, error: {source}", path.display()))]
    WriteSnippetFile { path: PathBuf, source: std::io::Error },

    #[snafu(display("Could not remove snippet file `{}`, error: {source}", path.display()))]
    RemoveSnippetFile { path: PathBuf, source: std::io::Error },

    #[snafu(display("Snippet content is empty"))]
    EmptySnippetContent,

    #[snafu(display("Snippet content is not valid UTF-8, error: {source}"))]
    InvalidSnippetUtf8 { source: simdutf8::basic::Utf8Error },

    #[snafu(display("Snippet content is invalid"))]
    InvalidSnippetContent,

    #[snafu(display("Unsupported snippet MIME type: {mime}"))]
    UnsupportedSnippetMime { mime: String },

    #[snafu(display("Snippet `{name}` is not removable"))]
    SnippetNotRemovable { name: String },

    #[snafu(display("Snippet `{name}` is not editable"))]
    SnippetNotEditable { name: String },

    #[snafu(display("Editing image snippets is not supported"))]
    SnippetImageEditUnsupported,

    #[snafu(display("Clip {id} was not found"))]
    ClipNotFound { id: u64 },

    #[snafu(display("Clip {id} is already a snippet"))]
    ClipAlreadySnippet { id: u64 },

    #[snafu(display("{source}"))]
    Metrics { source: clipcat_metrics::Error },

    #[snafu(display("Failed to install Unix signal listener for {signal}: {source}"))]
    UnixSignal { signal: &'static str, source: std::io::Error },

    #[snafu(display("Failed to join task `{name}`: {source}"))]
    JoinTask { name: String, source: tokio::task::JoinError },
}

impl From<zbus::Error> for Error {
    fn from(source: zbus::Error) -> Self { Self::StartDBusService { source } }
}

impl From<clipcat_metrics::Error> for Error {
    fn from(source: clipcat_metrics::Error) -> Self { Self::Metrics { source } }
}

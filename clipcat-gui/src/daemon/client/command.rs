use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardWatcherState};
use tokio::sync::oneshot;

use crate::daemon::client::error::Error;

pub enum Command {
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
    BatchRemove {
        ids: Vec<u64>,
        reply: oneshot::Sender<Result<Vec<u64>, Error>>,
    },
    Update {
        id: u64,
        data: Vec<u8>,
        mime: mime::Mime,
        reply: oneshot::Sender<Result<(bool, u64), Error>>,
    },
    Insert {
        data: Vec<u8>,
        mime: mime::Mime,
        reply: oneshot::Sender<Result<u64, Error>>,
    },
    PromoteToSnippet {
        id: u64,
        name: Option<String>,
        reply: oneshot::Sender<Result<u64, Error>>,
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

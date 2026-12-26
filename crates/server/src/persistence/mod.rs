mod driver;
mod error;
mod state;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use clipcat_base::ClipEntry;
use tokio::sync::{mpsc, oneshot};

use self::state::State;
pub use self::{driver::ImageStore, error::Error};

#[derive(Clone)]
pub struct Persistence {
    command_sender: mpsc::UnboundedSender<Event>,
    file_path: Arc<PathBuf>,
}

impl Persistence {
    pub async fn new<P>(file_path: P) -> Result<Self, Error>
    where
        P: AsRef<Path> + Send,
    {
        let file_path = file_path.as_ref().to_owned();
        let mut state = {
            let driver = driver::FileSystemDriver::new(&file_path).await?;
            State::new(Box::new(driver))
        };
        let (command_sender, mut command_receiver) = mpsc::unbounded_channel();

        drop(tokio::spawn(async move {
            while let Some(command) = command_receiver.recv().await {
                match command {
                    Event::Put { data, reply_sender } => {
                        drop(reply_sender.send(state.put(&data).await));
                    }
                    Event::Remove { id, reply_sender } => {
                        drop(reply_sender.send(state.remove(id).await));
                    }
                    Event::Clear { reply_sender } => {
                        drop(reply_sender.send(state.clear().await));
                    }
                    Event::Load { capacity, reply_sender } => {
                        drop(reply_sender.send(state.load(capacity).await));
                    }
                    Event::Save { data, reply_sender } => {
                        drop(reply_sender.send(state.save(&data).await));
                    }
                    Event::SaveAndShrinkTo { data, min_capacity, reply_sender } => {
                        drop(
                            reply_sender.send(state.save_and_shrink_to(&data, min_capacity).await),
                        );
                    }
                }
            }
        }));

        Ok(Self { command_sender, file_path: Arc::new(file_path) })
    }

    #[must_use]
    pub fn path(&self) -> &Path { self.file_path.as_ref() }

    /// A handle for reading image payload bytes back from history storage.
    #[must_use]
    pub fn image_store(&self) -> ImageStore { ImageStore::new(self.file_path.as_ref()) }

    pub async fn put(&self, data: &ClipEntry) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::Put { data: data.clone(), reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn remove(&self, id: u64) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::Remove { id, reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn clear(&self) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender.send(Event::Clear { reply_sender }).map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn load(&self, capacity: usize) -> Result<Vec<ClipEntry>, Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::Load { capacity, reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    #[expect(dead_code, reason = "Kept for future save functionality")]
    pub async fn save(&self, data: &[ClipEntry]) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::Save { data: data.to_vec(), reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn save_and_shrink_to(
        &self,
        data: &[ClipEntry],
        min_capacity: usize,
    ) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::SaveAndShrinkTo { data: data.to_vec(), min_capacity, reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }
}

enum Event {
    Put {
        data: ClipEntry,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    Remove {
        id: u64,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    Clear {
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    Load {
        capacity: usize,
        reply_sender: oneshot::Sender<Result<Vec<ClipEntry>, Error>>,
    },
    Save {
        data: Vec<ClipEntry>,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    SaveAndShrinkTo {
        data: Vec<ClipEntry>,
        min_capacity: usize,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
}

#[cfg(test)]
mod tests {
    use clipcat_base::{ClipEntry, ClipboardKind};

    use super::Persistence;

    fn make_text(text: &str) -> ClipEntry { ClipEntry::from_string(text, ClipboardKind::Clipboard) }

    #[tokio::test]
    async fn put_and_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let persistence = Persistence::new(dir.path()).await.unwrap();
        let clip = make_text("persisted");
        persistence.put(&clip).await.unwrap();

        let loaded = persistence.load(usize::MAX).await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].as_utf8_string(), "persisted");
    }

    #[tokio::test]
    async fn remove_and_clear_work() {
        let dir = tempfile::tempdir().unwrap();
        let persistence = Persistence::new(dir.path()).await.unwrap();
        let clip_a = make_text("a");
        let clip_b = make_text("b");
        let id_a = clip_a.id();
        persistence.put(&clip_a).await.unwrap();
        persistence.put(&clip_b).await.unwrap();

        persistence.remove(id_a).await.unwrap();
        let loaded = persistence.load(usize::MAX).await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].as_utf8_string(), "b");

        persistence.clear().await.unwrap();
        let loaded = persistence.load(usize::MAX).await.unwrap();
        assert_eq!(loaded, Vec::<ClipEntry>::new());
    }

    #[tokio::test]
    async fn save_and_shrink_to_persists_subset() {
        let dir = tempfile::tempdir().unwrap();
        let persistence = Persistence::new(dir.path()).await.unwrap();
        let clips = [make_text("1"), make_text("2"), make_text("3")];
        let keep = clips[1..].to_vec();
        persistence.save_and_shrink_to(&keep, 1).await.unwrap();

        let loaded = persistence.load(usize::MAX).await.unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].as_utf8_string(), "2");
    }
}

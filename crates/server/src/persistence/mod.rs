mod driver;
mod error;
mod state;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use clipcat_base::ClipEntry;
use tokio::sync::{mpsc, oneshot};

pub use self::error::Error;
use self::state::State;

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
                    Event::Clear { reply_sender } => {
                        drop(reply_sender.send(state.clear().await));
                    }
                    Event::Load { reply_sender } => {
                        drop(reply_sender.send(state.load().await));
                    }
                    Event::Save { data, reply_sender } => {
                        drop(reply_sender.send(state.save(&data).await));
                    }
                    Event::ShrinkTo { min_capacity, reply_sender } => {
                        drop(reply_sender.send(state.shrink_to(min_capacity).await));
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

    pub async fn put(&self, data: &ClipEntry) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::Put { data: data.clone(), reply_sender })
            .map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn clear(&self) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender.send(Event::Clear { reply_sender }).map_err(|_| Error::TaskClosed)?;
        reply_receiver.await.unwrap_or(Err(Error::TaskClosed))
    }

    pub async fn load(&self) -> Result<Vec<ClipEntry>, Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender.send(Event::Load { reply_sender }).map_err(|_| Error::TaskClosed)?;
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

    pub async fn shrink_to(&self, min_capacity: usize) -> Result<(), Error> {
        let (reply_sender, reply_receiver) = oneshot::channel();
        self.command_sender
            .send(Event::ShrinkTo { min_capacity, reply_sender })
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
    Clear {
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    Load {
        reply_sender: oneshot::Sender<Result<Vec<ClipEntry>, Error>>,
    },
    Save {
        data: Vec<ClipEntry>,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    ShrinkTo {
        min_capacity: usize,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
    SaveAndShrinkTo {
        data: Vec<ClipEntry>,
        min_capacity: usize,
        reply_sender: oneshot::Sender<Result<(), Error>>,
    },
}

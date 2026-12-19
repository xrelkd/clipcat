mod driver;
mod error;
mod state;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use clipcat_base::ClipEntry;
use tokio::sync::Mutex;

pub use self::error::Error;
use self::state::HistoryManagerState;

#[derive(Clone)]
pub struct HistoryManager {
    state: Arc<Mutex<HistoryManagerState>>,
}

impl HistoryManager {
    pub async fn new<P>(file_path: P) -> Result<Self, Error>
    where
        P: AsRef<Path> + Send,
    {
        let file_path = file_path.as_ref().to_owned();
        let driver = driver::FileSystemDriver::new(&file_path).await?;
        Ok(Self {
            state: Arc::new(Mutex::new(HistoryManagerState::new(file_path, Box::new(driver)))),
        })
    }

    pub async fn path(&self) -> PathBuf { self.state.lock().await.path() }

    pub async fn put(&self, data: &ClipEntry) -> Result<(), Error> {
        self.state.lock().await.put(data).await
    }

    pub async fn clear(&self) -> Result<(), Error> { self.state.lock().await.clear().await }

    pub async fn load(&self) -> Result<Vec<ClipEntry>, Error> {
        self.state.lock().await.load().await
    }

    #[expect(dead_code, reason = "Kept for future save functionality")]
    pub async fn save(&self, data: &[ClipEntry]) -> Result<(), Error> {
        self.state.lock().await.save(data).await
    }

    #[expect(dead_code, reason = "Kept for future shrink functionality")]
    pub async fn shrink_to(&self, min_capacity: usize) -> Result<(), Error> {
        self.state.lock().await.shrink_to(min_capacity).await
    }

    pub async fn save_and_shrink_to(
        &self,
        data: &[ClipEntry],
        min_capacity: usize,
    ) -> Result<(), Error> {
        self.state.lock().await.save_and_shrink_to(data, min_capacity).await
    }
}

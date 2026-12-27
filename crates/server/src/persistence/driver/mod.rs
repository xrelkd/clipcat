mod fs;

use clipcat_base::ClipEntry;

pub use self::fs::{FileSystemDriver, ImageStore};
use crate::persistence::Error;

#[async_trait::async_trait]
pub trait Driver: Send + Sync {
    /// Loads at most `capacity` clips, newest-first by copy/use order.
    async fn load(&mut self, capacity: usize) -> Result<Vec<ClipEntry>, Error>;

    async fn save(&mut self, clip_entry: &[ClipEntry]) -> Result<(), Error>;

    async fn clear(&mut self) -> Result<(), Error>;

    async fn put(&mut self, clip_entry: &ClipEntry) -> Result<(), Error>;

    async fn remove(&mut self, id: u64) -> Result<(), Error>;

    async fn shrink_to(&mut self, min_capacity: usize) -> Result<(), Error>;

    async fn save_and_shrink_to(
        &mut self,
        data: &[ClipEntry],
        min_capacity: usize,
    ) -> Result<(), Error> {
        self.save(data).await?;
        self.shrink_to(min_capacity).await
    }
}

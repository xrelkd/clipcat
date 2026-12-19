use std::path::PathBuf;

use clipcat_base::ClipEntry;

use crate::history_repository::{Error, driver};

pub(super) struct HistoryRepositoryState {
    file_path: PathBuf,
    driver: Box<dyn driver::Driver>,
}

impl HistoryRepositoryState {
    pub(super) fn new(file_path: PathBuf, driver: Box<dyn driver::Driver>) -> Self {
        Self { file_path, driver }
    }

    pub(super) fn path(&self) -> PathBuf { self.file_path.clone() }

    pub(super) async fn put(&mut self, data: &ClipEntry) -> Result<(), Error> {
        self.driver.put(data).await
    }

    pub(super) async fn clear(&mut self) -> Result<(), Error> { self.driver.clear().await }

    pub(super) async fn load(&mut self) -> Result<Vec<ClipEntry>, Error> {
        self.driver.load().await
    }

    pub(super) async fn save(&mut self, data: &[ClipEntry]) -> Result<(), Error> {
        self.driver.save(data).await
    }

    pub(super) async fn shrink_to(&mut self, min_capacity: usize) -> Result<(), Error> {
        self.driver.shrink_to(min_capacity).await
    }

    pub(super) async fn save_and_shrink_to(
        &mut self,
        data: &[ClipEntry],
        min_capacity: usize,
    ) -> Result<(), Error> {
        self.driver.save_and_shrink_to(data, min_capacity).await
    }
}

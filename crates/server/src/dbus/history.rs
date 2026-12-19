use zbus::{
    fdo::{Error, Result},
    interface,
};

use crate::{history::HistoryManager, metrics};

pub struct HistoryService {
    history: HistoryManager,
}

impl HistoryService {
    pub const fn new(history: HistoryManager) -> Self { Self { history } }
}

#[interface(name = "org.clipcat.clipcat.History")]
impl HistoryService {
    async fn clear(&self) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.history
            .clear()
            .await
            .map_err(|err| Error::Failed(format!("Failed to clear history: {err}")))
    }
}

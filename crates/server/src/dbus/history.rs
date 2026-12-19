use zbus::{
    fdo::{Error, Result},
    interface,
};

use crate::{coordinator::Coordinator, metrics};

pub struct HistoryService {
    service: Coordinator,
}

impl HistoryService {
    pub const fn new(service: Coordinator) -> Self { Self { service } }
}

#[interface(name = "org.clipcat.clipcat.History")]
impl HistoryService {
    async fn clear(&self) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .clear()
            .await
            .map_err(|err| Error::Failed(format!("Failed to clear history: {err}")))
    }

    async fn flush(&self) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .flush()
            .await
            .map_err(|err| Error::Failed(format!("Failed to flush history: {err}")))
    }
}

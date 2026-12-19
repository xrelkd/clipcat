use zbus::{
    fdo::{Error, Result},
    interface,
};

use crate::{coordinator::Coordinator, metrics, notification};

pub struct HistoryService<Notification> {
    service: Coordinator<Notification>,
}

impl<Notification> HistoryService<Notification> {
    pub const fn new(service: Coordinator<Notification>) -> Self { Self { service } }
}

#[interface(name = "org.clipcat.clipcat.History")]
impl<Notification> HistoryService<Notification>
where
    Notification: notification::Notification + 'static,
{
    async fn clear(&self) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .clear()
            .await
            .map_err(|err| Error::Failed(format!("Failed to clear history: {err}")))
    }
}

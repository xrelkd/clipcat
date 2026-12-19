use std::str::FromStr;

use clipcat_dbus_variant as dbus_variant;
use zbus::{
    fdo::{Error, Result},
    interface,
};

use crate::{coordinator::Coordinator, metrics, notification};

pub struct ManagerService<Notification> {
    service: Coordinator<Notification>,
}

impl<Notification> ManagerService<Notification> {
    pub const fn new(service: Coordinator<Notification>) -> Self { Self { service } }
}

#[interface(name = "org.clipcat.clipcat.Manager")]
impl<Notification> ManagerService<Notification>
where
    Notification: notification::Notification + 'static,
{
    async fn insert(
        &self,
        kind: dbus_variant::ClipboardKind,
        data: &[u8],
        mime: &str,
    ) -> Result<u64> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let mime = mime::Mime::from_str(mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let id = self
            .service
            .insert(
                clipcat_base::ClipEntry::new(data, &mime, kind.into(), None).unwrap_or_default(),
            )
            .await
            .map_err(|err| Error::Failed(format!("Failed to insert clip: {err}")))?;
        if let Err(err) = self.service.mark(id, kind.into()).await {
            tracing::warn!("Failed to mark inserted clip {id}: {err}");
        }
        Ok(id)
    }

    #[zbus(property)]
    async fn set_clipboard_text_contents(&self, data: &str) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let kind = clipcat_base::ClipboardKind::Clipboard;
        let id = self
            .service
            .insert(
                clipcat_base::ClipEntry::new(data.as_bytes(), &mime::TEXT_PLAIN_UTF_8, kind, None)
                    .unwrap_or_default(),
            )
            .await
            .map_err(|err| Error::Failed(format!("Failed to insert clip: {err}")))?;
        if let Err(err) = self.service.mark(id, kind).await {
            tracing::warn!("Failed to mark inserted clip {id}: {err}");
        }
        Ok(())
    }

    #[zbus(property)]
    async fn clipboard_text_contents(&self) -> String {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .get_current_clip(clipcat_base::ClipboardKind::Clipboard)
            .await
            .map(|clip| clip.as_utf8_string())
            .unwrap_or_default()
    }

    async fn remove(&self, id: u64) -> Result<bool> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let ok = self.service.remove(id).await;
        self.service
            .flush_if_dirty()
            .await
            .map_err(|err| Error::Failed(format!("Failed to persist history: {err}")))?;
        Ok(ok)
    }

    async fn batch_remove(&self, ids: Vec<u64>) -> Result<Vec<u64>> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let removed = self.service.batch_remove(&ids).await;
        self.service
            .flush_if_dirty()
            .await
            .map_err(|err| Error::Failed(format!("Failed to persist history: {err}")))?;
        Ok(removed)
    }

    async fn clear(&self) -> Result<()> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .clear()
            .await
            .map_err(|err| Error::Failed(format!("Failed to clear history: {err}")))
    }

    async fn get(&self, id: u64) -> zbus::Optional<dbus_variant::ClipEntry> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        zbus::Optional::from(self.service.get(id).await.map(Into::into))
    }

    async fn get_current_clip(
        &self,
        kind: dbus_variant::ClipboardKind,
    ) -> zbus::Optional<dbus_variant::ClipEntry> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        zbus::Optional::from(self.service.get_current_clip(kind.into()).await.map(Into::into))
    }

    async fn list(&self, preview_length: u64) -> Vec<dbus_variant::ClipEntryMetadata> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service
            .list(usize::try_from(preview_length).unwrap_or(30))
            .await
            .into_iter()
            .map(dbus_variant::ClipEntryMetadata::from)
            .collect()
    }

    async fn update(&self, id: u64, data: &[u8], mime: &str) -> Result<(bool, u64)> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let mime = mime::Mime::from_str(mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let (ok, new_id) = self.service.replace(id, data, &mime).await;
        if ok {
            self.service
                .flush_if_dirty()
                .await
                .map_err(|err| Error::Failed(format!("Failed to persist history: {err}")))?;
        }
        Ok((ok, new_id))
    }

    async fn mark(&self, id: u64, kind: dbus_variant::ClipboardKind) -> Result<bool> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let ok = self
            .service
            .mark(id, kind.into())
            .await
            .map_err(|err| Error::Failed(format!("Failed to mark clip: {err}")))?;
        if ok {
            self.service
                .flush_if_dirty()
                .await
                .map_err(|err| Error::Failed(format!("Failed to persist history: {err}")))?;
        }
        Ok(ok)
    }

    #[zbus(property)]
    async fn length(&self) -> u64 {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.service.len().await as u64
    }
}

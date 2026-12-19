use std::str::FromStr;

use clipcat_dbus_variant as dbus_variant;
use zbus::interface;

use crate::{ClipboardManager, metrics, notification};

pub struct ManagerService<Notification> {
    manager: ClipboardManager<Notification>,
}

impl<Notification> ManagerService<Notification> {
    pub const fn new(manager: ClipboardManager<Notification>) -> Self { Self { manager } }
}

#[interface(name = "org.clipcat.clipcat.Manager")]
impl<Notification> ManagerService<Notification>
where
    Notification: notification::Notification + 'static,
{
    async fn insert(&self, kind: dbus_variant::ClipboardKind, data: &[u8], mime: &str) -> u64 {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let mime = mime::Mime::from_str(mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let id = self
            .manager
            .insert(
                clipcat_base::ClipEntry::new(data, &mime, kind.into(), None).unwrap_or_default(),
            )
            .await;
        let _unused = self.manager.mark(id, kind.into()).await;
        id
    }

    #[zbus(property)]
    async fn set_clipboard_text_contents(&self, data: &str) {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let kind = clipcat_base::ClipboardKind::Clipboard;
        let id = self
            .manager
            .insert(
                clipcat_base::ClipEntry::new(data.as_bytes(), &mime::TEXT_PLAIN_UTF_8, kind, None)
                    .unwrap_or_default(),
            )
            .await;
        let _unused = self.manager.mark(id, kind).await;
    }

    #[zbus(property)]
    async fn clipboard_text_contents(&self) -> String {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager
            .get_current_clip(clipcat_base::ClipboardKind::Clipboard)
            .await
            .map(|clip| clip.as_utf8_string())
            .unwrap_or_default()
    }

    async fn remove(&self, id: u64) -> bool {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager.remove(id).await
    }

    async fn batch_remove(&self, ids: Vec<u64>) -> Vec<u64> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let mut removed = Vec::new();
        for id in ids {
            if self.manager.remove(id).await {
                removed.push(id);
            }
        }
        removed
    }

    async fn clear(&self) {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager.clear().await;
    }

    async fn get(&self, id: u64) -> zbus::Optional<dbus_variant::ClipEntry> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        zbus::Optional::from(self.manager.get(id).await.map(Into::into))
    }

    async fn get_current_clip(
        &self,
        kind: dbus_variant::ClipboardKind,
    ) -> zbus::Optional<dbus_variant::ClipEntry> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        zbus::Optional::from(self.manager.get_current_clip(kind.into()).await.map(Into::into))
    }

    async fn list(&self, preview_length: u64) -> Vec<dbus_variant::ClipEntryMetadata> {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager
            .list(usize::try_from(preview_length).unwrap_or(30))
            .await
            .into_iter()
            .map(dbus_variant::ClipEntryMetadata::from)
            .collect()
    }

    async fn update(&self, id: u64, data: &[u8], mime: &str) -> (bool, u64) {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        let mime = mime::Mime::from_str(mime).unwrap_or(mime::APPLICATION_OCTET_STREAM);
        self.manager.replace(id, data, &mime).await
    }

    async fn mark(&self, id: u64, kind: dbus_variant::ClipboardKind) -> bool {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager.mark(id, kind.into()).await.is_ok()
    }

    #[zbus(property)]
    async fn length(&self) -> u64 {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.manager.len().await as u64
    }
}

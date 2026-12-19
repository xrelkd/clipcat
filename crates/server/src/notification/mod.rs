mod desktop;
mod dummy;
mod traits;

use std::sync::Arc;

use clipcat_base::ClipboardKind;

#[cfg(test)]
pub use self::dummy::Notification as DummyNotification;
pub use self::{
    desktop::{Notification as DesktopNotification, Worker as DesktopNotificationWorker},
    traits::Notification,
};

pub type NotificationHandle = Arc<dyn Notification>;

impl Notification for NotificationHandle {
    fn on_started(&self) { (**self).on_started(); }

    fn on_image_fetched(&self, size: usize, width: usize, height: usize) {
        (**self).on_image_fetched(size, width, height);
    }

    fn on_plaintext_fetched(&self, character_count: usize) {
        (**self).on_plaintext_fetched(character_count);
    }

    fn on_history_cleared(&self) { (**self).on_history_cleared(); }

    fn on_watcher_enabled(&self) { (**self).on_watcher_enabled(); }

    fn on_watcher_disabled(&self) { (**self).on_watcher_disabled(); }

    fn on_x11_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        (**self).on_x11_connected(clipboard_kind, connection_info);
    }

    fn on_wayland_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        (**self).on_wayland_connected(clipboard_kind, connection_info);
    }
}

#[derive(Clone)]
pub struct EventObserverHandle(pub NotificationHandle);

impl clipcat_clipboard::EventObserver for EventObserverHandle {
    fn on_connected(
        &self,
        backend_kind: clipcat_clipboard::ListenerKind,
        clipboard_kind: ClipboardKind,
        connection_info: &str,
    ) {
        match backend_kind {
            clipcat_clipboard::ListenerKind::X11 => {
                self.0.on_x11_connected(clipboard_kind, connection_info);
            }
            clipcat_clipboard::ListenerKind::Wayland => {
                self.0.on_wayland_connected(clipboard_kind, connection_info);
            }
        }
    }
}

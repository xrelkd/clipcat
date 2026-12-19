mod desktop;
#[cfg(test)]
mod dummy;
mod traits;

use std::{path::Path, time::Duration};

use clipcat_base::ClipboardKind;

use self::traits::NotificationBackend;

#[derive(Clone)]
pub enum Notification {
    Desktop(desktop::Notification),
    #[cfg(test)]
    Dummy(dummy::Notification),
}

pub enum NotificationWorker {
    Desktop(desktop::Worker),
    #[cfg(test)]
    Dummy(dummy::Worker),
}

impl Notification {
    pub fn new_desktop<IconPath>(
        icon: IconPath,
        timeout: Duration,
        long_plaintext_length: usize,
    ) -> (Self, NotificationWorker)
    where
        IconPath: AsRef<Path>,
    {
        let (notification, worker) =
            desktop::Notification::new(icon, timeout, long_plaintext_length);
        (Self::Desktop(notification), NotificationWorker::Desktop(worker))
    }

    #[cfg(test)]
    #[must_use]
    pub const fn new_dummy() -> (Self, NotificationWorker) {
        (Self::Dummy(dummy::Notification), NotificationWorker::Dummy(dummy::Worker))
    }

    fn as_backend(&self) -> &dyn NotificationBackend {
        match self {
            Self::Desktop(n) => n,
            #[cfg(test)]
            Self::Dummy(n) => n,
        }
    }

    pub fn on_started(&self) { self.as_backend().on_started(); }

    pub fn on_image_fetched(&self, size: usize, width: usize, height: usize) {
        self.as_backend().on_image_fetched(size, width, height);
    }

    pub fn on_plaintext_fetched(&self, character_count: usize) {
        self.as_backend().on_plaintext_fetched(character_count);
    }

    pub fn on_history_cleared(&self) { self.as_backend().on_history_cleared(); }

    pub fn on_watcher_enabled(&self) { self.as_backend().on_watcher_enabled(); }

    pub fn on_watcher_disabled(&self) { self.as_backend().on_watcher_disabled(); }

    pub fn on_x11_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        self.as_backend().on_x11_connected(clipboard_kind, connection_info);
    }

    pub fn on_wayland_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        self.as_backend().on_wayland_connected(clipboard_kind, connection_info);
    }
}

impl NotificationWorker {
    pub async fn serve(self, shutdown_signal: sigfinn::Shutdown) {
        match self {
            Self::Desktop(worker) => worker.serve(shutdown_signal).await,
            #[cfg(test)]
            Self::Dummy(worker) => worker.serve(shutdown_signal).await,
        }
    }
}

impl clipcat_clipboard::EventObserver for Notification {
    fn on_connected(
        &self,
        backend_kind: clipcat_clipboard::ListenerKind,
        clipboard_kind: ClipboardKind,
        connection_info: &str,
    ) {
        match backend_kind {
            clipcat_clipboard::ListenerKind::X11 => {
                self.on_x11_connected(clipboard_kind, connection_info);
            }
            clipcat_clipboard::ListenerKind::Wayland => {
                self.on_wayland_connected(clipboard_kind, connection_info);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Notification;

    #[test]
    fn dummy_notification_can_be_constructed() {
        let (_notification, _worker) = Notification::new_dummy();
    }
}

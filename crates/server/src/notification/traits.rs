use clipcat_base::ClipboardKind;

pub trait NotificationBackend: Send + Sync {
    fn on_started(&self) {}

    fn on_image_fetched(&self, _size: usize, _width: usize, _height: usize) {}

    fn on_plaintext_fetched(&self, _character_count: usize) {}

    fn on_history_cleared(&self) {}

    fn on_watcher_enabled(&self) {}

    fn on_watcher_disabled(&self) {}

    fn on_x11_connected(&self, _clipboard_kind: ClipboardKind, _connection_info: &str) {}

    fn on_wayland_connected(&self, _clipboard_kind: ClipboardKind, _connection_info: &str) {}
}

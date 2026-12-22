use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use clipcat_base::{ClipboardKind, PROJECT_VERSION};
use notify_rust::Notification as DesktopNotification;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::notification::traits;

const EMBEDDED_ICON_PNG: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/icons/hicolor/128x128/apps/clipcat.png"
));

enum Event {
    DaemonStarted,
    HistoryCleared,
    WatcherEnabled,
    WatcherDisabled,
    X11Connected { clipboard_kind: ClipboardKind, connection_info: String },
    WaylandConnected { clipboard_kind: ClipboardKind, connection_info: String },
    ImageFetched { size: usize, width: usize, height: usize },
    PlaintextFetched { character_count: usize },
    Shutdown,
}

#[derive(Clone, Debug)]
pub struct Notification {
    event_sender: mpsc::UnboundedSender<Event>,
}

impl Notification {
    pub fn new(timeout: Duration, long_plaintext_length: usize) -> (Self, Worker) {
        let (event_sender, event_receiver) = mpsc::unbounded_channel();
        (
            Self { event_sender: event_sender.clone() },
            Worker { event_sender, event_receiver, timeout, long_plaintext_length },
        )
    }
}

impl traits::NotificationBackend for Notification {
    fn on_started(&self) { drop(self.event_sender.send(Event::DaemonStarted)); }

    fn on_image_fetched(&self, size: usize, width: usize, height: usize) {
        drop(self.event_sender.send(Event::ImageFetched { size, width, height }));
    }

    fn on_plaintext_fetched(&self, character_count: usize) {
        drop(self.event_sender.send(Event::PlaintextFetched { character_count }));
    }

    fn on_history_cleared(&self) { drop(self.event_sender.send(Event::HistoryCleared)); }

    fn on_watcher_enabled(&self) { drop(self.event_sender.send(Event::WatcherEnabled)); }

    fn on_watcher_disabled(&self) { drop(self.event_sender.send(Event::WatcherDisabled)); }

    fn on_x11_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        drop(self.event_sender.send(Event::X11Connected {
            clipboard_kind,
            connection_info: connection_info.to_owned(),
        }));
    }

    fn on_wayland_connected(&self, clipboard_kind: ClipboardKind, connection_info: &str) {
        drop(self.event_sender.send(Event::WaylandConnected {
            clipboard_kind,
            connection_info: connection_info.to_owned(),
        }));
    }
}

pub struct Worker {
    event_sender: mpsc::UnboundedSender<Event>,

    event_receiver: mpsc::UnboundedReceiver<Event>,

    timeout: Duration,

    long_plaintext_length: usize,
}

impl Worker {
    pub async fn serve(self, shutdown_token: CancellationToken) {
        let Self { event_sender, mut event_receiver, timeout, long_plaintext_length } = self;
        let icon = install_icon().await;
        let pid = std::process::id();

        drop(tokio::spawn({
            let shutdown_token = shutdown_token.clone();
            async move {
                shutdown_token.cancelled().await;
                drop(event_sender.send(Event::Shutdown));
            }
        }));

        loop {
            let maybe_event = event_receiver.recv().await;

            let mut prepare_to_shutdown = false;
            let body = match maybe_event {
                Some(Event::DaemonStarted) => {
                    format!("Daemon is running.\n(version: {PROJECT_VERSION}, PID: {pid})")
                }
                Some(Event::HistoryCleared) => "Clipboard history has been cleared.".to_string(),
                Some(Event::WatcherEnabled) => format!(
                    "{project} is watching clipboard.",
                    project = clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL
                ),
                Some(Event::WatcherDisabled) => format!(
                    "{project} is not watching clipboard.",
                    project = clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL
                ),
                Some(Event::X11Connected { connection_info, clipboard_kind }) => {
                    format!(
                        "Connected to X11 server.\n(clipboard kind: {clipboard_kind}, \
                         {connection_info})"
                    )
                }
                Some(Event::WaylandConnected { connection_info, clipboard_kind }) => {
                    format!(
                        "Connected to Wayland server.\n(clipboard kind: {clipboard_kind}, \
                         {connection_info})"
                    )
                }
                Some(Event::ImageFetched { size, width, height }) => {
                    format!(
                        "Fetched a new image.\n(size: {size}, width: {width}, height: {height})",
                        size = humansize::format_size(size, humansize::BINARY)
                    )
                }
                Some(Event::PlaintextFetched { character_count }) => {
                    if character_count >= long_plaintext_length && long_plaintext_length > 0 {
                        format!("Fetched a long plaintext.\n(size: {character_count})")
                    } else {
                        continue;
                    }
                }
                Some(Event::Shutdown) | None => {
                    prepare_to_shutdown = true;
                    format!("Daemon is shutting down.\n(version: {PROJECT_VERSION}, PID: {pid})")
                }
            };

            let notification = DesktopNotification::new()
                .summary(clipcat_base::NOTIFICATION_SUMMARY)
                .body(&body)
                .icon(&icon_path_uri(&icon))
                .timeout(timeout)
                .finalize();

            #[cfg(all(
                unix,
                not(any(
                    target_os = "macos",
                    target_os = "ios",
                    target_os = "android",
                    target_os = "emscripten"
                ))
            ))]
            if let Err(err) = notification.show_async().await {
                tracing::warn!("Could not send desktop notification, error: {err}");
            }

            #[cfg(target_os = "macos")]
            if let Err(err) = notification.show() {
                tracing::warn!("Could not send desktop notification, error: {err}");
            }

            if prepare_to_shutdown {
                break;
            }
        }
    }
}

impl clipcat_clipboard::EventObserver for Notification {
    fn on_connected(
        &self,
        listener_kind: clipcat_clipboard::ListenerKind,
        clipboard_kind: ClipboardKind,
        connection_info: &str,
    ) {
        match listener_kind {
            clipcat_clipboard::ListenerKind::X11 => {
                traits::NotificationBackend::on_x11_connected(
                    self,
                    clipboard_kind,
                    connection_info,
                );
            }
            clipcat_clipboard::ListenerKind::Wayland => {
                traits::NotificationBackend::on_wayland_connected(
                    self,
                    clipboard_kind,
                    connection_info,
                );
            }
        }
    }
}

async fn install_icon() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    tokio::task::spawn_blocking(move || write_icon_to(&base.join("clipcat")))
        .await
        .unwrap_or_else(|_| std::env::temp_dir().join("clipcat/notification-icon.png"))
}

fn icon_path_uri(path: &Path) -> String {
    let path = path.to_string_lossy();
    if path.starts_with("file://") {
        return path.into_owned();
    }
    if path.starts_with('/') {
        return format!("file://{path}");
    }
    path.into_owned()
}

fn write_icon_to(dir: &Path) -> PathBuf {
    let path = dir.join("notification-icon.png");

    if let Err(err) = std::fs::create_dir_all(dir) {
        tracing::warn!("Failed to create icon directory {}: {err}", dir.display());
        return path;
    }

    let tmp_path = dir.join("notification-icon.png.tmp");
    let write_result = std::fs::write(&tmp_path, EMBEDDED_ICON_PNG)
        .and_then(|()| std::fs::rename(&tmp_path, &path));
    if let Err(err) = write_result {
        drop(std::fs::remove_file(&tmp_path));
        tracing::warn!("Failed to write notification icon {}: {err}", path.display());
    }

    path
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{EMBEDDED_ICON_PNG, icon_path_uri, write_icon_to};

    #[test]
    fn test_write_icon_to_writes_png_file() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("clipcat-test-icon-{}-{nanos}", std::process::id()));
        let path = write_icon_to(&dir);

        assert_eq!(path, dir.join("notification-icon.png"));
        let bytes = std::fs::read(&path).expect("icon file should be readable");
        assert_eq!(bytes, EMBEDDED_ICON_PNG);
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let path2 = write_icon_to(&dir);
        let bytes2 = std::fs::read(&path2).expect("icon file should be readable after rewrite");
        assert_eq!(bytes2, EMBEDDED_ICON_PNG);

        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn test_icon_path_uri() {
        assert_eq!(
            icon_path_uri(Path::new("/tmp/clipcat-icon.png")),
            "file:///tmp/clipcat-icon.png"
        );
        assert_eq!(icon_path_uri(Path::new("file:///tmp/a.png")), "file:///tmp/a.png");
        assert_eq!(icon_path_uri(Path::new("clipcat")), "clipcat");
    }
}

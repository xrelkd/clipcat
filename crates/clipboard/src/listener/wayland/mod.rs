mod error;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use clipcat_base::{ClipFilter, utils::RetryInterval};
use wl_clipboard_rs::{
    paste::Seat,
    watch::{self, ClipboardEvent, Watcher},
};

pub use self::error::Error;
use crate::{
    ClipboardKind, ClipboardSubscribe,
    pubsub::{self, Subscriber},
};

const MAX_RETRY_COUNT: usize = 10 * 24 * 60 * 60;

/// A clipboard listener backed by the Wayland clipboard watcher.
pub struct Listener {
    is_running: Arc<AtomicBool>,
    cancel: Arc<std::sync::Mutex<Option<watch::CancelHandle>>>,
    thread: Option<thread::JoinHandle<Result<(), Error>>>,
    subscriber: Subscriber,
}

impl std::fmt::Debug for Listener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listener")
            .field("is_running", &self.is_running)
            .field(
                "has_cancel",
                &self.cancel.lock().ok().and_then(|g| g.as_ref().map(|_| ())).is_some(),
            )
            .field("thread", &self.thread.as_ref().map(|_| ()))
            .field("subscriber", &self.subscriber)
            .finish()
    }
}

impl Listener {
    /// Creates and starts a Wayland clipboard listener.
    ///
    /// The listener spawns a background thread that watches Wayland clipboard
    /// changes and publishes notifications to subscribers.
    ///
    /// # Errors
    ///
    /// This constructor currently always returns `Ok`; the `Result` is kept for
    /// platform parity.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "constructor keeps fallible signature for platform parity"
    )]
    pub fn new(
        clipboard_kind: ClipboardKind,
        clip_filter: Arc<ClipFilter>,
    ) -> Result<Self, crate::Error> {
        let (notifier, subscriber) = pubsub::new(clipboard_kind);
        let is_running = Arc::new(AtomicBool::new(true));
        let cancel = Arc::new(std::sync::Mutex::new(None));

        let thread =
            build_thread(is_running.clone(), cancel.clone(), clipboard_kind, notifier, clip_filter);
        Ok(Self { is_running, cancel, thread: Some(thread), subscriber })
    }
}

impl ClipboardSubscribe for Listener {
    type Subscriber = Subscriber;

    fn subscribe(&self) -> Result<Self::Subscriber, crate::Error> { Ok(self.subscriber.clone()) }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        if let Ok(mut guard) = self.cancel.lock()
            && let Some(handle) = guard.take()
        {
            handle.cancel();
        }

        tracing::info!(
            "Reap thread which listening to Wayland server (clipboard kind: {kind})",
            kind = self.subscriber.clipboard_kind()
        );
        drop(self.thread.take().map(thread::JoinHandle::join));
    }
}

fn build_thread(
    is_running: Arc<AtomicBool>,
    cancel: Arc<std::sync::Mutex<Option<watch::CancelHandle>>>,
    clipboard_kind: ClipboardKind,
    notifier: pubsub::Publisher,
    clip_filter: Arc<ClipFilter>,
) -> thread::JoinHandle<Result<(), Error>> {
    thread::Builder::new()
        .name(format!("{clipboard_kind:?}-listener"))
        .spawn(move || {
            let clipboard_type = match clipboard_kind {
                ClipboardKind::Clipboard => watch::ClipboardType::Regular,
                ClipboardKind::Primary => watch::ClipboardType::Primary,
                ClipboardKind::Secondary => {
                    return Err(Error::ClipboardKindNotSupported { kind: clipboard_kind });
                }
            };

            let mut retry_iter = new_retry_interval();

            while is_running.load(Ordering::Relaxed) {
                wait_for_wayland_socket(&is_running, clipboard_kind);
                if !is_running.load(Ordering::Relaxed) {
                    break;
                }

                let mut watcher = match Watcher::new(clipboard_type, Seat::Unspecified) {
                    Ok(watcher) => {
                        retry_iter = new_retry_interval();
                        watcher
                    }
                    Err(err) => {
                        let Some(interval) = retry_iter.next() else {
                            tracing::error!(
                                "Could not connect to Wayland server (clipboard kind: \
                                 {clipboard_kind}): {}",
                                format_error_chain(&err)
                            );
                            return Err(Error::WaylandWatcher { message: err.to_string() });
                        };
                        tracing::warn!(
                            "Wayland watcher init failed (clipboard kind: {clipboard_kind}): {},                              retry after {}ms",
                            format_error_chain(&err),
                            interval.as_millis()
                        );
                        sleep_with_cancel(&is_running, interval);
                        continue;
                    }
                };

                if let Ok(mut guard) = cancel.lock() {
                    *guard = Some(watcher.cancel_handle());
                }

                while is_running.load(Ordering::Relaxed) {
                    let event = match watcher.next_event() {
                        Ok(Some(event)) => event,
                        Ok(None) => {
                            drop(notifier);
                            return Ok(());
                        }
                        Err(err) => {
                            if is_running.load(Ordering::Relaxed) {
                                tracing::warn!(
                                    "Wayland watcher error (clipboard kind: {clipboard_kind}): {}",
                                    format_error_chain(&err)
                                );
                            }
                            break;
                        }
                    };

                    handle_clipboard_event(event, &clip_filter, &notifier);
                }

                if !is_running.load(Ordering::Relaxed) {
                    break;
                }
                let Some(interval) = retry_iter.next() else {
                    tracing::error!(
                        "Could not reconnect to Wayland server (clipboard kind: \
                         {clipboard_kind}), retry limit reached"
                    );
                    return Err(Error::WaylandWatcher {
                        message: "retry limit reached".to_owned(),
                    });
                };
                tracing::warn!(
                    "Reconnecting Wayland watcher (clipboard kind: {clipboard_kind}) after {}ms",
                    interval.as_millis()
                );
                sleep_with_cancel(&is_running, interval);
            }

            drop(notifier);
            Ok(())
        })
        .expect("build thread for listening Wayland clipboard")
}

fn handle_clipboard_event(
    event: ClipboardEvent<'_>,
    clip_filter: &ClipFilter,
    notifier: &pubsub::Publisher,
) {
    let mime_types = match event {
        ClipboardEvent::Changed { mime_types, .. } => mime_types,
        ClipboardEvent::Cleared { .. } => return,
    };

    if clip_filter.filter_sensitive_mime_type(mime_types.iter()) {
        tracing::info!("Sensitive content detected, ignore it");
        return;
    }

    let mut sorted = mime_types;
    sorted.sort_unstable_by_key(|format| {
        if format.starts_with("image/png") {
            0
        } else if format.starts_with("image") {
            1
        } else if format == "text/uri-list" {
            2
        } else if format.starts_with("text") {
            3
        } else {
            u8::MAX
        }
    });

    for mime_type in &sorted {
        if mime_type == "UTF8_STRING" {
            notifier.notify_all(mime::TEXT_PLAIN_UTF_8);
            return;
        }
        if let Ok(mime) = mime_type.parse() {
            notifier.notify_all(mime);
            return;
        }
    }

    // Some clipboard providers offer only non-standard MIME/type names.
    // Fall back so subscribers still observe the change.
    if !sorted.is_empty() {
        tracing::debug!("No parseable MIME type in clipboard event, using fallback");
        notifier.notify_all(mime::APPLICATION_OCTET_STREAM);
    }
}
fn new_retry_interval() -> RetryInterval {
    RetryInterval::new(MAX_RETRY_COUNT, Duration::from_secs(3))
        .add_phase(10, Duration::from_millis(100))
        .add_phase(50, Duration::from_millis(500))
        .add_phase(100, Duration::from_millis(2500))
}

fn wait_for_wayland_socket(is_running: &Arc<AtomicBool>, clipboard_kind: ClipboardKind) {
    let Some(display) = std::env::var_os("WAYLAND_DISPLAY") else {
        return;
    };
    let socket = std::path::PathBuf::from(&display);
    let socket = if socket.is_absolute() {
        socket
    } else {
        let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
            return;
        };
        std::path::PathBuf::from(runtime_dir).join(socket)
    };

    if socket.exists() {
        return;
    }

    tracing::info!(
        "Waiting for Wayland socket {} (clipboard kind: {clipboard_kind})",
        socket.display()
    );
    while is_running.load(Ordering::Relaxed) && !socket.exists() {
        thread::sleep(Duration::from_millis(200));
    }
    if is_running.load(Ordering::Relaxed) {
        tracing::info!(
            "Wayland socket {} is available (clipboard kind: {clipboard_kind})",
            socket.display()
        );
    }
}

fn format_error_chain(err: &dyn std::error::Error) -> String {
    let mut message = err.to_string();
    let mut source = err.source();
    while let Some(current) = source {
        message.push_str(": ");
        message.push_str(&current.to_string());
        source = current.source();
    }
    message
}

fn sleep_with_cancel(is_running: &Arc<AtomicBool>, duration: Duration) {
    let step = Duration::from_millis(100);
    let mut remaining = duration;
    while is_running.load(Ordering::Relaxed) && remaining > Duration::ZERO {
        let sleep_for = remaining.min(step);
        thread::sleep(sleep_for);
        remaining = remaining.saturating_sub(sleep_for);
    }
}

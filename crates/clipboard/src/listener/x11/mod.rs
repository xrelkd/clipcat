mod context;
mod error;

use std::{
    os::fd::AsRawFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use clipcat_base::{ClipFilter, utils::RetryInterval};
use snafu::ResultExt;
use x11rb::protocol::Event as X11Event;

pub use self::error::Error;
use self::{context::Context, error::InitializeMioPollSnafu};
use crate::{
    ClipboardKind, ClipboardSubscribe, ListenerKind,
    listener::common,
    pubsub::{self, Subscriber},
    traits::EventObserver,
};

const CONTEXT_TOKEN: mio::Token = mio::Token(0);

/// A clipboard listener backed by X11/XFixes selection notifications.
#[derive(Debug)]
pub struct Listener {
    is_running: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<Result<(), Error>>>,
    subscriber: Subscriber,
}

impl Listener {
    /// Creates and starts an X11 clipboard listener.
    ///
    /// The listener spawns a background thread that watches X11 selection
    /// changes and publishes notifications to subscribers.
    ///
    /// # Errors
    ///
    /// Returns an [`crate::Error`] when the X11 connection or listener
    /// initialization fails.
    pub fn new(
        display_name: Option<String>,
        clipboard_kind: ClipboardKind,
        clip_filter: Arc<ClipFilter>,
        event_observers: Vec<Arc<dyn EventObserver>>,
    ) -> Result<Self, crate::Error> {
        let (notifier, subscriber) = pubsub::new(clipboard_kind);
        let is_running = Arc::new(AtomicBool::new(true));

        tracing::info!("Connecting X11 server (clipboard kind: {clipboard_kind})");
        let context = Context::new(display_name, clipboard_kind)?;

        tracing::info!("Connected to X11 server (clipboard kind: {clipboard_kind})");
        for observer in &event_observers {
            observer.on_connected(ListenerKind::X11, clipboard_kind, &context.display_name());
        }

        let thread =
            build_thread(is_running.clone(), context, notifier, clip_filter, event_observers);

        Ok(Self { is_running, thread: Some(thread), subscriber })
    }
}

impl ClipboardSubscribe for Listener {
    type Subscriber = Subscriber;

    fn subscribe(&self) -> Result<Self::Subscriber, crate::Error> { Ok(self.subscriber.clone()) }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.is_running.store(false, Ordering::Release);

        tracing::info!(
            "Reap thread which listening to X11 server (clipboard kind: {kind})",
            kind = self.subscriber.clipboard_kind()
        );
        drop(self.thread.take().map(thread::JoinHandle::join));
    }
}

fn build_thread(
    is_running: Arc<AtomicBool>,
    mut context: Context,
    notifier: pubsub::Publisher,
    clip_filter: Arc<ClipFilter>,
    event_observers: Vec<Arc<dyn EventObserver>>,
) -> thread::JoinHandle<Result<(), Error>> {
    let retry_interval = common::default_retry_interval();

    thread::Builder::new()
        .name(format!("{kind}-listener", kind = context.clipboard_kind()))
        .spawn(move || {
            let mut poll = mio::Poll::new().context(InitializeMioPollSnafu)?;
            let mut events = mio::Events::with_capacity(1024);

            poll.registry()
                .register(
                    &mut mio::unix::SourceFd(&context.as_raw_fd()),
                    CONTEXT_TOKEN,
                    mio::Interest::READABLE,
                )
                .context(error::RegisterIoResourceSnafu)?;

            while is_running.load(Ordering::Relaxed) {
                tracing::trace!("Wait for readiness events");

                if let Err(err) = poll.poll(&mut events, Some(Duration::from_millis(200))) {
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    tracing::error!(
                        "Error occurred while polling for readiness event, error: {err}"
                    );
                }

                // Drain every queued event on each wake-up, the 200 ms timeout
                // included: mio is edge-triggered and x11rb buffers every event
                // one socket read returns (also those read while waiting for a
                // TARGETS reply), so taking one event per readiness left the
                // rest unseen until more X11 traffic arrived, one clipboard
                // change late.
                loop {
                    match context.poll_for_event() {
                        Ok(X11Event::XfixesSelectionNotify(_event)) => {
                            match context.get_available_formats() {
                                Ok(mut formats) => {
                                    // filter sensitive content
                                    if clip_filter.filter_sensitive_mime_type(formats.iter()) {
                                        tracing::info!("Sensitive content detected, ignore it");
                                        continue;
                                    }

                                    if formats.is_empty() {
                                        notifier.notify_unavailable();
                                    } else if let Some(mime) = common::select_mime(&mut formats) {
                                        notifier.notify_all(mime);
                                    } else {
                                        // Some clipboard providers offer only
                                        // non-standard MIME/type names. Fall
                                        // back so subscribers still observe the
                                        // change.
                                        tracing::debug!(
                                            "No parseable MIME type in clipboard event, using \
                                             fallback"
                                        );
                                        notifier.notify_all(mime::APPLICATION_OCTET_STREAM);
                                    }
                                }
                                Err(err) => {
                                    tracing::warn!(
                                        "Clipboard is changed but we could not get available \
                                         formats, error: {err}"
                                    );
                                    notifier.notify_unavailable();
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(Error::NoEvent) => break,
                        Err(err) => {
                            tracing::warn!("{err}, try to re-connect");
                            if let Err(err) = try_reconnect(
                                &poll,
                                &mut context,
                                retry_interval.clone(),
                                &is_running,
                            ) {
                                drop(notifier);
                                return Err(err);
                            }
                            for observer in &event_observers {
                                observer.on_connected(
                                    ListenerKind::X11,
                                    context.clipboard_kind(),
                                    &context.display_name(),
                                );
                            }
                            break;
                        }
                    }
                }
            }

            drop(notifier);
            Ok(())
        })
        .expect("build thread for listening X11 clipboard")
}

#[inline]
fn try_reconnect(
    poll: &mio::Poll,
    context: &mut Context,
    retry_interval: RetryInterval,
    is_running: &Arc<AtomicBool>,
) -> Result<(), Error> {
    poll.registry()
        .deregister(&mut mio::unix::SourceFd(&context.as_raw_fd()))
        .context(error::DeregisterIoResourceSnafu)?;

    let max_retry_count = retry_interval.limit();
    for interval in retry_interval {
        if let Err(err) = context.reconnect() {
            if !is_running.load(Ordering::Relaxed) {
                tracing::warn!(
                    "Listener is about to quit, no need to re-connect to X11 server (clipboard \
                     kind: {kind})",
                    kind = context.clipboard_kind()
                );
                return Err(Error::ListenerIsClosing);
            }
            tracing::warn!(
                "{err}, try to re-connect after {n}ms (clipboard kind: {kind})",
                n = interval.as_millis(),
                kind = context.clipboard_kind()
            );
            thread::sleep(interval);
        } else {
            poll.registry()
                .register(
                    &mut mio::unix::SourceFd(&context.as_raw_fd()),
                    CONTEXT_TOKEN,
                    mio::Interest::READABLE,
                )
                .context(error::RegisterIoResourceSnafu)?;

            tracing::info!(
                "Re-connected to X11 server! (clipboard kind: {kind})",
                kind = context.clipboard_kind()
            );
            return Ok(());
        }
    }
    tracing::error!(
        "Could not connect to X11 server (clipboard kind: {kind})",
        kind = context.clipboard_kind()
    );
    Err(Error::RetryLimitReached { value: max_retry_count })
}

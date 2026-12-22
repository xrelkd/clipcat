mod error;
mod options;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use clipcat_base::{ClipEntry, ClipFilter, ClipboardContent, ClipboardKind, ClipboardWatcherState};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

pub use self::{
    Worker as ClipboardWatcherWorker,
    error::Error,
    options::{Error as ClipboardWatcherOptionsError, Options as ClipboardWatcherOptions},
};
use crate::{
    notification,
    platform_clipboard::{Error as PlatformClipboardError, PlatformClipboard},
};

#[derive(Clone)]
pub struct ClipboardWatcher {
    is_watching: Arc<AtomicBool>,
    clip_sender: broadcast::Sender<ClipEntry>,
    notification: notification::Notification,
}

impl ClipboardWatcher {
    pub fn new(
        platform_clipboard: Arc<dyn PlatformClipboard>,
        opts: ClipboardWatcherOptions,
        clip_filter: Arc<ClipFilter>,
        notification: notification::Notification,
    ) -> (Self, ClipboardWatcherWorker) {
        let (clip_sender, _event_receiver) = broadcast::channel(16);
        let is_watching = Arc::new(AtomicBool::new(true));
        let watcher = Self {
            is_watching: is_watching.clone(),
            clip_sender: clip_sender.clone(),
            notification,
        };
        let worker = ClipboardWatcherWorker {
            platform_clipboard,
            clip_sender,
            clip_filter,
            is_watching,
            opts,
        };
        (watcher, worker)
    }

    #[inline]
    pub fn subscribe(&self) -> broadcast::Receiver<ClipEntry> { self.clip_sender.subscribe() }

    #[inline]
    pub fn enable(&self) {
        self.is_watching.store(true, Ordering::Release);
        self.notification.on_watcher_enabled();
        tracing::info!("ClipboardWatcher is watching for clipboard event");
    }

    #[inline]
    pub fn disable(&self) {
        self.is_watching.store(false, Ordering::Release);
        self.notification.on_watcher_disabled();
        tracing::info!("ClipboardWatcher is not watching for clipboard event");
    }

    #[inline]
    pub fn toggle(&self) {
        if self.is_watching() {
            self.disable();
        } else {
            self.enable();
        }
    }

    #[inline]
    #[must_use]
    pub fn is_watching(&self) -> bool { self.is_watching.load(Ordering::Acquire) }

    #[inline]
    #[must_use]
    pub fn state(&self) -> ClipboardWatcherState {
        if self.is_watching() {
            ClipboardWatcherState::Enabled
        } else {
            ClipboardWatcherState::Disabled
        }
    }
}

pub struct Worker {
    platform_clipboard: Arc<dyn PlatformClipboard>,
    clip_sender: broadcast::Sender<ClipEntry>,
    clip_filter: Arc<ClipFilter>,
    is_watching: Arc<AtomicBool>,
    opts: ClipboardWatcherOptions,
}

impl Worker {
    /// # Errors
    #[expect(
        clippy::cognitive_complexity,
        reason = "Watcher serves many branches; refactoring would reduce readability"
    )]
    async fn load_initial_contents(
        platform_clipboard: &Arc<dyn PlatformClipboard>,
        clip_sender: &broadcast::Sender<ClipEntry>,
        clip_filter: &Arc<ClipFilter>,
        enabled_kinds: &[bool; ClipboardKind::MAX_LENGTH],
        current_contents: &mut [ClipboardContent; ClipboardKind::MAX_LENGTH],
    ) -> Result<(), Error> {
        for (kind, enable) in enabled_kinds
            .iter()
            .enumerate()
            .map(|(kind, &enable)| (ClipboardKind::from(kind), enable))
        {
            if enable {
                match platform_clipboard.list_mime_types(kind).await {
                    Ok(mime_types) if clip_filter.filter_sensitive_mime_type(mime_types.iter()) => {
                        tracing::info!(
                            "Sensitive content detected while loading initial {kind} clipboard, \
                             ignore it"
                        );
                        continue;
                    }
                    Ok(_mime_types) => {}
                    Err(error) => {
                        tracing::debug!(
                            "Failed to list MIME types for initial {kind} clipboard, fallback to \
                             content loading: {error}"
                        );
                    }
                }

                match platform_clipboard.load(kind, None).await {
                    Ok(data) => {
                        if !clip_filter.filter_clipboard_content(data.as_ref()) {
                            current_contents[usize::from(kind)] = data.clone();
                            if let Err(_err) = clip_sender
                                .send(ClipEntry::from_clipboard_content(data, kind, None))
                            {
                                tracing::info!("ClipEntry receiver is closed.");
                                return Err(Error::SendClipEntry);
                            }
                        }
                    }
                    Err(
                        PlatformClipboardError::EmptyClipboard
                        | PlatformClipboardError::MatchMime { .. }
                        | PlatformClipboardError::UnknownContentType
                        | PlatformClipboardError::UnsupportedClipboardKind { .. },
                    ) => {}
                    Err(error) => {
                        tracing::error!("Failed to load clipboard, error: {error}");
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn serve(self, shutdown_token: CancellationToken) -> Result<(), Error> {
        let enabled_kinds = self.opts.get_enable_kinds();
        let Self { platform_clipboard, is_watching, clip_sender, clip_filter, .. } = self;
        let mut subscriber = platform_clipboard.subscribe()?;
        let mut current_contents: [ClipboardContent; ClipboardKind::MAX_LENGTH] =
            [ClipboardContent::default(), ClipboardContent::default(), ClipboardContent::default()];

        Self::load_initial_contents(
            &platform_clipboard,
            &clip_sender,
            &clip_filter,
            &enabled_kinds,
            &mut current_contents,
        )
        .await?;

        let (mut event_rx, forward_handle, shutdown_handle) = {
            let (event_tx, event_rx) = tokio::sync::mpsc::unbounded_channel();
            let forward_handle = tokio::spawn({
                let event_tx = event_tx.clone();
                async move {
                    while let Some((kind, mime)) = subscriber.next().await {
                        if event_tx.send(Event::Clipboard { kind, mime }).is_err() {
                            return;
                        }
                    }
                    drop(event_tx.send(Event::SubscriberClosed));
                }
            });
            let shutdown_handle = tokio::spawn(async move {
                shutdown_token.cancelled().await;
                drop(event_tx.send(Event::Shutdown));
            });
            (event_rx, forward_handle, shutdown_handle)
        };

        let mut result = Ok(());
        while let Some(event) = event_rx.recv().await {
            match event {
                Event::Shutdown => break,
                Event::SubscriberClosed => {
                    result = Err(Error::SubscriberClosed);
                    break;
                }
                Event::Clipboard { kind, mime } => {
                    if is_watching.load(Ordering::Relaxed) && enabled_kinds[usize::from(kind)] {
                        match platform_clipboard.load(kind, Some(mime)).await {
                            Ok(new_content)
                                if !clip_filter.filter_clipboard_content(new_content.as_ref())
                                    && current_contents[usize::from(kind)] != new_content =>
                            {
                                current_contents[usize::from(kind)] = new_content.clone();
                                let clip =
                                    ClipEntry::from_clipboard_content(new_content, kind, None);
                                if let Err(_err) = clip_sender.send(clip) {
                                    tracing::info!("ClipEntry receiver is closed.");
                                    result = Err(Error::SendClipEntry);
                                    break;
                                }
                            }
                            Ok(_)
                            | Err(
                                PlatformClipboardError::EmptyClipboard
                                | PlatformClipboardError::MatchMime { .. }
                                | PlatformClipboardError::UnknownContentType,
                            ) => {}
                            Err(error) => {
                                tracing::error!("Failed to load clipboard, error: {error}");
                            }
                        }
                    }
                }
            }
        }

        forward_handle.abort();
        shutdown_handle.abort();
        result
    }
}

enum Event {
    Clipboard { kind: ClipboardKind, mime: mime::Mime },
    Shutdown,
    SubscriberClosed,
}

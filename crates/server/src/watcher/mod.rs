mod error;
mod options;
mod transform;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use clipcat_base::{ClipEntry, ClipFilter, ClipboardContent, ClipboardKind, ClipboardWatcherState};
use clipcat_clipboard::ClipboardChange;
use tokio::{
    sync::{broadcast, mpsc},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

pub use self::{
    Worker as ClipboardWatcherWorker,
    error::Error,
    options::{Error as ClipboardWatcherOptionsError, Options as ClipboardWatcherOptions},
    transform::{Error as ClipboardTransformError, TextTransformer, TransformRule},
};
use crate::{
    notification, platform_clipboard,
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
        text_transformer: Arc<TextTransformer>,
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
            text_transformer,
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
    text_transformer: Arc<TextTransformer>,
    is_watching: Arc<AtomicBool>,
    opts: ClipboardWatcherOptions,
}

impl Worker {
    pub async fn serve(self, shutdown_token: CancellationToken) -> Result<(), Error> {
        let enabled_kinds = self.opts.get_enable_kinds();
        let preserve_last_content_on_unavailable = self.opts.preserve_last_content_on_unavailable;
        let Self {
            platform_clipboard,
            is_watching,
            clip_sender,
            clip_filter,
            text_transformer,
            ..
        } = self;
        let subscriber = platform_clipboard.subscribe()?;
        let mut current_contents: [ClipboardContent; ClipboardKind::MAX_LENGTH] =
            [ClipboardContent::default(), ClipboardContent::default(), ClipboardContent::default()];

        Self::load_initial_contents(
            &platform_clipboard,
            &clip_sender,
            &clip_filter,
            &text_transformer,
            &enabled_kinds,
            &mut current_contents,
        )
        .await?;

        let (mut event_rx, mut tasks) = Self::spawn_event_sources(subscriber, shutdown_token);

        let mut result = Ok(());
        while let Some(event) = event_rx.recv().await {
            match event {
                Event::Shutdown => break,
                Event::SubscriberClosed => {
                    result = Err(Error::SubscriberClosed);
                    break;
                }
                Event::Clipboard { kind, change } => {
                    if !is_watching.load(Ordering::Relaxed) || !enabled_kinds[usize::from(kind)] {
                        continue;
                    }
                    match change {
                        ClipboardChange::Available(mime) => {
                            if let Err(err) = Self::handle_available_change(
                                &platform_clipboard,
                                &clip_sender,
                                &clip_filter,
                                &text_transformer,
                                &mut current_contents,
                                kind,
                                mime,
                            )
                            .await
                            {
                                result = Err(err);
                                break;
                            }
                        }
                        ClipboardChange::Unavailable => {
                            Self::handle_unavailable_change(
                                &platform_clipboard,
                                preserve_last_content_on_unavailable,
                                &current_contents[usize::from(kind)],
                                kind,
                            )
                            .await;
                        }
                    }
                }
            }
        }

        while tasks.try_join_next().is_some() {}
        result
    }

    async fn load_initial_contents(
        platform_clipboard: &Arc<dyn PlatformClipboard>,
        clip_sender: &broadcast::Sender<ClipEntry>,
        clip_filter: &Arc<ClipFilter>,
        text_transformer: &TextTransformer,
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
                        let data = text_transformer.apply(data);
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

    #[inline]
    fn spawn_event_sources(
        mut subscriber: platform_clipboard::Subscriber,
        shutdown_token: CancellationToken,
    ) -> (mpsc::UnboundedReceiver<Event>, JoinSet<()>) {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let mut tasks = JoinSet::new();
        let _abort_handle = tasks.spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown_token.cancelled() => {
                        drop(event_tx.send(Event::Shutdown));
                        break;
                    }
                    maybe_event = subscriber.next() => {
                        if let Some((kind, change)) = maybe_event {
                            if event_tx.send(Event::Clipboard { kind, change }).is_err() {
                                break;
                            }
                        } else {
                            drop(event_tx.send(Event::SubscriberClosed));
                            break;
                        }
                    }
                }
            }
        });
        (event_rx, tasks)
    }

    #[inline]
    async fn handle_available_change(
        platform_clipboard: &Arc<dyn PlatformClipboard>,
        clip_sender: &broadcast::Sender<ClipEntry>,
        clip_filter: &Arc<ClipFilter>,
        text_transformer: &TextTransformer,
        current_contents: &mut [ClipboardContent; ClipboardKind::MAX_LENGTH],
        kind: ClipboardKind,
        mime: mime::Mime,
    ) -> Result<(), Error> {
        match platform_clipboard.load(kind, Some(mime)).await {
            Ok(new_content) => {
                let new_content = text_transformer.apply(new_content);
                if !clip_filter.filter_clipboard_content(new_content.as_ref())
                    && current_contents[usize::from(kind)] != new_content
                {
                    current_contents[usize::from(kind)] = new_content.clone();
                    let clip = ClipEntry::from_clipboard_content(new_content, kind, None);
                    if clip_sender.send(clip).is_err() {
                        tracing::info!("ClipEntry receiver is closed.");
                        return Err(Error::SendClipEntry);
                    }
                }
            }
            Err(
                PlatformClipboardError::EmptyClipboard
                | PlatformClipboardError::MatchMime { .. }
                | PlatformClipboardError::UnknownContentType,
            ) => {}
            Err(error) => tracing::error!("Failed to load clipboard, error: {error}"),
        }
        Ok(())
    }

    #[inline]
    async fn handle_unavailable_change(
        platform_clipboard: &Arc<dyn PlatformClipboard>,
        preserve_last_content_on_unavailable: bool,
        last_content: &ClipboardContent,
        kind: ClipboardKind,
    ) {
        if !Self::should_restore_last_content(
            preserve_last_content_on_unavailable,
            kind,
            last_content,
        ) {
            return;
        }

        match platform_clipboard.store(kind, last_content.clone()).await {
            Ok(()) => tracing::debug!(
                "Restored last {kind} clipboard content after it became unavailable"
            ),
            Err(error) => tracing::warn!(
                "Failed to restore last {kind} clipboard content after it became unavailable: \
                 {error}"
            ),
        }
    }

    #[inline]
    const fn should_restore_last_content(
        preserve_last_content_on_unavailable: bool,
        kind: ClipboardKind,
        last_content: &ClipboardContent,
    ) -> bool {
        preserve_last_content_on_unavailable
            && matches!(kind, ClipboardKind::Clipboard)
            && !last_content.is_empty()
    }
}

enum Event {
    Clipboard { kind: ClipboardKind, change: ClipboardChange },
    Shutdown,
    SubscriberClosed,
}

#[cfg(test)]
mod tests {
    use clipcat_base::{ClipboardContent, ClipboardKind};

    use super::Worker;

    #[test]
    fn restore_only_for_enabled_clipboard_with_content() {
        let content = ClipboardContent::Plaintext("hello".to_owned());
        assert!(Worker::should_restore_last_content(true, ClipboardKind::Clipboard, &content));
        assert!(!Worker::should_restore_last_content(false, ClipboardKind::Clipboard, &content));
        assert!(!Worker::should_restore_last_content(true, ClipboardKind::Primary, &content));
        assert!(!Worker::should_restore_last_content(
            true,
            ClipboardKind::Clipboard,
            &ClipboardContent::default()
        ));
    }
}

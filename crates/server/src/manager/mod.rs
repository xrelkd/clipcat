mod error;
mod state;

use std::sync::Arc;

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardKind};
use snafu::ResultExt;
use tokio::sync::{Mutex, broadcast};

pub use self::error::Error;
use self::state::ClipboardManagerState;
use crate::{backend::ClipboardBackend, notification};

#[derive(Clone)]
pub struct ClipboardManager {
    state: Arc<Mutex<ClipboardManagerState>>,
}

impl ClipboardManager {
    pub fn with_capacity(
        backend: Arc<dyn ClipboardBackend>,
        capacity: usize,
        primary_threshold: time::Duration,
        notification: notification::NotificationHandle,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(ClipboardManagerState::new(
                backend,
                capacity,
                primary_threshold,
                notification,
            ))),
        }
    }

    pub async fn subscribe(&self) -> broadcast::Receiver<ClipEntry> {
        self.state.lock().await.subscribe()
    }

    #[cfg(test)]
    pub fn new(
        backend: Arc<dyn ClipboardBackend>,
        notification: notification::NotificationHandle,
    ) -> Self {
        Self::with_capacity(
            backend,
            state::DEFAULT_CAPACITY,
            time::Duration::milliseconds(0),
            notification,
        )
    }

    pub async fn capacity(&self) -> usize { self.state.lock().await.capacity() }

    pub async fn import(&self, clips: &[ClipEntry]) { self.state.lock().await.import(clips); }

    pub async fn insert_snippets(&self, snippets: &[ClipEntry]) {
        self.state.lock().await.insert_snippets(snippets);
    }

    pub async fn export(&self, with_snippets: bool) -> Vec<ClipEntry> {
        self.state.lock().await.export(with_snippets)
    }

    pub async fn list(&self, preview_length: usize) -> Vec<ClipEntryMetadata> {
        self.state.lock().await.list(preview_length)
    }

    pub async fn get(&self, id: u64) -> Option<ClipEntry> { self.state.lock().await.get(id) }

    pub async fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        self.state.lock().await.get_current_clip(kind)
    }

    pub async fn insert(&self, data: ClipEntry) -> u64 { self.state.lock().await.insert(data) }

    pub async fn len(&self) -> usize { self.state.lock().await.len() }

    #[cfg(test)]
    pub async fn is_empty(&self) -> bool { self.state.lock().await.is_empty() }

    pub async fn remove_snippet(&self, id: u64) -> bool {
        self.state.lock().await.remove_snippet(id)
    }

    pub async fn remove(&self, id: u64) -> bool { self.state.lock().await.remove(id) }

    pub async fn clear(&self) { self.state.lock().await.clear(); }

    pub async fn replace(&self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        self.state.lock().await.replace(old_id, data, mime)
    }

    pub async fn mark(&self, id: u64, clipboard_kind: ClipboardKind) -> Result<bool, Error> {
        let (backend, clip) = {
            let mut state = self.state.lock().await;
            let clip = state.prepare_mark(id, clipboard_kind);
            (state.backend(), clip)
        };

        let Some(clip) = clip else {
            return Ok(false);
        };

        backend
            .store(clipboard_kind, clip.as_ref().clone())
            .await
            .context(error::StoreClipboardContentSnafu)?;
        Ok(true)
    }

    pub async fn is_snippet(&self, id: u64) -> bool { self.state.lock().await.is_snippet(id) }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, sync::Arc, time::Duration};

    use clipcat_base::{ClipEntry, ClipboardKind};
    use tokio::sync::broadcast::error::TryRecvError;

    use crate::{
        backend::LocalClipboardBackend,
        manager::ClipboardManager,
        notification::{DummyNotification, NotificationHandle},
    };

    fn create_clips(n: usize) -> Vec<ClipEntry> {
        (0..n)
            .map(|i| {
                std::thread::sleep(Duration::from_millis(1));
                ClipEntry::from_string(i, ClipboardKind::Primary)
            })
            .collect()
    }

    #[tokio::test]
    async fn test_construction() {
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let backend = Arc::new(LocalClipboardBackend::new());
        let mgr = ClipboardManager::new(backend, notification.clone());
        assert!(mgr.is_empty().await);
        assert_eq!(mgr.len().await, 0);
        assert_eq!(mgr.capacity().await, super::state::DEFAULT_CAPACITY);
        assert!(mgr.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_none());

        let cap = 20;
        let backend = Arc::new(LocalClipboardBackend::new());
        let mgr = ClipboardManager::with_capacity(
            backend,
            cap,
            time::Duration::milliseconds(0),
            notification,
        );
        assert!(mgr.is_empty().await);
        assert_eq!(mgr.len().await, 0);
        assert_eq!(mgr.capacity().await, cap);
        assert!(mgr.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_none());
    }

    #[tokio::test]
    async fn test_capacity() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let cap = 10;
        let mgr = ClipboardManager::with_capacity(
            backend,
            cap,
            time::Duration::milliseconds(0),
            notification,
        );
        assert_eq!(mgr.len().await, 0);
        assert_eq!(mgr.capacity().await, cap);

        let n = 20;
        let clips = create_clips(n);
        for clip in clips {
            let _ = mgr.insert(clip).await;
        }

        assert_eq!(mgr.len().await, cap);
        assert_eq!(mgr.capacity().await, cap);

        let n = 25;
        let clips = create_clips(n);
        mgr.import(&clips).await;

        assert_eq!(mgr.len().await, cap);
        assert_eq!(mgr.capacity().await, cap);

        let mut exported = mgr.export(false).await;
        exported.sort_unstable();
        let mut clips = clips[(n - mgr.capacity().await)..].to_vec();
        clips.sort_unstable();
        assert_eq!(exported.len(), clips.len());
        assert_eq!(exported, clips);
    }

    #[tokio::test]
    async fn test_insert() {
        let n = 20;
        let clips = create_clips(n);
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);
        for clip in &clips {
            let _ = mgr.insert(clip.clone()).await;
        }

        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_some());
        assert_eq!(mgr.get_current_clip(ClipboardKind::Primary).await, clips.last().cloned());
        assert_eq!(mgr.len().await, n);

        let dumped = mgr.export(false).await.into_iter().collect::<HashSet<_>>();
        let clips = clips.into_iter().collect::<HashSet<_>>();

        assert_eq!(dumped, clips);
    }

    #[tokio::test]
    async fn test_import() {
        let n = 10;
        let mut clips = create_clips(n);
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::with_capacity(
            backend,
            20,
            time::Duration::milliseconds(0),
            notification,
        );

        mgr.import(&clips).await;
        assert_eq!(mgr.len().await, n);

        assert!(mgr.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_none());
        assert_eq!(mgr.len().await, n);

        let mut exported = mgr.export(false).await;
        clips.sort_unstable();
        exported.sort_unstable();

        assert_eq!(exported.len(), clips.len());
    }

    #[tokio::test]
    async fn test_replace() {
        const MIME: mime::Mime = mime::TEXT_PLAIN_UTF_8;

        let data1 = "ABCDEFG";
        let data2 = "АБВГД";
        let clip = ClipEntry::new(data1.as_bytes(), &MIME, ClipboardKind::Clipboard, None).unwrap();
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);
        let old_id = mgr.insert(clip).await;
        assert_eq!(mgr.len().await, 1);

        let (ok, new_id) = mgr.replace(old_id, data2.as_bytes(), &MIME).await;
        assert!(ok);
        assert_ne!(old_id, new_id);
        assert_eq!(mgr.len().await, 1);

        let clip = mgr.get(new_id).await.unwrap();
        assert_eq!(clip.as_bytes(), data2.as_bytes());
        assert_eq!(clip.kind(), ClipboardKind::Clipboard);
    }

    #[tokio::test]
    async fn test_remove() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);
        assert_eq!(mgr.len().await, 0);
        assert!(!mgr.remove(43).await);

        let clip = ClipEntry::from_string("АБВГДЕ", ClipboardKind::Primary);
        let id = mgr.insert(clip).await;
        assert_eq!(mgr.len().await, 1);
        assert!(mgr.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_some());

        let ok = mgr.remove(id).await;
        assert!(ok);
        assert_eq!(mgr.len().await, 0);
        assert!(mgr.get_current_clip(ClipboardKind::Clipboard).await.is_none());
        assert!(mgr.get_current_clip(ClipboardKind::Primary).await.is_none());

        let ok = mgr.remove(id).await;
        assert!(!ok);
    }

    #[tokio::test]
    async fn test_clear() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let n = 20;
        let clips = create_clips(n);
        let mgr = ClipboardManager::new(backend, notification);

        mgr.import(&clips).await;
        assert!(!mgr.is_empty().await);
        assert_eq!(mgr.len().await, n);

        mgr.clear().await;
        assert!(mgr.is_empty().await);
        assert_eq!(mgr.len().await, 0);
    }

    #[tokio::test]
    async fn test_capacity_zero_disables_history() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let cap = 0;
        let mgr = ClipboardManager::with_capacity(
            backend,
            cap,
            time::Duration::milliseconds(0),
            notification,
        );
        assert_eq!(mgr.capacity().await, cap);

        let clips = create_clips(5);
        for clip in clips {
            let _ = mgr.insert(clip).await;
        }

        assert_eq!(mgr.len().await, 0, "With capacity 0, clips should be immediately evicted");
        assert!(mgr.export(false).await.is_empty(), "exported clips should be empty");
    }

    #[tokio::test]
    async fn test_subscribe_receives_inserted_clips() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);
        let mut rx = mgr.subscribe().await;

        let clips = create_clips(3);
        let ids: Vec<u64> = clips.iter().map(ClipEntry::id).collect();
        for clip in clips {
            let _ = mgr.insert(clip).await;
        }

        for expected_id in ids {
            let received = rx.try_recv().expect("subscriber should receive event");
            assert_eq!(received.id(), expected_id);
        }
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[tokio::test]
    async fn test_subscribe_no_subscriber_does_not_panic() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);

        for clip in create_clips(5) {
            let _ = mgr.insert(clip).await;
        }
        assert_eq!(mgr.len().await, 5);
    }

    #[tokio::test]
    async fn test_subscribe_receives_replaced_clip() {
        const MIME: mime::Mime = mime::TEXT_PLAIN_UTF_8;

        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::new(backend, notification);
        let old_id = mgr
            .insert(ClipEntry::new(b"original", &MIME, ClipboardKind::Clipboard, None).unwrap())
            .await;

        let mut rx = mgr.subscribe().await;
        let (ok, new_id) = mgr.replace(old_id, b"transformed", &MIME).await;
        assert!(ok);

        let received = rx.try_recv().expect("subscriber should receive replace event");
        assert_eq!(received.id(), new_id);
        assert_eq!(received.as_bytes(), b"transformed");
        assert_eq!(rx.try_recv().unwrap_err(), TryRecvError::Empty);
    }

    #[tokio::test]
    async fn test_subscribe_lagged_when_overrun() {
        let backend = Arc::new(LocalClipboardBackend::new());
        let notification: NotificationHandle = Arc::new(DummyNotification::default());
        let mgr = ClipboardManager::with_capacity(
            backend,
            super::state::channel_capacity() * 2,
            time::Duration::milliseconds(0),
            notification,
        );
        let mut rx = mgr.subscribe().await;

        for clip in create_clips(super::state::channel_capacity() + 5) {
            let _ = mgr.insert(clip).await;
        }

        match rx.try_recv() {
            Err(TryRecvError::Lagged(_)) => {}
            other => panic!("expected Lagged error, got {other:?}"),
        }
    }
}

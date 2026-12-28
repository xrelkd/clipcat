use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use parking_lot::{Condvar, Mutex};

use crate::{ClipboardKind, ClipboardWait, Error};

type StateData = Mutex<SharedState>;

/// Creates a paired publisher and subscriber for clipboard change
/// notifications.
pub fn new(kind: ClipboardKind) -> (Publisher, Subscriber) {
    let inner = Arc::new((
        Mutex::new(SharedState { status: State::Running, seq: 0, change: None }),
        Condvar::new(),
    ));
    let publisher = Publisher(inner.clone());
    let subscriber = Subscriber { inner, kind, seen_seq: AtomicU64::new(0) };
    (publisher, subscriber)
}

#[derive(Clone, Copy, Debug)]
enum State {
    Running,
    Stopped,
}

/// Publishes clipboard change notifications to all active subscribers.
#[derive(Debug)]
pub struct Publisher(Arc<(StateData, Condvar)>);

impl Publisher {
    /// Notifies all waiting subscribers that clipboard content changed.
    ///
    /// The `mime` value describes the newly available clipboard content type.
    pub fn notify_all(&self, mime: mime::Mime) { self.notify(Change::Available(mime)); }

    /// Notifies all waiting subscribers that clipboard content became
    /// unavailable.
    pub fn notify_unavailable(&self) { self.notify(Change::Unavailable); }

    fn notify(&self, change: Change) {
        let (lock, condvar) = &*self.0;
        let mut state = lock.lock();
        state.status = State::Running;
        state.seq = state.seq.wrapping_add(1);
        state.change = Some(change);
        drop(state);
        let _unused = condvar.notify_all();
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let (lock, condvar) = &*self.0;
        let mut state = lock.lock();
        state.status = State::Stopped;
        state.change = None;
        drop(state);
        let _unused = condvar.notify_all();
    }
}

/// Receives clipboard change notifications published by a publisher.
#[derive(Debug)]
pub struct Subscriber {
    inner: Arc<(StateData, Condvar)>,
    kind: ClipboardKind,
    seen_seq: AtomicU64,
}

impl Clone for Subscriber {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            kind: self.kind,
            seen_seq: AtomicU64::new(self.seen_seq.load(Ordering::Acquire)),
        }
    }
}

impl ClipboardWait for Subscriber {
    fn wait(&self) -> Result<(ClipboardKind, Change), Error> {
        let (lock, condvar) = &*self.inner;
        let mut state = lock.lock();
        let result = loop {
            match state.status {
                State::Stopped => break Err(Error::NotifierClosed),
                State::Running => {
                    let seq = state.seq;
                    if seq != self.seen_seq.load(Ordering::Acquire)
                        && let Some(change) = state.change.clone()
                    {
                        self.seen_seq.store(seq, Ordering::Release);
                        break Ok((self.kind, change));
                    }
                    condvar.wait(&mut state);
                }
            }
        };
        drop(state);
        result
    }
}

impl Subscriber {
    /// Returns the clipboard kind observed by this subscriber.
    #[inline]
    #[must_use]
    pub const fn clipboard_kind(&self) -> ClipboardKind { self.kind }
}

#[derive(Debug)]
struct SharedState {
    status: State,
    seq: u64,
    change: Option<Change>,
}

/// A clipboard change notification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    /// Clipboard content is available with the reported MIME type.
    Available(mime::Mime),
    /// Clipboard content became unavailable (for example, the source
    /// application exited and no owner serves the selection).
    Unavailable,
}

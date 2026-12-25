use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use crate::{ClipboardKind, ClipboardWait, Error};

type StateData = Mutex<(State, Option<Change>)>;

/// A clipboard change notification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Change {
    /// Clipboard content is available with the reported MIME type.
    Available(mime::Mime),
    /// Clipboard content became unavailable (for example, the source
    /// application exited and no owner serves the selection).
    Unavailable,
}

/// Creates a paired publisher and subscriber for clipboard change
/// notifications.
pub fn new(kind: ClipboardKind) -> (Publisher, Subscriber) {
    let inner = Arc::new((Mutex::new((State::Running, None)), Condvar::new()));
    let publisher = Publisher(inner.clone());
    let subscriber = Subscriber { inner, kind };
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
        *lock.lock() = (State::Running, Some(change));
        let _unused = condvar.notify_all();
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let (lock, condvar) = &*self.0;
        *lock.lock() = (State::Stopped, None);
        let _unused = condvar.notify_all();
    }
}

/// Receives clipboard change notifications published by a publisher.
#[derive(Clone, Debug)]
pub struct Subscriber {
    inner: Arc<(StateData, Condvar)>,
    kind: ClipboardKind,
}

impl ClipboardWait for Subscriber {
    fn wait(&self) -> Result<(ClipboardKind, Change), Error> {
        let (lock, condvar) = &*self.inner;
        {
            let mut state = lock.lock();
            condvar.wait(&mut state);
            match *state {
                (State::Running, Some(ref change)) => Ok((self.kind, change.clone())),
                (State::Running | State::Stopped, _) => Err(Error::NotifierClosed),
            }
        }
    }
}

impl Subscriber {
    /// Returns the clipboard kind observed by this subscriber.
    #[inline]
    #[must_use]
    pub const fn clipboard_kind(&self) -> ClipboardKind { self.kind }
}

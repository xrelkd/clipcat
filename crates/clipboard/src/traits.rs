use clipcat_base::ClipboardContent;

use crate::{ClipboardKind, Error, ListenerKind, pubsub::Change};

/// Loads clipboard content from a backend.
pub trait Load {
    /// Loads clipboard content, optionally requesting a specific MIME type.
    ///
    /// When `mime` is `Some`, implementations return content only when it
    /// matches the requested type. When `mime` is `None`, implementations may
    /// return any supported content type.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Empty`] when no matching clipboard content is
    /// available. Returns a backend-specific [`Error`] variant when the
    /// clipboard cannot be read.
    fn load(&self, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error>;

    /// Returns `true` when loading without a MIME filter yields
    /// [`Error::Empty`].
    fn is_empty(&self) -> bool { matches!(self.load(None), Err(Error::Empty)) }
}

/// Stores or clears clipboard content in a backend.
pub trait Store {
    /// Stores the provided clipboard content.
    ///
    /// # Errors
    ///
    /// Returns a backend-specific [`Error`] variant when the content cannot be
    /// written.
    fn store(&self, content: ClipboardContent) -> Result<(), Error>;

    /// Clears the clipboard content.
    ///
    /// # Errors
    ///
    /// Returns a backend-specific [`Error`] variant when the clipboard cannot
    /// be cleared.
    fn clear(&self) -> Result<(), Error>;
}

/// Stores clipboard content and blocks until the selection is replaced or
/// serving ends.
pub trait StoreBlocking {
    /// Stores the provided clipboard content and blocks until ownership is
    /// lost or the backend stops serving the selection.
    ///
    /// # Errors
    ///
    /// Returns a backend-specific [`Error`] variant when the content cannot be
    /// stored.
    fn store_blocking(&self, content: ClipboardContent) -> Result<(), Error>;

    /// Stores the provided clipboard content, invokes `on_ready` once ownership
    /// is claimed and serving is ready, then blocks until ownership is lost or
    /// the backend stops serving the selection.
    ///
    /// # Errors
    ///
    /// Returns a backend-specific [`Error`] variant when the content cannot be
    /// stored.
    fn store_blocking_with_ready(
        &self,
        content: ClipboardContent,
        on_ready: Box<dyn FnOnce() + Send>,
    ) -> Result<(), Error>;
}

/// Waits for a clipboard change notification.
pub trait Wait {
    /// Blocks until a clipboard change is observed.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotifierClosed`] when the notification channel is no
    /// longer available. Returns a backend-specific [`Error`] variant when
    /// waiting fails.
    fn wait(&self) -> Result<(ClipboardKind, Change), Error>;
}

/// Creates subscribers that receive clipboard change notifications.
pub trait Subscribe: Send + Sync {
    /// The subscriber type produced by this subscription source.
    type Subscriber: Wait + Send;

    /// Creates a new clipboard change subscriber.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the subscription cannot be created.
    fn subscribe(&self) -> Result<Self::Subscriber, Error>;
}

/// Convenience loading operations built on top of [`Load`].
pub trait LoadExt: Load {
    /// Loads UTF-8 plain text from the clipboard.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Empty`] when the clipboard does not contain UTF-8 plain
    /// text. Propagates any error returned by [`Load::load`].
    fn load_string(&self) -> Result<String, Error> {
        if let ClipboardContent::Plaintext(text) = self.load(Some(mime::TEXT_PLAIN_UTF_8))? {
            Ok(text)
        } else {
            Err(Error::Empty)
        }
    }
}

impl<C: Load + ?Sized> LoadExt for C {}

/// Convenience storing operations built on top of [`Store`].
pub trait StoreExt: Store {
    /// Stores UTF-8 plain text in the clipboard.
    ///
    /// # Errors
    ///
    /// Propagates any error returned by [`Store::store`].
    fn store_string(&self, data: &str) -> Result<(), Error> {
        self.store(ClipboardContent::Plaintext(data.to_string()))
    }
}

impl<C: Store + ?Sized> StoreExt for C {}

/// Loads clipboard content after waiting for the next change notification.
pub trait LoadWait: Load + Subscribe {
    /// Waits for the next clipboard change and then loads the reported MIME
    /// type.
    ///
    /// # Errors
    ///
    /// Propagates errors returned by [`Subscribe::subscribe`], [`Wait::wait`],
    /// or [`Load::load`].
    fn load_wait(&self) -> Result<ClipboardContent, Error> {
        match self.subscribe()?.wait()? {
            (_, Change::Available(mime)) => self.load(Some(mime)),
            (_, Change::Unavailable) => Err(Error::Empty),
        }
    }
}

impl<C: Load + Subscribe + ?Sized> LoadWait for C {}

/// Receives observer callbacks from clipboard listener backends.
pub trait EventObserver: Send + Sync {
    /// Called after a listener backend establishes or re-establishes a
    /// connection.
    fn on_connected(
        &self,
        _backend_kind: ListenerKind,
        _clipboard_kind: ClipboardKind,
        _connection_info: &str,
    ) {
    }
}

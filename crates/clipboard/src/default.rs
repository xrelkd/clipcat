use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "macos")]
use bytes::Bytes;
use clipcat_base::{ClipFilter, ClipboardContent};

#[cfg(target_os = "macos")]
use crate::listener::MacOsListener;
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
use crate::listener::{WaylandListener, X11Listener};
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
use crate::platform::linux;
#[cfg(target_os = "macos")]
use crate::uri_list;
use crate::{
    ClipboardKind, ClipboardLoad, ClipboardStore, ClipboardSubscribe, Error, Subscriber,
    traits::EventObserver,
};

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LinuxClipboardBackend {
    X11,
    Wayland,
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
fn linux_clipboard_backend() -> LinuxClipboardBackend {
    static DETECTED: std::sync::OnceLock<LinuxClipboardBackend> = std::sync::OnceLock::new();

    if let Some(value) = std::env::var_os("CLIPCAT_CLIPBOARD_BACKEND") {
        match value.to_str() {
            Some("x11") => return LinuxClipboardBackend::X11,
            Some("wayland") => return LinuxClipboardBackend::Wayland,
            _ => {}
        }
    }

    *DETECTED.get_or_init(|| {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            LinuxClipboardBackend::Wayland
        } else {
            LinuxClipboardBackend::X11
        }
    })
}

/// A system clipboard handle with platform-specific load/store and change
/// subscription support.
#[derive(Clone)]
pub struct Clipboard {
    listener: Arc<dyn ClipboardSubscribe<Subscriber = Subscriber>>,

    clear_on_drop: Arc<AtomicBool>,

    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    #[expect(
        clippy::struct_field_names,
        reason = "field name matches domain term and keeps platform-specific constructor clear"
    )]
    clipboard_kind: ClipboardKind,

    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    backend: LinuxClipboardBackend,
}

impl Clipboard {
    /// Creates a system clipboard handle for the selected clipboard kind.
    ///
    /// On Linux, the backend is selected from `CLIPCAT_CLIPBOARD_BACKEND` when
    /// set, otherwise from the active desktop session. On macOS,
    /// `clipboard_kind`, `clip_filter`, and `event_observers` are currently
    /// ignored by this constructor.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the platform listener or backend cannot be
    /// initialized.
    pub fn new(
        clipboard_kind: ClipboardKind,
        clip_filter: Arc<ClipFilter>,
        event_observers: Vec<Arc<dyn EventObserver>>,
    ) -> Result<Self, Error> {
        #[cfg(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        ))]
        {
            Self::new_on_linux(clipboard_kind, clip_filter, event_observers)
        }

        #[cfg(target_os = "macos")]
        {
            let _ = clipboard_kind;
            drop(clip_filter);
            drop(event_observers);
            Self::new_on_macos()
        }
    }

    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    /// # Errors
    fn new_on_linux(
        clipboard_kind: ClipboardKind,
        clip_filter: Arc<ClipFilter>,
        event_observers: Vec<Arc<dyn EventObserver>>,
    ) -> Result<Self, Error> {
        let backend = linux_clipboard_backend();
        let listener: Arc<dyn ClipboardSubscribe<Subscriber = Subscriber>> = match backend {
            LinuxClipboardBackend::Wayland => {
                let display_name = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
                tracing::info!(
                    "Build Wayland listener ({clipboard_kind}) with display `{display_name}`"
                );
                Arc::new(WaylandListener::new(clipboard_kind, clip_filter)?)
            }
            LinuxClipboardBackend::X11 => match std::env::var("DISPLAY") {
                Ok(display_name) => {
                    tracing::info!(
                        "Build X11 listener ({clipboard_kind}) with display `{display_name}`"
                    );
                    Arc::new(X11Listener::new(
                        Some(display_name),
                        clipboard_kind,
                        clip_filter,
                        event_observers,
                    )?)
                }
                Err(_) => {
                    Arc::new(X11Listener::new(None, clipboard_kind, clip_filter, event_observers)?)
                }
            },
        };

        let clear_on_drop = Arc::new(AtomicBool::from(false));

        Ok(Self { listener, clear_on_drop, clipboard_kind, backend })
    }

    /// Creates a system clipboard handle using the macOS pasteboard backend.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the macOS clipboard listener cannot be
    /// initialized.
    #[cfg(target_os = "macos")]
    pub fn new_on_macos() -> Result<Self, Error> {
        let listener: Arc<dyn ClipboardSubscribe<Subscriber = Subscriber>> =
            Arc::new(MacOsListener::new());

        let clear_on_drop = Arc::new(AtomicBool::from(false));

        Ok(Self { listener, clear_on_drop })
    }
}

impl Clipboard {
    /// Lists MIME types currently available in the clipboard selection.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the clipboard backend cannot be queried.
    #[cfg(target_os = "macos")]
    pub const fn list_mime_types(&self) -> Result<Vec<String>, Error> {
        // macOS pasteboard sensitive markers are not represented as XDG
        // MIME types in this backend; no sensitive MIME metadata is
        // available.
        Ok(Vec::new())
    }

    /// Lists MIME types currently available in the clipboard selection.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the clipboard backend cannot be queried.
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    pub fn list_mime_types(&self) -> Result<Vec<String>, Error> { self.list_mime_types_linux() }

    /// Lists MIME types currently available in the clipboard selection.
    ///
    /// # Errors
    ///
    /// Returns an [`Error`] when the clipboard backend cannot be queried.
    #[cfg(not(any(
        target_os = "macos",
        all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        )
    )))]
    pub const fn list_mime_types(&self) -> Result<Vec<String>, Error> { Ok(Vec::new()) }
}

impl ClipboardSubscribe for Clipboard {
    type Subscriber = Subscriber;

    fn subscribe(&self) -> Result<Self::Subscriber, Error> { self.listener.subscribe() }
}

impl ClipboardLoad for Clipboard {
    fn load(&self, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
        #[cfg(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        ))]
        {
            self.load_linux(mime)
        }

        #[cfg(target_os = "macos")]
        {
            let mut arboard = arboard::Clipboard::new()?;
            match mime {
                None => self
                    .load(Some(mime::TEXT_PLAIN_UTF_8))
                    .map_or_else(|_| self.load(Some(mime::IMAGE_PNG)), Ok),
                Some(mime) if mime.type_() == mime::TEXT => {
                    let text = arboard.get().text().map_err(|err| {
                        if matches!(err, arboard::Error::ContentNotAvailable) {
                            Error::Empty
                        } else {
                            Error::from(err)
                        }
                    })?;
                    Ok(uri_list::resolve_text_content(&mime, &text))
                }
                Some(mime) if mime.type_() == mime::IMAGE => {
                    let image = arboard.get().image().map_err(|err| {
                        if matches!(err, arboard::Error::ContentNotAvailable) {
                            Error::Empty
                        } else {
                            Error::from(err)
                        }
                    })?;
                    let png = clipcat_base::encode_raw_rgba_as_png(
                        image.width,
                        image.height,
                        &image.bytes,
                    )
                    .map_err(|_| Error::Empty)?;
                    Ok(ClipboardContent::Image {
                        width: image.width,
                        height: image.height,
                        bytes: Bytes::from(png),
                        mime: mime::IMAGE_PNG,
                    })
                }
                Some(_) => Err(Error::Empty),
            }
        }
    }
}

impl ClipboardStore for Clipboard {
    #[inline]
    fn store(&self, content: ClipboardContent) -> Result<(), Error> {
        self.clear_on_drop.store(true, Ordering::Relaxed);

        #[cfg(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        ))]
        {
            self.store_linux(content)
        }

        #[cfg(target_os = "macos")]
        {
            let mut arboard = arboard::Clipboard::new()?;
            match content {
                ClipboardContent::Plaintext(text) => arboard.set_text(text)?,
                ClipboardContent::Image { bytes, .. } => {
                    let img = image::load_from_memory(&bytes).map_err(|_| Error::Empty)?;
                    let rgba = img.into_rgba8();
                    let (width, height) = rgba.dimensions();
                    arboard.set_image(arboard::ImageData {
                        width: width as usize,
                        height: height as usize,
                        bytes: std::borrow::Cow::Owned(rgba.into_raw()),
                    })?;
                }
            }
            Ok(())
        }
    }

    #[inline]
    fn clear(&self) -> Result<(), Error> {
        #[cfg(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        ))]
        {
            let result = self.clear_linux();
            self.clear_on_drop.store(false, Ordering::Relaxed);
            result
        }

        #[cfg(target_os = "macos")]
        {
            let mut arboard = arboard::Clipboard::new()?;
            arboard.clear()?;
            self.clear_on_drop.store(false, Ordering::Relaxed);
            Ok(())
        }
    }
}

impl crate::traits::StoreBlocking for Clipboard {
    fn store_blocking(&self, content: ClipboardContent) -> Result<(), Error> {
        self.store_blocking_with_ready(content, Box::new(|| {}))
    }

    fn store_blocking_with_ready(
        &self,
        content: ClipboardContent,
        on_ready: Box<dyn FnOnce() + Send>,
    ) -> Result<(), Error> {
        self.clear_on_drop.store(true, Ordering::Relaxed);

        #[cfg(all(
            unix,
            not(any(
                target_os = "macos",
                target_os = "ios",
                target_os = "android",
                target_os = "emscripten"
            ))
        ))]
        {
            match self.backend {
                LinuxClipboardBackend::Wayland => linux::wayland::store_blocking_with_ready(
                    self.clipboard_kind,
                    content,
                    on_ready,
                )
                .map_err(|error| Error::WaylandBackend { error }),
                LinuxClipboardBackend::X11 => {
                    linux::x11::store_blocking_with_ready(self.clipboard_kind, content, on_ready)
                        .map_err(|error| Error::X11Backend { error })
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            on_ready();
            // macOS arboard does not expose a blocking selection-owner loop.
            self.store(content)
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        if self.clear_on_drop.load(Ordering::Relaxed) {
            drop(self.clear());
        }
    }
}

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
impl Clipboard {
    fn load_linux(&self, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
        match self.backend {
            LinuxClipboardBackend::Wayland => linux::wayland::load(self.clipboard_kind, mime)
                .map_err(|err| match err {
                    linux::wayland::Error::Read {
                        source:
                            wl_clipboard_rs::paste::Error::NoSeats
                            | wl_clipboard_rs::paste::Error::ClipboardEmpty
                            | wl_clipboard_rs::paste::Error::NoMimeType,
                    } => Error::Empty,
                    other => Error::WaylandBackend { error: other },
                }),
            LinuxClipboardBackend::X11 => {
                linux::x11::load(self.clipboard_kind, mime).map_err(|err| match err {
                    linux::x11::Error::ContentNotAvailable => Error::Empty,
                    other => Error::X11Backend { error: other },
                })
            }
        }
    }

    fn store_linux(&self, content: ClipboardContent) -> Result<(), Error> {
        match self.backend {
            LinuxClipboardBackend::Wayland => linux::wayland::store(self.clipboard_kind, content)
                .map_err(|error| Error::WaylandBackend { error }),
            LinuxClipboardBackend::X11 => linux::x11::store(self.clipboard_kind, content)
                .map_err(|error| Error::X11Backend { error }),
        }
    }

    fn list_mime_types_linux(&self) -> Result<Vec<String>, Error> {
        match self.backend {
            LinuxClipboardBackend::Wayland => linux::wayland::list_mime_types(self.clipboard_kind)
                .map_err(|error| Error::WaylandBackend { error }),
            LinuxClipboardBackend::X11 => linux::x11::list_mime_types(self.clipboard_kind)
                .map_err(|error| Error::X11Backend { error }),
        }
    }

    fn clear_linux(&self) -> Result<(), Error> {
        match self.backend {
            LinuxClipboardBackend::Wayland => linux::wayland::clear(self.clipboard_kind)
                .map_err(|error| Error::WaylandBackend { error }),
            LinuxClipboardBackend::X11 => {
                linux::x11::clear(self.clipboard_kind).map_err(|error| Error::X11Backend { error })
            }
        }
    }
}

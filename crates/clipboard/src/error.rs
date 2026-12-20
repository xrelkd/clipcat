use snafu::Snafu;

/// Errors returned by clipboard operations and listener backends.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The macOS `arboard` backend failed to access the system clipboard.
    #[cfg(target_os = "macos")]
    #[snafu(display("{error}"))]
    Arboard {
        /// The underlying `arboard` error.
        error: arboard::Error,
    },

    /// The X11 clipboard listener reported an error.
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    #[snafu(display("{error}"))]
    X11Listener {
        /// The underlying X11 listener error.
        error: crate::listener::x11::Error,
    },

    /// The X11 clipboard backend reported an error.
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    #[snafu(display("{error}"))]
    X11Backend {
        /// The underlying X11 backend error.
        error: crate::platform::linux::x11::Error,
    },

    /// The Wayland clipboard listener reported an error.
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    #[snafu(display("{error}"))]
    WaylandListener {
        /// The underlying Wayland listener error.
        error: crate::listener::wayland::Error,
    },

    /// The Wayland clipboard backend reported an error.
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "android",
            target_os = "emscripten"
        ))
    ))]
    #[snafu(display("{error}"))]
    WaylandBackend {
        /// The underlying Wayland backend error.
        error: crate::platform::linux::wayland::Error,
    },

    /// The macOS clipboard listener reported an error.
    #[cfg(target_os = "macos")]
    #[snafu(display("{error}"))]
    MacOsListener {
        /// The underlying macOS listener error.
        error: crate::listener::macos::Error,
    },

    /// No clipboard content matched the requested criteria.
    #[snafu(display("Clipboard is empty"))]
    Empty,

    /// A shared in-memory clipboard lock was poisoned.
    #[snafu(display("Primitive was poisoned"))]
    PrimitivePoisoned,

    /// The clipboard change notifier is no longer active.
    #[snafu(display("Notifier is closed"))]
    NotifierClosed,
}

#[cfg(target_os = "macos")]
impl From<arboard::Error> for Error {
    fn from(error: arboard::Error) -> Self { Self::Arboard { error } }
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
impl From<crate::listener::x11::Error> for Error {
    fn from(error: crate::listener::x11::Error) -> Self { Self::X11Listener { error } }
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
impl From<crate::listener::wayland::Error> for Error {
    fn from(error: crate::listener::wayland::Error) -> Self { Self::WaylandListener { error } }
}

#[cfg(target_os = "macos")]
impl From<crate::listener::macos::Error> for Error {
    fn from(error: crate::listener::macos::Error) -> Self { Self::MacOsListener { error } }
}

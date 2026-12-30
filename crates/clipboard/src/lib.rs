//! Clipboard access and change-notification abstractions for Clipcat.
//!
//! This crate provides a platform-aware [`Clipboard`] implementation, an
//! in-memory [`LocalClipboard`] for testing or local state, and traits for
//! loading, storing, and subscribing to clipboard changes.

mod default;
mod error;
mod listener;
mod local;
#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
mod platform;
mod pubsub;
mod traits;
mod uri_list;

pub use clipcat_base::ClipboardKind;

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
pub use self::listener::{WaylandListenerError, X11ListenerError};
pub use self::{
    default::Clipboard,
    error::Error,
    local::Clipboard as LocalClipboard,
    pubsub::{Change as ClipboardChange, Subscriber},
    traits::{
        EventObserver, Load as ClipboardLoad, LoadExt as ClipboardLoadExt,
        LoadWait as ClipboardLoadWait, Store as ClipboardStore,
        StoreBlocking as ClipboardStoreBlocking, StoreExt as ClipboardStoreExt,
        Subscribe as ClipboardSubscribe, Wait as ClipboardWait,
    },
};

/// Identifies the backend listener implementation used for clipboard change
/// events.
#[derive(Clone, Copy, Debug)]
pub enum ListenerKind {
    /// The X11/XFixes-based listener backend.
    X11,
    /// The Wayland-based listener backend.
    Wayland,
}

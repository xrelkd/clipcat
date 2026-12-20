mod default;
mod error;
mod local;
mod subscriber;
mod traits;

use std::sync::Arc;

use clipcat_base::{ClipFilter, ClipboardKind};
use clipcat_clipboard::EventObserver;

use self::error::Result;
pub use self::{
    default::DefaultClipboard as DefaultPlatformClipboard, error::Error,
    local::Clipboard as LocalPlatformClipboard, subscriber::Subscriber, traits::PlatformClipboard,
};

/// # Errors
pub fn new<I>(
    kinds: I,
    clip_filter: &Arc<ClipFilter>,
    event_observers: &[Arc<dyn EventObserver>],
) -> Result<Box<dyn PlatformClipboard>>
where
    I: IntoIterator<Item = ClipboardKind>,
{
    DefaultPlatformClipboard::new(kinds, clip_filter, event_observers).map_or_else::<Result<
        Box<dyn PlatformClipboard>,
    >, _, _>(
        |err| {
            tracing::warn!("{err}");
            Ok(Box::new(LocalPlatformClipboard::new()))
        },
        |backend| Ok(Box::new(backend)),
    )
}

/// # Errors
pub fn new_shared<I>(
    kinds: I,
    clip_filter: &Arc<ClipFilter>,
    event_observers: &[Arc<dyn EventObserver>],
) -> Result<Arc<dyn PlatformClipboard>>
where
    I: IntoIterator<Item = ClipboardKind>,
{
    DefaultPlatformClipboard::new(kinds, clip_filter, event_observers).map_or_else::<Result<
        Arc<dyn PlatformClipboard>,
    >, _, _>(
        |err| {
            tracing::warn!("{err}");
            Ok(Arc::new(LocalPlatformClipboard::new()))
        },
        |backend| Ok(Arc::new(backend)),
    )
}

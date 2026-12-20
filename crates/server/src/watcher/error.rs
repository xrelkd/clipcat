use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("{error}"))]
    PlatformClipboard { error: crate::platform_clipboard::Error },

    #[snafu(display("Could not send clipboard event"))]
    SendClipEntry,

    #[snafu(display("Subscriber is closed"))]
    SubscriberClosed,
}

impl From<crate::platform_clipboard::Error> for Error {
    fn from(error: crate::platform_clipboard::Error) -> Self { Self::PlatformClipboard { error } }
}

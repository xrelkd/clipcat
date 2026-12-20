use snafu::Snafu;

use crate::platform_clipboard;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Error occurs while storing clipboard content, error: {source}"))]
    StoreClipboardContent { source: platform_clipboard::Error },
}

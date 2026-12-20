use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not initialize tokio Runtime, error: {source}"))]
    InitializeTokioRuntime { source: std::io::Error },

    #[snafu(display("Could not write to stdout, error: {source}"))]
    WriteStdout { source: std::io::Error },

    #[snafu(display("Could not create platform clipboard, error: {source}"))]
    InitializePlatformClipboard { source: clipcat_server::platform_clipboard::Error },

    #[snafu(display("Could not wait for clipboard event"))]
    WaitForClipboardEvent,

    #[snafu(display("Could not subscribe clipboard event, error: {source}"))]
    SubscribeClipboard { source: clipcat_server::platform_clipboard::Error },

    #[snafu(display("Could not serialize clip info, error: {source}"))]
    SerializeClipInfo { source: serde_json::Error },

    #[snafu(display("Nothing to listen"))]
    ListenToNothing,
}

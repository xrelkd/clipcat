use snafu::Snafu;

/// Errors reported by the macOS clipboard listener.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// The macOS pasteboard could not be created or accessed.
    #[snafu(display("Unable to create pasteboard"))]
    CreatePasteboard,
}

use snafu::Snafu;

/// Errors reported by the X11 clipboard listener.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    /// No X11 event was available during polling.
    NoEvent,

    /// Reconnecting to the X11 server exceeded the configured retry limit.
    #[snafu(display("Retry limit reached, value: {value}"))]
    RetryLimitReached {
        /// The maximum number of reconnect attempts that were allowed.
        value: usize,
    },

    /// The listener is shutting down and will not reconnect.
    #[snafu(display("Listener is closing"))]
    ListenerIsClosing,

    /// Initializing the polling backend failed.
    #[snafu(display("Error occurred while initializing `mio::Poll`, error: {source}"))]
    InitializeMioPoll {
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// Registering the X11 socket with the polling backend failed.
    #[snafu(display("Error occurred while registering I/O resource, error: {source}"))]
    RegisterIoResource {
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// Deregistering the X11 socket from the polling backend failed.
    #[snafu(display("Error occurred while deregistering I/O resource, error: {source}"))]
    DeregisterIoResource {
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// The `XFixes` extension is not available on the X11 server.
    #[snafu(display("Xfixes is not present"))]
    XfixesNotPresent,

    /// An X11 reply could not be decoded or indicated failure.
    #[snafu(display("Reply error: {source}"))]
    Reply {
        /// The underlying X11 reply error.
        source: x11rb::errors::ReplyError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Connecting to the X11 server failed.
    #[snafu(display("Could not create X11 connection, error: {source}"))]
    Connect {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Generating an X11 resource identifier failed.
    #[snafu(display("Could not generate X11 identifier, error: {source}"))]
    GenerateX11Identifier {
        /// The underlying X11 identifier error.
        source: x11rb::errors::ReplyOrIdError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Creating the hidden X11 window failed.
    #[snafu(display("Could not create new window, error: {source}"))]
    CreateWindow {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Flushing pending X11 requests failed.
    #[snafu(display("Could not flush connection, error: {source}"))]
    FlushConnection {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Sending an X11 event failed.
    #[snafu(display("Could not send event, error: {source}"))]
    SendEvent {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Querying the current selection owner failed.
    #[snafu(display("Could not get selection owner, error: {source}"))]
    GetSelectionOwner {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Claiming selection ownership failed.
    #[snafu(display("Could not claim selection owner, error: {source}"))]
    ClaimSelectionOwner {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Releasing selection ownership failed.
    #[snafu(display("Error occurs while releasing selection owner, error: {source}"))]
    ReleaseSelectionOwner {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// The selection owner did not match the listener window.
    #[snafu(display("Selection owner is not matched"))]
    MatchSelectionOwner,

    /// Changing an X11 window property failed.
    #[snafu(display("Could not change property, error: {source}"))]
    ChangeProperty {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Deleting an X11 window property failed.
    #[snafu(display("Could not delete property, error: {source}"))]
    DeleteProperty {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Updating X11 window attributes failed.
    #[snafu(display("Could not change window attributes, error: {source}"))]
    ChangeWindowAttributes {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Resolving an X11 atom by name failed.
    #[snafu(display("Could not get atom identifier by name {atom_name}, error: {source}"))]
    GetAtomIdentifierByName {
        /// The atom name that could not be resolved.
        atom_name: String,
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Requesting an atom name failed.
    #[snafu(display("Could not get atom name, error: {source}"))]
    GetAtomName {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Reading an atom name reply failed.
    #[snafu(display("Could not get atom name reply, error: {source}"))]
    GetAtomNameReply {
        /// The underlying X11 reply error.
        source: x11rb::errors::ReplyError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Reading a property reply failed.
    #[snafu(display("Could not get property reply, error: {source}"))]
    GetPropertyReply {
        /// The underlying X11 reply error.
        source: x11rb::errors::ReplyError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Requesting an X11 property failed.
    #[snafu(display("Could not get property, error: {source}"))]
    GetProperty {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Requesting a selection conversion failed.
    #[snafu(display("Could not convert selection, error: {source}"))]
    ConvertSelection {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Polling for the next X11 event failed.
    #[snafu(display("Error occurs while polling for event, error: {source}"))]
    PollForEvent {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Querying an X11 extension failed.
    #[snafu(display("Could not query extension: {extension_name}, error: {source}"))]
    QueryExtension {
        /// The extension name that was queried.
        extension_name: String,
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Querying the `XFixes` extension version failed.
    #[snafu(display("Could not query Xfixes version, error: {source}"))]
    QueryXfixesVersion {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Subscribing to `XFixes` selection input events failed.
    #[snafu(display("Could not select Xfixes selection input, error: {source}"))]
    SelectXfixesSelectionInput {
        /// The underlying X11 connection error.
        source: x11rb::errors::ConnectionError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },

    /// Synchronizing with the X11 server failed.
    #[snafu(display("Could not synchronise with X11 server, error: {source}"))]
    SynchroniseWithX11 {
        /// The underlying X11 reply error.
        source: x11rb::errors::ReplyError,
        /// Captured backtrace for this failure.
        backtrace: snafu::Backtrace,
    },
}

use snafu::Snafu;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not connect to X11 server, error: {source}"))]
    Connect { source: x11rb::errors::ConnectError },

    #[snafu(display("Could not generate X11 identifier, error: {source}"))]
    GenerateId { source: x11rb::errors::ReplyOrIdError },

    #[snafu(display("X11 connection error: {source}"))]
    Connection { source: x11rb::errors::ConnectionError },

    #[snafu(display("X11 reply error: {source}"))]
    Reply { source: x11rb::errors::ReplyError },

    #[snafu(display("Clipboard content is not available"))]
    ContentNotAvailable,

    #[snafu(display("Clipboard content is not supported"))]
    UnsupportedContent,

    #[snafu(display("Could not create X11 window, error: {source}"))]
    CreateWindow { source: x11rb::errors::ConnectionError },
}

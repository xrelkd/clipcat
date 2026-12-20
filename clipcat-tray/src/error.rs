use snafu::Snafu;

use crate::config;

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not initialize tokio runtime, error: {source}"))]
    InitializeTokioRuntime { source: std::io::Error },

    #[snafu(display("Could not write to stdout, error: {source}"))]
    WriteStdout { source: std::io::Error },

    #[snafu(display("Could not serialize config, error: {source}"))]
    SerializeConfig { source: toml::ser::Error },

    #[snafu(display("Could not build UI, error: {source}"))]
    BuildUi { source: eframe::Error },

    #[snafu(display("Could not list clips, error: {error}"))]
    ListClips { error: String },

    #[snafu(display("{source}"))]
    Config { source: config::Error },
}

impl From<config::Error> for Error {
    fn from(source: config::Error) -> Self { Self::Config { source } }
}

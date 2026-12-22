use std::path::PathBuf;

use snafu::Snafu;

/// Configuration loading errors.
#[derive(Debug, Snafu)]
#[snafu(visibility(pub(super)))]
pub enum Error {
    /// The configuration file could not be opened.
    #[snafu(display("Could not open config from {}: {source}", filename.display()))]
    OpenConfig {
        /// Path to the configuration file.
        filename: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },

    /// The configuration file could not be parsed.
    #[snafu(display("Could not parse config from {}: {source}", filename.display()))]
    ParseConfig {
        /// Path to the configuration file.
        filename: PathBuf,
        /// TOML parse error.
        source: toml::de::Error,
    },

    /// A configured path could not be expanded.
    #[snafu(display("Could not expand path: {source}"))]
    ExpandPath {
        /// Environment variable lookup/expansion error.
        source: shellexpand::LookupError<std::env::VarError>,
    },
}

impl Error {
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::OpenConfig { source, .. } if source.kind() == std::io::ErrorKind::NotFound)
    }
}

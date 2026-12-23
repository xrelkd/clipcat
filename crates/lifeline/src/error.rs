use std::{fmt, io};

/// Errors produced by the lifecycle runtime or by managed tasks.
#[derive(Debug)]
pub enum Error<E = std::convert::Infallible> {
    /// Joining a spawned task failed.
    ///
    /// Reserved for task-join failures; the runtime currently awaits tasks
    /// through a `JoinSet` and does not construct this variant.
    JoinTask {
        /// Name of the task.
        name: String,
        /// Join error.
        source: tokio::task::JoinError,
    },

    /// Installing a Unix signal handler failed.
    #[cfg(unix)]
    UnixSignal {
        /// Signal name.
        signal: &'static str,
        /// Underlying I/O error.
        source: io::Error,
    },

    /// A managed task returned a fatal error and triggered shutdown.
    FatalTask {
        /// Name of the task.
        name: String,
        /// Task error.
        error: E,
    },

    /// A managed task returned a non-fatal error.
    Task {
        /// Name of the task.
        name: String,
        /// Task error.
        error: E,
    },
}

impl<E> fmt::Display for Error<E>
where
    E: fmt::Display,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::JoinTask { name, source } => {
                write!(f, "failed to join task `{name}`: {source}")
            }
            #[cfg(unix)]
            Self::UnixSignal { signal, source } => {
                write!(f, "failed to install unix signal listener for {signal}: {source}")
            }
            Self::FatalTask { name, error } => {
                write!(f, "task `{name}` failed fatally: {error}")
            }
            Self::Task { name, error } => write!(f, "task `{name}` failed: {error}"),
        }
    }
}

impl<E> std::error::Error for Error<E>
where
    E: fmt::Debug + fmt::Display + std::error::Error + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::JoinTask { source, .. } => Some(source),
            #[cfg(unix)]
            Self::UnixSignal { source, .. } => Some(source),
            Self::FatalTask { error, .. } | Self::Task { error, .. } => Some(error),
        }
    }
}

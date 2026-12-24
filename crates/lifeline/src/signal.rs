#![cfg(unix)]

use tokio::signal::unix::SignalKind;

/// A Unix signal to listen for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnixSignal {
    kind: SignalKind,
    name: &'static str,
}

impl UnixSignal {
    /// Creates a signal specification.
    #[must_use]
    pub const fn new(kind: SignalKind, name: &'static str) -> Self { Self { kind, name } }

    /// `SIGTERM`.
    #[must_use]
    pub const fn terminate() -> Self { Self::new(SignalKind::terminate(), "SIGTERM") }

    /// `SIGINT`.
    #[must_use]
    pub const fn interrupt() -> Self { Self::new(SignalKind::interrupt(), "SIGINT") }

    /// `SIGHUP`.
    #[must_use]
    pub const fn hangup() -> Self { Self::new(SignalKind::hangup(), "SIGHUP") }

    /// `SIGQUIT`.
    #[must_use]
    pub const fn quit() -> Self { Self::new(SignalKind::quit(), "SIGQUIT") }

    /// `SIGUSR1`.
    #[must_use]
    pub const fn user_defined1() -> Self { Self::new(SignalKind::user_defined1(), "SIGUSR1") }

    /// `SIGUSR2`.
    #[must_use]
    pub const fn user_defined2() -> Self { Self::new(SignalKind::user_defined2(), "SIGUSR2") }

    /// Returns the Tokio signal kind.
    #[must_use]
    pub const fn kind(self) -> SignalKind { self.kind }

    /// Returns the signal name.
    #[must_use]
    pub const fn name(self) -> &'static str { self.name }
}

impl From<SignalKind> for UnixSignal {
    fn from(kind: SignalKind) -> Self { Self::new(kind, "SIGUNKNOWN") }
}

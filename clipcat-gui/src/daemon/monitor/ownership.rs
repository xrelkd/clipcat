/// Ownership of the daemon connection/process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ownership {
    /// Daemon was already running; GUI must not manage it.
    External,
    /// Daemon was started by this GUI process.
    GuiChild,
}

impl Ownership {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::External => "external",
            Self::GuiChild => "gui-child",
        }
    }
}

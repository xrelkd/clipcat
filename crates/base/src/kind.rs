use std::{fmt, str::FromStr};

use snafu::Snafu;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Kind {
    #[default]
    Clipboard,
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ClipOrigin {
    #[default]
    Normal,
    Snippet,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SnippetSourceKind {
    #[default]
    Unknown,
    InlineConfig,
    ConfigFile,
    ConfigDirectory,
    ManagedFile,
}

impl SnippetSourceKind {
    #[must_use]
    pub const fn is_writable_by_default(self) -> bool { matches!(self, Self::ManagedFile) }
}

impl From<i32> for SnippetSourceKind {
    fn from(v: i32) -> Self {
        match v {
            1 => Self::InlineConfig,
            2 => Self::ConfigFile,
            3 => Self::ConfigDirectory,
            4 => Self::ManagedFile,
            _ => Self::Unknown,
        }
    }
}

impl Kind {
    pub const MAX_LENGTH: usize = 3;

    #[inline]
    #[must_use]
    pub const fn as_str(&self) -> &str {
        match self {
            Self::Clipboard => "Clipboard",
            Self::Primary => "Primary",
            Self::Secondary => "Secondary",
        }
    }

    #[inline]
    #[must_use]
    pub const fn all_kinds() -> [Self; Self::MAX_LENGTH] {
        [Self::Clipboard, Self::Primary, Self::Secondary]
    }

    #[inline]
    #[must_use]
    pub const fn prefix(&self) -> &'static str {
        match self {
            Self::Clipboard => "[C]",
            Self::Primary => "[P]",
            Self::Secondary => "[S]",
        }
    }
}

impl FromStr for Kind {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "clipboard" => Ok(Self::Clipboard),
            "primary" => Ok(Self::Primary),
            "secondary" => Ok(Self::Secondary),
            _ => Err(Error::Parse { value: s.to_string() }),
        }
    }
}

impl From<Kind> for i32 {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Clipboard => 0,
            Kind::Primary => 1,
            Kind::Secondary => 2,
        }
    }
}

impl From<Kind> for ClipOrigin {
    fn from(_kind: Kind) -> Self { Self::Normal }
}

impl From<ClipOrigin> for Kind {
    fn from(_kind: ClipOrigin) -> Self { Self::Clipboard }
}

impl From<i32> for Kind {
    fn from(v: i32) -> Self {
        match v {
            0 => Self::Clipboard,
            1 => Self::Primary,
            _ => Self::Secondary,
        }
    }
}

impl From<Kind> for usize {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Clipboard => 0,
            Kind::Primary => 1,
            Kind::Secondary => 2,
        }
    }
}

impl From<ClipOrigin> for i32 {
    fn from(kind: ClipOrigin) -> Self {
        match kind {
            ClipOrigin::Normal => 0,
            ClipOrigin::Snippet => 1,
        }
    }
}

impl From<i32> for ClipOrigin {
    fn from(v: i32) -> Self {
        match v {
            0 => Self::Normal,
            _ => Self::Snippet,
        }
    }
}

impl From<usize> for Kind {
    fn from(v: usize) -> Self {
        match v {
            0 => Self::Clipboard,
            1 => Self::Primary,
            _ => Self::Secondary,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
}

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Could not parse clipboard kind, value: {value}"))]
    Parse { value: String },
}

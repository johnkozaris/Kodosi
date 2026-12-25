//! What can go wrong in the engine, and the words for it.

use crate::{HostKind, text::Text};

pub(crate) mod network;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Busy,
    EnterHeld,
    Stopped,
    NotFound,
    Stale,
    Invalid(String),
    Refused(Text),
    NotAllowed(Text),
    Text(Text),
    Input {
        reason: Text,
        unconfirmed: bool,
    },
    HostBusy(Text),
    HostOutdated {
        kind: HostKind,
        pid: u32,
        sessions: usize,
    },
    Io(std::io::Error),
    Other(String),
}

impl Error {
    pub(crate) fn before_send(self) -> Self {
        match self {
            Self::Stopped => Self::Refused(Self::NotFound.text()),
            error => Self::Refused(error.text()),
        }
    }

    /// What went wrong with something typed: it did not go out, or nobody knows if it arrived.
    pub(crate) fn of_input(self) -> Self {
        match self {
            Self::Stopped | Self::NotFound => self,
            error => Self::Input {
                unconfirmed: !matches!(error, Self::Refused(_) | Self::Busy | Self::Stale),
                reason: error.text(),
            },
        }
    }

    pub fn text(&self) -> Text {
        match self {
            Self::Busy => text!("Kodosi is busy. Try again."),
            Self::EnterHeld => {
                text!("Kodosi typed the text. Wait for a person to press Enter. Don't resend it.")
            }
            Self::Stopped => text!("Kodosi has stopped."),
            Self::NotFound => text!("This session is no longer available."),
            Self::Stale => text!("The session or the account changed. Try again."),
            Self::Invalid(words) | Self::Other(words) => Text::plain(words.clone()),
            Self::Refused(text)
            | Self::NotAllowed(text)
            | Self::Text(text)
            | Self::Input { reason: text, .. }
            | Self::HostBusy(text) => text.clone(),
            Self::HostOutdated { .. } => {
                text!("Kodosi was updated, but its host still runs the earlier version.")
            }
            Self::Io(error) => Text::plain(error.to_string()),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.text().fmt(formatter)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<Text> for Error {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

#[cfg(feature = "host")]
impl From<kodosi_pty::KodosiError> for Error {
    fn from(error: kodosi_pty::KodosiError) -> Self {
        match error {
            kodosi_pty::KodosiError::Io(error) => Self::Io(error),
            error @ kodosi_pty::KodosiError::Spawn(_) => Self::Other(error.to_string()),
            kodosi_pty::KodosiError::NoFreePty => Self::Text(text!(
                "This computer cannot open more sessions. Close a session and try again."
            )),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl From<network::Error> for Error {
    fn from(error: network::Error) -> Self {
        match error {
            network::Error::Busy => Self::Busy,
            network::Error::Stale => Self::Stale,
            network::Error::NotAllowed(text) => Self::NotAllowed(text),
            refusal @ (network::Error::Trust(_)
            | network::Error::SignedOut
            | network::Error::EnrollmentRequired
            | network::Error::Backend {
                status: 403 | 404, ..
            }) => Self::Refused(refusal.text()),
            other => Self::Text(other.text()),
        }
    }
}

pub(crate) fn other_version() -> Text {
    text!("Update Kodosi on both computers.")
}

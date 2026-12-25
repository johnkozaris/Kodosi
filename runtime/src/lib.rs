//! The engine of Kodosi. One build is a computer (`host`), which runs sessions and agents, the
//! other a phone (`phone`).

#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

#[cfg(not(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "ios", target_arch = "aarch64"),
    all(target_os = "android", target_arch = "aarch64"),
    all(
        target_os = "windows",
        target_env = "msvc",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
compile_error!(
    "Kodosi supports arm64 macOS, x86_64 Linux GNU, x86_64 or arm64 Windows MSVC, and arm64 iOS and Android"
);

#[cfg(not(any(feature = "host", feature = "phone")))]
compile_error!("Build the runtime for a computer (host) or for a phone (phone)");
#[cfg(all(feature = "host", feature = "phone"))]
compile_error!("A computer hosts sessions, and a phone has the talk: build one of the two");
#[cfg(all(any(target_os = "ios", target_os = "android"), feature = "host"))]
compile_error!(
    "Phones view sessions hosted elsewhere: build with --no-default-features --features phone"
);

#[macro_use]
pub mod text;
pub mod agents;
pub mod canvas;
pub mod chat;
#[cfg(feature = "host")]
pub mod cli;
mod clock;
mod config;
mod deeds;
pub mod desktop;
pub mod diagnostics;
#[cfg(feature = "host")]
mod documents;
pub mod dosi;
pub mod files;
#[cfg(feature = "host")]
mod folders;
#[cfg(feature = "host")]
mod git;
mod hex;
pub(crate) mod identity;
pub mod links;
#[cfg(feature = "host")]
pub mod local_host;
mod names;
pub(crate) mod network;
mod notes;
mod paths;
pub mod pipe;
pub(crate) mod projects;
pub mod prose;
pub mod protocol;
pub mod provider;
mod runtime;
mod saver;
#[cfg(feature = "host")]
mod skills;
pub mod speech;
#[cfg(feature = "host")]
pub mod stage;
mod steps;
#[cfg(feature = "phone")]
pub mod talk;
pub mod terminal;
pub mod video;
mod wake;
mod worktree;

pub use config::{Config, HostKind};
pub use protocol::{Command, CommandEnvelope, Event, EventBody};
pub use runtime::{RuntimeHandle, WAITING_COMMANDS, start};
#[cfg(feature = "phone")]
pub use runtime::{TalkInput, TalkLine};

pub const PRODUCT_VERSION: &str = env!("KODOSI_VERSION");

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    Busy,
    EnterHeld,
    Stopped,
    NotFound,
    Stale,
    Invalid(String),
    Refused(text::Text),
    NotAllowed(text::Text),
    Text(text::Text),
    Input {
        reason: text::Text,
        unconfirmed: bool,
    },
    HostBusy(text::Text),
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

    pub fn text(&self) -> text::Text {
        match self {
            Self::Busy => text!("Kodosi is busy. Try again."),
            Self::EnterHeld => {
                text!("Kodosi typed the text. Wait for a person to press Enter. Don't resend it.")
            }
            Self::Stopped => text!("Kodosi has stopped."),
            Self::NotFound => text!("This session is no longer available."),
            Self::Stale => text!("The session or the account changed. Try again."),
            Self::Invalid(words) | Self::Other(words) => text::Text::plain(words.clone()),
            Self::Refused(text)
            | Self::NotAllowed(text)
            | Self::Text(text)
            | Self::Input { reason: text, .. }
            | Self::HostBusy(text) => text.clone(),
            Self::HostOutdated { .. } => {
                text!("Kodosi was updated, but its host still runs the earlier version.")
            }
            Self::Io(error) => text::Text::plain(error.to_string()),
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

impl From<text::Text> for Error {
    fn from(text: text::Text) -> Self {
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

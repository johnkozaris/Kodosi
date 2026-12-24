//! The one host of a data folder, and the socket over which apps and commands reach it.

use std::{path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    CommandEnvelope, Error, Event, EventBody, HostKind,
    protocol::{ClientKind, SessionKind},
    text::Text,
};

pub(crate) mod desktop;

const VERSION: u32 = crate::protocol::VERSION;
const STOP_WAIT: Duration = Duration::from_secs(12);
const MAX_FRAME: usize = 8 * 1024 * 1024 + 64 * 1024;
const MAX_CONNECTIONS: usize = 64;
const HELLO_TIMEOUT: Duration = Duration::from_secs(3);
const STOPPING_HOST_WAIT: Duration = Duration::from_secs(15);
const STOPPING_HOST_RETRY: Duration = Duration::from_millis(20);
const LOCK_WAIT: Duration = Duration::from_secs(15);
const LOCK_RETRY: Duration = Duration::from_millis(50);
const START_WAIT: Duration = Duration::from_secs(15);
const ACCOUNT_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
    version: u32,
    root: String,
    session_id: Option<Uuid>,
    pipe: Option<Uuid>,
    #[serde(default = "a_command")]
    client: ClientKind,
    /// The language of the app, which its host speaks too.
    #[serde(default)]
    language: String,
}

const fn a_command() -> ClientKind {
    ClientKind::Command
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Welcome {
    version: u32,
    error: Option<String>,
    #[serde(default)]
    events: Vec<Value>,
    #[serde(default)]
    host: Option<HostDescription>,
    #[serde(default)]
    terminals: usize,
    #[serde(default)]
    terminal: Option<TerminalWelcome>,
    #[serde(default)]
    refusal: Option<Refusal>,
}

impl Welcome {
    fn refusal(reason: impl Into<String>) -> Self {
        Self {
            version: VERSION,
            error: Some(reason.into()),
            ..Self::default()
        }
    }

    fn refused(error: &Error) -> Self {
        Self {
            refusal: Refusal::of(error),
            ..Self::refusal(error.to_string())
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Refusal {
    Busy,
    Stopped,
    NotFound,
    Stale,
}
impl Refusal {
    const fn of(error: &Error) -> Option<Self> {
        match error {
            Error::Busy => Some(Self::Busy),
            Error::Stopped => Some(Self::Stopped),
            Error::NotFound => Some(Self::NotFound),
            Error::Stale => Some(Self::Stale),
            _ => None,
        }
    }
    const fn error(self) -> Error {
        match self {
            Self::Busy => Error::Busy,
            Self::Stopped => Error::Stopped,
            Self::NotFound => Error::NotFound,
            Self::Stale => Error::Stale,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalWelcome {
    incarnation_id: Uuid,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ClientRequest {
    Command {
        command: Box<CommandEnvelope>,
    },
    Stop {
        force: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        update: bool,
    },
}

/// What a host says to an app or a command.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FromHost<E = Value> {
    Event {
        event: E,
    },
    /// The client fell behind, so a snapshot follows.
    Resync,
    Stopping,
    /// The host does not stop.
    Rejected {
        message: Text,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostDescription {
    pub pid: u32,
    pub kind: HostKind,
}

pub(crate) fn local_sessions(events: &[Event]) -> usize {
    events
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            EventBody::SessionsSnapshot { sessions, .. } => Some(
                sessions
                    .iter()
                    .filter(|session| session.kind == SessionKind::Local)
                    .count(),
            ),
            _ => None,
        })
        .unwrap_or(0)
}

mod app;
mod client;
mod framing;
mod server;

pub use app::{
    AppClaim, Forwarded, MAX_ACTIVATION_BYTES, claim_app, forward_activation, serve_activations,
};
pub use client::{
    Client, Commands, Events, TerminalClient, VideoClient, connect_or_start, stop_other_host,
    wait_until_stopped,
};
pub use framing::{
    FrameReader, InputAck, TerminalFrame, read_shown, read_terminal, write_control, write_input,
    write_refresh, write_resize, write_took,
};
pub use server::{HostLock, LocalServer, lock_data_root, serve};
use server::{role_endpoint, root_identity};

pub(crate) fn namespace(root: &Path) -> String {
    root_identity(root)[..24].to_owned()
}

#[cfg(test)]
mod tests;

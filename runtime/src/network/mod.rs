use std::{collections::BTreeSet, path::PathBuf};

#[cfg(feature = "host")]
use bytes::Bytes;
use reqwest::Url;
use serde::{Deserialize, Serialize};
#[cfg(feature = "host")]
use serde_json::Value;
#[cfg(feature = "host")]
use tokio::sync::oneshot;
use uuid::Uuid;

#[cfg(feature = "host")]
use crate::terminal::Resize;
use crate::{
    EventBody,
    protocol::{DeviceReset, Reply},
    text::Text,
};

mod backend_client;
pub(crate) mod crypto;
mod error;
#[cfg(test)]
pub(crate) mod fake_backend;
mod http;
mod pace;
mod remote;
mod terminal_connections;
mod wire;

#[cfg(test)]
mod tests;

pub(crate) use backend_client::BackendClient;
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) use backend_client::device_label;
pub(crate) use backend_client::host_label;
pub(crate) use backend_client::{
    DELETION_LIFE, LINK_LIFE, Marked, NoteWrite, NotesPage, Over, ProjectMember, SIGN_IN_LIFE,
    SavedSignIn, SignIn, Waits, shareable,
};
pub use error::Error;
pub(crate) use error::{Result, invalid, unconfirmed, untrusted};
pub(crate) use pace::{Backoff, Moment, stagger};
#[cfg(test)]
pub(crate) use remote::test_remote_connection;
pub(crate) use remote::{RemoteConnection, RemoteControl, RemoteUpdate};
#[cfg(feature = "host")]
pub(crate) use terminal_connections::Answering;

#[derive(Clone)]
pub(crate) struct BackendConfig {
    pub api_url: Url,
    pub issuer: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    pub data_root: PathBuf,
    pub secret_service: String,
    pub isolated: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Identity {
    pub user_id: String,
    pub device_id: String,
    pub display_name: String,
    pub enrolled: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct BackendEvent {
    pub generation: u64,
    pub user_id: Option<String>,
    pub event: NetworkEvent,
}

#[derive(Debug, Clone)]
pub(crate) enum NetworkEvent {
    /// The apps get it as it is.
    App(EventBody),
    Account(AccountNews),
    /// The projects, and which of them the server marks as unread.
    Projects {
        list: EventBody,
        marked: BTreeSet<String>,
    },
    Sessions(Vec<RemoteSession>),
    #[cfg(feature = "host")]
    Sharing(SessionSharing),
    Terminal(TerminalNotice),
    /// The computers of this account that are online, while the connection tells.
    Hosts(Option<Vec<String>>),
    /// Where else the person is, while the connection tells.
    Elsewhere(Option<Elsewhere>),
    Dosi(Option<u64>),
    Notes(Option<u64>),
    Speech,
}

impl From<EventBody> for NetworkEvent {
    fn from(event: EventBody) -> Self {
        Self::App(event)
    }
}

/// What happened to the sign-in of this device.
#[derive(Debug, Clone)]
pub(crate) enum AccountNews {
    /// Another person or nobody is signed in, a saved sign-in waits for something else, or the
    /// trust in this device changed.
    Changed,
    /// The page that signs the person in, with the code that they type there if it asks for one.
    Page {
        address: String,
        code: Option<String>,
    },
    Finishing,
    /// This device waits until it may start fresh, or it does not.
    Reset(Option<DeviceReset>),
    /// The code that another device has to take, as text and for a camera.
    LinkCode {
        code: String,
        qr: Vec<String>,
    },
    /// The other device did not approve this one, with the reason if the person can use it.
    LinkEnded(Option<Text>),
    /// The page where the person confirms that the account goes.
    DeletionPage(String),
}

impl From<AccountNews> for NetworkEvent {
    fn from(news: AccountNews) -> Self {
        Self::Account(news)
    }
}

/// Whom a session of this computer is shared with.
#[cfg(feature = "host")]
#[derive(Debug, Clone)]
pub(crate) struct SessionSharing {
    pub session: Uuid,
    pub incarnation: Uuid,
    pub shared_with: Vec<String>,
    pub project: Option<Uuid>,
    pub project_sequence: u64,
}

#[derive(Debug)]
pub(crate) struct BackendReply {
    pub generation: u64,
    pub user_id: Option<String>,
    pub events: Vec<NetworkEvent>,
    pub answer: Answered,
}

/// How a command that worked is answered.
#[derive(Debug)]
pub(crate) enum Answered {
    /// With an event that comes later.
    Later,
    Done,
    With(Reply),
}

#[cfg(feature = "host")]
#[derive(Debug, Clone)]
pub(crate) struct LocalPublication {
    pub session_id: Uuid,
    pub incarnation_id: Uuid,
    pub name: String,
    pub project_id: Option<Uuid>,
    pub project_sequence: u64,
    pub shared_with: std::collections::BTreeSet<String>,
    pub restored_from: Option<Uuid>,
    pub dosi: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the server's facts of a session"
)]
#[derive(Debug, Clone)]
pub(crate) struct RemoteSession {
    pub id: Uuid,
    pub incarnation_id: Uuid,
    pub name: String,
    pub owner_user_id: String,
    pub owner_name: String,
    pub host_device_id: String,
    pub host_name: String,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub shared_with: Vec<String>,
    pub online: bool,
    pub status: Option<TerminalStatus>,
    pub hidden: bool,
    pub restored_from: Option<Uuid>,
    pub marked_unread: bool,
    pub dosi: bool,
}

/// The relay server reads this metadata, so it carries no terminal or program text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TerminalStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::terminal::ProgramState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::terminal::BlockedKind>,
    #[serde(default, skip_serializing_if = "crate::terminal::no_helpers")]
    pub helpers: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attention: bool,
}

impl TerminalStatus {
    #[cfg(feature = "host")]
    pub(crate) fn of(metadata: &crate::terminal::TerminalMetadata) -> Self {
        Self {
            program: metadata.program.clone(),
            account: metadata.account.filter(|_| metadata.program.is_some()),
            state: metadata.status.as_ref().map(|status| status.state),
            kind: metadata.status.as_ref().and_then(|status| status.kind),
            helpers: if metadata.program.is_some() {
                metadata.helpers
            } else {
                0
            },
            attention: false,
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn marked(mut self, marked: Option<crate::terminal::Waiting>) -> Self {
        self.attention = marked.is_some() && self.waiting() == marked;
        self
    }

    pub(crate) fn waiting(&self) -> Option<crate::terminal::Waiting> {
        self.state.and_then(|state| state.waiting(false))
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.program
            .as_deref()
            .is_none_or(crate::agents::is_agent_name)
            && (self.account.is_none() || self.program.is_some())
            && (self.kind.is_none() || self.state == Some(crate::terminal::ProgramState::Blocked))
            && (self.helpers == 0 || self.program.is_some())
            && (!self.attention || self.waiting().is_some())
    }

    pub(crate) fn program_status(&self) -> Option<crate::terminal::ProgramStatus> {
        Some(crate::terminal::ProgramStatus {
            state: self.state?,
            kind: self.kind,
            progress: None,
            title: None,
            message: None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum TerminalControl {
    /// Raw input travels in a frame of its own.
    #[serde(skip)]
    Input {
        bytes: Vec<u8>,
    },
    Message {
        delivery: Uuid,
        text: String,
    },
    Paste {
        names: Vec<String>,
        text: String,
    },
    Resize {
        #[serde(flatten)]
        size: crate::terminal::ViewSize,
        claim: bool,
    },
    Focus {
        focused: bool,
    },
    Interrupt,
    Close,
    Canvas {
        request: crate::canvas::CanvasRequest,
    },
    Agent {
        change: Box<crate::agents::AgentSettings>,
    },
    Seen,
    Changes,
}

#[derive(Debug)]
pub struct CheckpointCut {
    pub checkpoint: crate::terminal::Checkpoint,
    pub next_sequence: u64,
}

/// What the server and the people who view a session ask of it. It is a list and not steps, because
/// a terminal and Dosi's canvas both take it, and each refuses some kinds.
#[cfg(feature = "host")]
pub(crate) enum HostRequest {
    ResetPresence {
        owner: Option<String>,
    },
    Connected {
        connection_id: Uuid,
        user_id: String,
        device_id: String,
        lifetime: tokio_util::sync::CancellationToken,
    },
    Bootstrap {
        request_id: Uuid,
        history: bool,
        image_data_bytes: u64,
        reply: oneshot::Sender<std::result::Result<CheckpointCut, Text>>,
    },
    Control {
        connection_id: Uuid,
        control: TerminalControl,
        authorization: tokio_util::sync::CancellationToken,
        reply: oneshot::Sender<std::result::Result<Value, Text>>,
    },
    Disconnected {
        connection_id: Uuid,
    },
    Document {
        connection_id: Uuid,
        key: String,
        name: String,
        reply: oneshot::Sender<std::result::Result<crate::canvas::PipeEnds, Text>>,
    },
    File {
        connection_id: Uuid,
        authorization: tokio_util::sync::CancellationToken,
        file: HostFile,
        to: FileUse,
        reply: oneshot::Sender<std::result::Result<Value, Text>>,
    },
}

#[cfg(feature = "host")]
pub(crate) enum HostFile {
    Known {
        name: String,
        size: u64,
        digest: [u8; 32],
    },
    Whole(crate::terminal::SentFile),
}

#[cfg(feature = "host")]
#[derive(Clone)]
pub(crate) enum PublishedFrame {
    Metadata(crate::terminal::TerminalMetadata),
    BootstrapBarrier { request_id: Uuid },
    Raw { sequence: u64, bytes: Bytes },
    Resize(Resize),
    Closed { reason: Text, final_sequence: u64 },
}

#[cfg(feature = "host")]
pub(crate) type PublicationOutput = tokio::sync::broadcast::Receiver<PublishedFrame>;
#[cfg(feature = "host")]
pub(crate) type PublishedStatus = tokio::sync::watch::Receiver<TerminalStatus>;

#[cfg(test)]
pub(crate) use backend_client::NotesServer;
#[cfg(test)]
pub(crate) use terminal_connections::RemoteRequest as TestRemoteRequest;
pub(crate) use terminal_connections::{
    CONTROL_TIMEOUT, Carried, LATE, RECONNECT_WAIT, STABLE_CONNECTION, TypingLine, Words,
    is_too_old,
};
pub(crate) use wire::FileUse;
pub(crate) use wire::{Elsewhere, End as TerminalEnd, TerminalNotice};

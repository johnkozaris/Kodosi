//! What goes over a connection to a session: what its views and the server ask of it, and what it
//! sends.

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "host")]
use tokio::sync::{broadcast, watch};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    agents::AgentSettings,
    canvas::CanvasRequest,
    files::SentFile,
    network::{Result, wire::FileUse},
    terminal::{Checkpoint, ViewSize},
};
#[cfg(feature = "host")]
use crate::{
    network::TerminalStatus,
    pipe::PipeEnds,
    terminal::{Resize, TerminalMetadata},
    text::Text,
};

/// What a view asks of a session.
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
        size: ViewSize,
        claim: bool,
    },
    Focus {
        focused: bool,
    },
    Interrupt,
    Close,
    Canvas {
        request: CanvasRequest,
    },
    Agent {
        change: Box<AgentSettings>,
    },
    Seen,
    Changes,
}

/// What this device asks of a session on another computer, besides what is typed.
pub(crate) enum RemoteRequest {
    Control {
        control: TerminalControl,
        reply: oneshot::Sender<Result<Value>>,
    },
    Checkpoint,
    PipeOpen {
        pipe: Uuid,
        key: String,
        name: String,
        frames: mpsc::Sender<Vec<u8>>,
        lifetime: CancellationToken,
    },
    PipeData {
        pipe: Uuid,
        more: bool,
        part: Bytes,
    },
    PipeClose {
        pipe: Uuid,
    },
    File {
        file: SentFile,
        to: FileUse,
        reply: oneshot::Sender<Result<Option<String>>>,
    },
}

/// The whole screen of a session, and where its output goes on from there.
#[derive(Debug)]
pub(crate) struct CheckpointCut {
    pub checkpoint: Checkpoint,
    pub next_sequence: u64,
}

/// The words say why it did not work.
#[cfg(feature = "host")]
type Answer<T> = oneshot::Sender<std::result::Result<T, Text>>;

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
        lifetime: CancellationToken,
    },
    Bootstrap {
        request_id: Uuid,
        history: bool,
        image_data_bytes: u64,
        reply: Answer<CheckpointCut>,
    },
    Control {
        connection_id: Uuid,
        control: TerminalControl,
        authorization: CancellationToken,
        reply: Answer<Value>,
    },
    Disconnected {
        connection_id: Uuid,
    },
    Pipe {
        connection_id: Uuid,
        key: String,
        name: String,
        reply: Answer<PipeEnds>,
    },
    File {
        connection_id: Uuid,
        authorization: CancellationToken,
        file: HostFile,
        to: FileUse,
        reply: Answer<Value>,
    },
}

/// A file on its way to a session: which one it is, or all of it.
#[cfg(feature = "host")]
pub(crate) enum HostFile {
    Known {
        name: String,
        size: u64,
        digest: [u8; 32],
    },
    Whole(SentFile),
}

/// What a session sends to those who view it.
#[cfg(feature = "host")]
#[derive(Clone)]
pub(crate) enum PublishedFrame {
    Metadata(TerminalMetadata),
    BootstrapBarrier { request_id: Uuid },
    Raw { sequence: u64, bytes: Bytes },
    Resize(Resize),
    Closed { reason: Text, final_sequence: u64 },
}

#[cfg(feature = "host")]
pub(crate) type PublicationOutput = broadcast::Receiver<PublishedFrame>;
#[cfg(feature = "host")]
pub(crate) type PublishedStatus = watch::Receiver<TerminalStatus>;

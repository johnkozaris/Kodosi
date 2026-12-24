#[cfg(feature = "host")]
use std::sync::atomic::AtomicBool;
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
#[cfg(feature = "host")]
use reqwest::Method;
use serde_json::{Value, json};
#[cfg(feature = "host")]
use tokio::sync::{Mutex, RwLock, broadcast};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    BackendClient, Error, RemoteConnection, RemoteUpdate, Result, TerminalControl,
    http::Credentials,
    invalid,
    wire::{self, SessionDto},
};
#[cfg(feature = "host")]
use super::{HostRequest, LocalPublication, PublicationOutput, PublishedFrame, PublishedStatus};

mod calls;
mod channel;
#[cfg(feature = "host")]
mod host;
mod link;
mod media;
#[cfg(feature = "host")]
mod pacer;
mod participant;
mod peers;
mod pipe;
mod route;
mod scream;
mod socket;
mod typing;

#[cfg(feature = "host")]
pub(crate) use calls::{Answering, answer as answer_calls};
pub(crate) use calls::{Lines, ask as ask_computer};
pub(crate) use channel::ChannelKeys;
pub(crate) use link::{Link, Wait, run as run_link};
pub(crate) use participant::connect as connect_remote;
pub(crate) use peers::Peers;
pub(crate) use typing::{Carried, TypingLine, Words, is_too_old};

pub(crate) const STABLE_CONNECTION: Duration = Duration::from_mins(1);
pub(crate) const CONTROL_TIMEOUT: Duration = Duration::from_secs(12);
/// How long the other side may be silent before the person sees that it is.
pub(crate) const LATE: Duration = Duration::from_secs(1);
pub(crate) const RECONNECT_WAIT: Duration = Duration::from_secs(10);
const TRUST_CHECK: Duration = Duration::from_mins(5);
const CHANNEL_SILENCE: Duration = Duration::from_secs(45);
#[cfg(feature = "host")]
impl LocalPublication {
    pub(super) fn matches(&self, dto: &SessionDto, credentials: &Credentials) -> bool {
        self.session_id == dto.id
            && self.incarnation_id == dto.incarnation_id
            && dto.host_device_id == credentials.keys.device_id
            && dto.owner_user_id == credentials.user_id
            && self.dosi == dto.dosi
    }
}

// Readers must see the owner's choices and the server's report from the same update.
#[cfg(feature = "host")]
pub(super) struct Sharing {
    pub local: LocalPublication,
    pub reported: SessionDto,
}

#[cfg(feature = "host")]
pub(crate) struct Publication {
    pub(super) drained: CancellationToken,
    pub(super) sharing: RwLock<Sharing>,
    /// Ends when the session does, or the sign-in that shares it.
    pub cancel: CancellationToken,
    pub refresh: Notify,
    // Serialize writes per session. A retry may only remove access, never replay a grant.
    pub(super) pending_revocations: Mutex<bool>,
    closing: AtomicBool,
    requests: mpsc::Sender<HostRequest>,
    status: PublishedStatus,
    lines: Arc<host::Lines>,
}
#[cfg(feature = "host")]
impl Publication {
    pub(crate) fn new(
        info: LocalPublication,
        requests: mpsc::Sender<HostRequest>,
        status: PublishedStatus,
        dto: SessionDto,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            sharing: RwLock::new(Sharing {
                local: info,
                reported: dto,
            }),
            cancel,
            refresh: Notify::new(),
            drained: CancellationToken::new(),
            pending_revocations: Mutex::new(false),
            closing: AtomicBool::new(false),
            requests,
            status,
            lines: Arc::default(),
        }
    }
    pub(crate) async fn clear_sharing(&self) {
        let mut pending = self.pending_revocations.lock().await;
        let info = &mut self.sharing.write().await.local;
        info.shared_with.clear();
        info.project_id = None;
        *pending = false;
    }

    pub(crate) fn invalidate(&self) {
        self.refresh.notify_one();
    }
}

#[cfg(feature = "host")]
const MOST_PIPES: usize = 16;

/// What a view asks of a session on another computer, besides what is typed.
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
        file: crate::terminal::SentFile,
        to: wire::FileUse,
        reply: oneshot::Sender<Result<Option<String>>>,
    },
}

pub(super) fn open_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    cancel: CancellationToken,
    (id, key, name): (Uuid, String, String),
) -> (crate::canvas::PipeEnds, tokio::task::JoinHandle<()>) {
    let (to_view, receiver) = mpsc::channel(crate::canvas::PIPE_QUEUE);
    let (sender, from_view) = mpsc::channel(crate::canvas::PIPE_QUEUE);
    let carrying = tokio::spawn(async move {
        let lifetime = cancel.child_token();
        lifetime
            .run_until_cancelled(carry_pipe(
                commands,
                (id, key, name),
                to_view,
                from_view,
                lifetime.clone(),
            ))
            .await;
    });
    (crate::canvas::PipeEnds { sender, receiver }, carrying)
}

async fn carry_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    (pipe, key, name): (Uuid, String, String),
    frames: mpsc::Sender<Vec<u8>>,
    mut from_view: mpsc::Receiver<Vec<u8>>,
    lifetime: CancellationToken,
) {
    let opened = RemoteRequest::PipeOpen {
        pipe,
        key,
        name,
        frames,
        lifetime,
    };
    if commands.send(opened).await.is_err() {
        return;
    }
    while let Some(frame) = from_view.recv().await {
        for (more, part) in pipe::parts(frame) {
            let data = RemoteRequest::PipeData { pipe, more, part };
            if commands.send(data).await.is_err() {
                return;
            }
        }
    }
    drop(commands.send(RemoteRequest::PipeClose { pipe }).await);
}

/// `output` is what the session says from now on.
#[cfg(feature = "host")]
pub(crate) fn spawn_host(
    network: BackendClient,
    publication: Arc<Publication>,
    output: PublicationOutput,
) {
    tokio::spawn(async move {
        let _completion = publication.drained.drop_guard_ref();
        publication
            .cancel
            .run_until_cancelled(host::stay_reachable(&network, &publication, output))
            .await;
    });
}

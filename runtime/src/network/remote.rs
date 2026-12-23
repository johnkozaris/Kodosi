//! A session of another computer, as this device uses it.

use std::time::Duration;

use bytes::Bytes;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    CONTROL_TIMEOUT, Error, FileUse, RemoteSession, Result, TerminalControl, TerminalEnd,
    error::unconfirmed,
    invalid,
    terminal_connections::{self, RemoteRequest},
};
use crate::text::Text;

pub(crate) struct RemoteLoss {
    pub reason: Text,
    pub input_unconfirmed: bool,
}

impl From<Text> for RemoteLoss {
    fn from(reason: Text) -> Self {
        Self {
            reason,
            input_unconfirmed: false,
        }
    }
}

pub(crate) enum RemoteUpdate {
    Ended(TerminalEnd),
    Checkpoint {
        checkpoint: crate::terminal::Checkpoint,
        next_sequence: u64,
    },
    Raw {
        sequence: u64,
        bytes: Bytes,
    },
    Metadata(crate::terminal::TerminalMetadata),
    Resize {
        rows: u16,
        cols: u16,
        cell: crate::terminal::CellPixels,
        at_sequence: u64,
    },
    Resync,
    Closed(RemoteLoss),
    File {
        sent: u64,
        total: u64,
    },
    Stalled(bool),
    Direct(bool),
}

pub(crate) struct RemoteConnection {
    pub session: RemoteSession,
    pub updates: mpsc::Receiver<RemoteUpdate>,
    pub(super) commands: mpsc::Sender<RemoteRequest>,
    pub(super) cancellation: CancellationToken,
}

#[derive(Clone)]
pub(crate) struct RemoteControl {
    commands: mpsc::Sender<RemoteRequest>,
    cancellation: CancellationToken,
}

impl RemoteConnection {
    pub(crate) fn control_handle(&self) -> RemoteControl {
        RemoteControl {
            commands: self.commands.clone(),
            cancellation: self.cancellation.clone(),
        }
    }

    pub(crate) fn disconnect(&self) {
        self.cancellation.cancel();
    }
}

impl RemoteControl {
    fn tell(&self, request: RemoteRequest) -> Result<()> {
        if self.cancellation.is_cancelled() {
            return Err(Error::Closed);
        }
        self.commands
            .try_send(request)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Closed,
            })
    }

    /// Queues the request now, and waits for its answer later. `Closed` and `Busy` say that
    /// nothing was sent.
    fn ask<T: Send>(
        &self,
        request: RemoteRequest,
        answer: oneshot::Receiver<T>,
        within: Duration,
    ) -> impl Future<Output = Result<T>> + Send + use<T> {
        let asked = self.tell(request);
        let ended = self.cancellation.clone();
        async move {
            asked?;
            tokio::select! {
                biased;
                answer = tokio::time::timeout(within, answer) => answer
                    .map_err(|_| Error::Text(text!("The session's computer did not confirm the operation, and Kodosi did not send it again.")))?
                    .map_err(|_| unconfirmed()),
                () = ended.cancelled() => Err(unconfirmed()),
            }
        }
    }

    pub(crate) async fn send_control(&self, control: TerminalControl) -> Result<Value> {
        let (reply, answer) = oneshot::channel();
        let request = RemoteRequest::Control { control, reply };
        self.ask(request, answer, CONTROL_TIMEOUT).await?
    }

    pub(crate) fn open_pipe(
        &self,
        pipe: Uuid,
        key: String,
        name: String,
    ) -> Result<(crate::canvas::PipeEnds, tokio::task::JoinHandle<()>)> {
        if self.cancellation.is_cancelled() {
            return Err(Error::Closed);
        }
        Ok(terminal_connections::open_pipe(
            self.commands.clone(),
            self.cancellation.clone(),
            (pipe, key, name),
        ))
    }

    pub(crate) fn delivered(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        let (reply, answer) = oneshot::channel();
        let asked = self.ask(RemoteRequest::Delivered { reply }, answer, CONTROL_TIMEOUT);
        async move {
            asked.await.map_err(|error| match error {
                Error::Closed => unconfirmed(),
                error => error,
            })
        }
    }

    pub(crate) fn send_file(
        &self,
        file: crate::terminal::SentFile,
        to: FileUse,
    ) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        let (reply, answer) = oneshot::channel();
        let request = RemoteRequest::File { file, to, reply };
        let asked = self.ask(request, answer, Duration::MAX);
        async move {
            asked.await.map_err(|error| match error {
                Error::Busy => error,
                _ => invalid(
                    "The connection to the other computer was lost, so the file did not arrive. Send it again.",
                ),
            })?
        }
    }

    pub(crate) async fn request_checkpoint(&self) -> Result<()> {
        self.tell(RemoteRequest::Checkpoint)
    }
}

impl Drop for RemoteConnection {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[cfg(test)]
pub(crate) fn test_remote_connection(
    session: RemoteSession,
) -> (
    RemoteConnection,
    mpsc::Receiver<RemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
) {
    let (commands, requests) = mpsc::channel(128);
    let (updates_tx, updates) = mpsc::channel(128);
    let connection = RemoteConnection {
        session,
        updates,
        commands,
        cancellation: CancellationToken::new(),
    };
    (connection, requests, updates_tx)
}

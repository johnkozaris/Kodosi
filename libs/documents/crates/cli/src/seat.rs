use std::{path::Path, time::Duration};

use document::{CONTRACT, Frame, ToClient, ToDocument, contract};
use documents::{Documents, Pipe, Viewer};
use serde_json::Value;
use tokio::time::Instant;

use crate::Failed;

const ANSWER_LIMIT: Duration = Duration::from_mins(1);

/// An agent's place at one open document.
pub(crate) struct Seat {
    pub(crate) viewer: Viewer,
    pub(crate) can_edit: bool,
    pub(crate) used_at: Instant,
    pub(crate) client: String,
    pipe: Pipe,
    revision_prefix: String,
    seq: u64,
    next_query: u64,
}

impl Seat {
    pub(crate) async fn open(
        documents: &Documents,
        path: &Path,
        viewer: Viewer,
    ) -> Result<Self, Failed> {
        let mut pipe = documents.open(path, viewer.clone()).await?;
        let number = getrandom::u64().map_err(|error| Failed::Io(error.into()))?;
        let client = format!("agent-{number}");
        let join = ToDocument::Join {
            contract: CONTRACT,
            client: client.clone(),
            epoch: 0,
            rev: 0,
            fresh: true,
        };
        send(&pipe, &join).await?;
        loop {
            match message(&mut pipe).await? {
                ToClient::Joined {
                    epoch,
                    can_edit,
                    seq,
                    ..
                } => {
                    return Ok(Self {
                        viewer,
                        can_edit,
                        used_at: Instant::now(),
                        client,
                        pipe,
                        revision_prefix: format!("{epoch:x}-"),
                        seq: seq.unwrap_or(0),
                        next_query: 1,
                    });
                }
                ToClient::Closed { reason } => {
                    return Err(Failed::Says(format!("The document closed: {reason:?}.")));
                }
                _ => {}
            }
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.pipe.is_closed()
    }

    fn revision(&self, rev: u64) -> String {
        format!("{}{rev}", self.revision_prefix)
    }

    pub(crate) async fn query(&mut self, body: Value) -> Result<(String, Value), Failed> {
        self.ask(|id| ToDocument::Query { id, body }).await
    }

    pub(crate) async fn people(&mut self) -> Result<Value, Failed> {
        Ok(self.ask(|id| ToDocument::People { id }).await?.1)
    }

    async fn ask(
        &mut self,
        asked: impl FnOnce(u64) -> ToDocument,
    ) -> Result<(String, Value), Failed> {
        let id = self.next_query;
        self.next_query += 1;
        send(&self.pipe, &asked(id)).await?;
        loop {
            if let ToClient::Answer {
                id: answered,
                rev,
                body,
            } = message(&mut self.pipe).await?
                && answered == id
            {
                self.used_at = Instant::now();
                return Ok((self.revision(rev), body));
            }
        }
    }

    pub(crate) async fn apply(&mut self, base: &str, body: Value) -> Result<String, Failed> {
        let base = base
            .strip_prefix(&self.revision_prefix)
            .and_then(|rev| rev.parse().ok())
            .ok_or_else(|| {
                Failed::Refused(
                    "This revision belongs to a different document or opening. Read again.".into(),
                )
            })?;
        self.seq += 1;
        let seq = self.seq;
        send(&self.pipe, &ToDocument::Change { seq, base, body }).await?;
        loop {
            let answer = message(&mut self.pipe).await.map_err(|failed| {
                Failed::Says(format!(
                    "{failed} The change may have gone in. Read again before you send it again."
                ))
            })?;
            match answer {
                ToClient::Changed(changed)
                    if changed.client == self.client && changed.seq == seq =>
                {
                    self.used_at = Instant::now();
                    return Ok(self.revision(changed.rev));
                }
                ToClient::Refused {
                    seq: refused,
                    detail,
                    reason,
                } if refused == seq => {
                    self.seq -= 1;
                    return Err(Failed::Refused(detail.unwrap_or_else(|| {
                        format!("The change was refused: {reason:?}. Read again.")
                    })));
                }
                _ => {}
            }
        }
    }
}

async fn send(pipe: &Pipe, message: &ToDocument) -> Result<(), Failed> {
    pipe.send(contract::encode_message(message))
        .await
        .map_err(|closed| Failed::Says(closed.to_string()))
}

async fn message(pipe: &mut Pipe) -> Result<ToClient, Failed> {
    loop {
        let frame = tokio::time::timeout(ANSWER_LIMIT, pipe.receive())
            .await
            .map_err(|_| Failed::Says("The document did not answer.".to_owned()))?
            .ok_or_else(|| Failed::Says("The document closed.".to_owned()))?;
        match contract::decode::<ToClient>(&frame) {
            Ok(Frame::Message(message)) => return Ok(message),
            Ok(Frame::Asset { .. }) => {}
            Err(error) => return Err(Failed::Says(error.to_string())),
        }
    }
}

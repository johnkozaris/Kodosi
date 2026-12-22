//! The task that brings the frames of one pipe to its app, also across a connection that comes back.

use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::Instant,
};
use uuid::Uuid;

use super::{
    super::Scope,
    video::{Outlet, Video, next_took},
};
use crate::{
    chat::{ChatFrame, Frame},
    terminal::SessionChange,
    text::Text,
};

const PATIENCE: Duration = Duration::from_millis(1500);

pub(super) enum News {
    Open {
        attempt: Uuid,
        frames: mpsc::Receiver<Vec<u8>>,
        sender: mpsc::Sender<Vec<u8>>,
        scope: Scope,
    },
    Watch(Outlet),
    Down {
        reason: Option<Text>,
        scope: Scope,
    },
}

#[derive(Clone)]
pub(super) struct Carrier {
    pub(super) events: broadcast::Sender<crate::Event>,
    pub(super) direct: Option<mpsc::Sender<crate::Event>>,
    pub(super) consumer: Uuid,
}

impl Carrier {
    async fn send(&self, scope: &Scope, value: Value) -> bool {
        let Ok(mut event) = crate::Event::new(scope.user.clone(), scope.epoch, value) else {
            return true;
        };
        event.recipient = Some(self.consumer);
        if let Some(direct) = &self.direct {
            return direct.send(event).await.is_ok();
        }
        drop(self.events.send(event));
        true
    }
}

pub(super) enum ChatReader {
    /// Only the app can see unsent words. Remember the last conversation it saw.
    App(Option<String>),
    Other,
}

pub(super) struct Delivery {
    pub(super) pipe: Uuid,
    pub(super) chat: Option<ChatReader>,
    pub(super) carrier: Carrier,
    pub(super) scope: Scope,
    pub(super) news: mpsc::UnboundedReceiver<News>,
    pub(super) ended: mpsc::Sender<SessionChange>,
    pub(super) frames: Option<(Uuid, mpsc::Receiver<Vec<u8>>)>,
    pub(super) carried: bool,
    pub(super) sequence: u64,
    pub(super) lost_at: Option<Instant>,
    pub(super) reason: Option<Text>,
    pub(super) told: bool,
    pub(super) video: Option<Video>,
}

impl Delivery {
    pub(super) async fn run(self, closed: oneshot::Receiver<Scope>) {
        // Closing the pipe must release the stream even if a direct client stops reading.
        let carrier = self.carrier.clone();
        let pipe = self.pipe;
        let close = tokio::select! {
            biased;
            close = closed => close,
            () = self.forward() => return,
        };
        // A missing session closes the view. A client closing its own pipe
        // simply drops the sender and needs no final notification.
        if let Ok(scope) = close {
            carrier
                .send(&scope, json!({ "type": "document.closed", "pipe": pipe }))
                .await;
        }
    }

    async fn forward(mut self) {
        loop {
            let attempt = self.attempt();
            let display = self
                .video
                .as_mut()
                .and_then(|video| video.update_display(attempt));
            let takes = self.video.as_ref().is_none_or(Video::takes_more);
            let room = self.video.as_ref().and_then(Video::wants_room);
            let stale = self
                .video
                .as_ref()
                .filter(|_| display.is_none())
                .and_then(Video::stale_due);
            let patience = self.lost_at.filter(|_| !self.told).map(|at| at + PATIENCE);
            let going = tokio::select! {
                Some(news) = self.news.recv() => self.heard(news).await,
                frame = next_frame(&mut self.frames), if takes => match frame {
                    Some(frame) => self.carry(frame).await,
                    None => self.lost().await,
                },
                took = next_took(&mut self.video) => {
                    if let Some(video) = &mut self.video {
                        video.took(took, attempt);
                    }
                    true
                }
                permit = room_on(room) => {
                    if let Some(video) = &mut self.video {
                        video.room(permit);
                    }
                    true
                }
                _ = room_on(display) => true,
                () = until(stale) => {
                    if let Some(video) = &mut self.video {
                        video.go_stale();
                    }
                    true
                }
                () = until(patience) => {
                    self.tell_lost().await
                }
            };
            if !going {
                return;
            }
        }
    }

    fn attempt(&self) -> Option<Uuid> {
        self.frames.as_ref().map(|(attempt, _)| *attempt)
    }

    async fn heard(&mut self, news: News) -> bool {
        match news {
            News::Open {
                attempt,
                frames,
                sender,
                scope,
            } => {
                self.scope = scope;
                self.frames = Some((attempt, frames));
                self.carried = false;
                self.sequence = 0;
                if let Some(video) = &mut self.video {
                    video.opened(Some(sender));
                }
                self.send(json!({ "type": "document.opened", "pipe": self.pipe }))
                    .await
            }
            News::Watch(outlet) => {
                if let Some(video) = &mut self.video {
                    video.watched(outlet);
                }
                true
            }
            News::Down { reason, scope } => {
                self.scope = scope;
                self.frames = None;
                if let Some(video) = &mut self.video {
                    video.opened(None);
                }
                self.lost_at.get_or_insert_with(Instant::now);
                let changed = self.reason != reason;
                self.reason = reason;
                !(self.told && changed) || self.tell_lost().await
            }
        }
    }

    async fn carry(&mut self, frame: Vec<u8>) -> bool {
        if !self.carried {
            self.carried = true;
            self.lost_at = None;
            self.reason = None;
            self.told = false;
        }
        if let Some(video) = &mut self.video {
            video.queue(Bytes::from(frame));
            return true;
        }
        let Some(reader) = &mut self.chat else {
            return self.deliver(&frame).await;
        };

        // Skip items and message bodies. Only a snapshot or a facts change names a
        // conversation. An empty set of facts, like a null key, ends the old one.
        #[derive(serde::Deserialize)]
        struct Facts {
            #[serde(rename = "draftKey")]
            key: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct Snapshot {
            facts: Facts,
        }
        #[derive(serde::Deserialize)]
        struct Update<'a> {
            #[serde(borrow)]
            changes: Vec<Change<'a>>,
        }
        #[derive(serde::Deserialize)]
        struct Change<'a> {
            change: &'a str,
            facts: Option<Facts>,
        }

        let pipe = self.pipe;
        let facts = match serde_json::from_slice::<Frame<Snapshot, Update>>(&frame) {
            Ok(Frame::Sent {
                id,
                destination,
                refusal,
            }) => {
                let sent = SessionChange::ChatSent {
                    pipe,
                    id,
                    destination,
                    refusal,
                };
                return self.ended.send(sent).await.is_ok();
            }
            Ok(Frame::Picture(part)) => {
                let picture = SessionChange::ChatPicture {
                    pipe,
                    attempt: self.attempt(),
                    part,
                };
                return self.ended.send(picture).await.is_ok();
            }
            // Only this device writes into its message box.
            Ok(Frame::Draft { .. }) | Err(_) => return true,
            Ok(Frame::Snapshot(snapshot)) => Some(snapshot.facts),
            Ok(Frame::Update(update)) => update
                .changes
                .into_iter()
                .rfind(|change| change.change == "facts")
                .and_then(|change| change.facts),
            Ok(Frame::AnswerRejected(_)) => None,
        };
        // Deliver the local draft before the first frame that names its conversation.
        if let (ChatReader::App(previous), Some(facts)) = (reader, facts)
            && *previous != facts.key
        {
            *previous = facts.key;
            if let Some(key) = previous.clone()
                && !self.tell_draft(key).await
            {
                return false;
            }
        }
        // The words of a step are in the language of the device that shows them.
        let Ok(frame) = std::str::from_utf8(&frame) else {
            return true;
        };
        let frame = crate::text::rendered(frame, crate::text::language());
        self.deliver(frame.as_bytes()).await
    }

    async fn tell_draft(&mut self, key: String) -> bool {
        let (reply, draft) = oneshot::channel();
        let named = SessionChange::ChatNamed {
            pipe: self.pipe,
            key: key.clone(),
            reply,
        };
        if self.ended.send(named).await.is_err() {
            return false;
        }
        let draft = draft.await.unwrap_or_default();
        match serde_json::to_vec(&ChatFrame::Draft { key, draft }) {
            Ok(frame) => self.deliver(&frame).await,
            Err(_) => true,
        }
    }

    async fn deliver(&mut self, frame: &[u8]) -> bool {
        let parts = frame.len().div_ceil(crate::canvas::PART_BYTES);
        for (index, part) in frame.chunks(crate::canvas::PART_BYTES).enumerate() {
            let sent = self
                .send(json!({
                    "type": "document.frame",
                    "pipe": self.pipe,
                    "sequence": self.sequence,
                    "more": index + 1 < parts,
                    "data": crate::canvas::BASE64.encode(part),
                }))
                .await;
            if !sent {
                return false;
            }
            self.sequence += 1;
        }
        true
    }

    async fn lost(&mut self) -> bool {
        let Some((attempt, _)) = self.frames.take() else {
            return true;
        };
        if let Some(video) = &mut self.video {
            video.opened(None);
        }
        self.lost_at.get_or_insert_with(Instant::now);
        self.ended
            .send(SessionChange::PipeEnded {
                pipe: self.pipe,
                attempt,
                carried: self.carried,
            })
            .await
            .is_ok()
    }

    async fn tell_lost(&mut self) -> bool {
        self.told = true;
        self.send(json!({
            "type": "document.lost",
            "pipe": self.pipe,
            "message": self.reason,
        }))
        .await
    }

    async fn send(&self, value: Value) -> bool {
        self.carrier.send(&self.scope, value).await
    }
}

async fn next_frame(frames: &mut Option<(Uuid, mpsc::Receiver<Vec<u8>>)>) -> Option<Vec<u8>> {
    match frames {
        Some((_, frames)) => frames.recv().await,
        None => std::future::pending().await,
    }
}

async fn room_on<T>(stream: Option<mpsc::Sender<T>>) -> Option<mpsc::OwnedPermit<T>> {
    match stream {
        Some(stream) => stream.reserve_owned().await.ok(),
        None => std::future::pending().await,
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

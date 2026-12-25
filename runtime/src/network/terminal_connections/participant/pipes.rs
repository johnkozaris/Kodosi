//! The pipes that a viewer opened, and the videos that come beside them over a straight way.

use std::collections::BTreeMap;

use bytes::Bytes;
use tokio::sync::{mpsc, watch};
use tokio_util::{
    sync::{CancellationToken, DropGuard},
    task::AbortOnDropHandle,
};
use uuid::Uuid;

use super::super::{media, peers::Media, pipe};
use crate::network::Result;

pub(super) struct Pipes {
    open: BTreeMap<Uuid, Pipe>,
    /// The straight way to the session's computer, while there is one.
    way: watch::Receiver<Option<Media>>,
}

impl Pipes {
    pub(super) const fn new(way: watch::Receiver<Option<Media>>) -> Self {
        Self {
            open: BTreeMap::new(),
            way,
        }
    }

    pub(super) fn open(
        &mut self,
        id: Uuid,
        frames: mpsc::Sender<Vec<u8>>,
        lifetime: CancellationToken,
    ) {
        let pipe = Pipe {
            incoming: pipe::Incoming::new(frames),
            _lifetime: lifetime.drop_guard(),
            video: Video::Idle,
        };
        self.open.insert(id, pipe);
    }

    pub(super) fn has(&self, id: Uuid) -> bool {
        self.open.contains_key(&id)
    }

    /// Whether it was open.
    pub(super) fn close(&mut self, id: Uuid) -> bool {
        self.open.remove(&id).is_some()
    }

    /// Takes a part of a frame. Says no when the pipe closed, because nobody takes its frames.
    pub(super) fn accept(&mut self, id: Uuid, part: Bytes, more: bool) -> Result<bool> {
        let Some(pipe) = self.open.get_mut(&id) else {
            return Ok(true);
        };
        let taken = pipe.incoming.accept(part, more)?;
        if !taken {
            self.open.remove(&id);
        }
        Ok(taken)
    }

    /// The offer can come before the way.
    pub(super) fn offered(&mut self, id: Uuid, flow: u16) {
        if let Some(pipe) = self.open.get_mut(&id) {
            pipe.video = Video::Offered(flow);
            if let Some(way) = self.way.borrow().as_ref() {
                pipe.follow(Some(way));
            }
        }
    }

    /// Ends when the way changed, and the videos follow it.
    pub(super) async fn moved(&mut self) {
        if self.way.changed().await.is_err() {
            return std::future::pending().await;
        }
        let way = self.way.borrow_and_update();
        for pipe in self.open.values_mut() {
            pipe.follow(way.as_ref());
        }
    }
}

struct Pipe {
    incoming: pipe::Incoming,
    /// Ends what carries its frames on.
    _lifetime: DropGuard,
    video: Video,
}

enum Video {
    Idle,
    /// The session's computer sends it as this flow as soon as there is a straight way.
    Offered(u16),
    Playing {
        media: Media,
        _receiver: AbortOnDropHandle<()>,
    },
}

impl Pipe {
    fn follow(&mut self, link: Option<&Media>) {
        match (&self.video, link) {
            (Video::Offered(flow), Some(media)) => {
                self.video = match media::receive(media, *flow, self.incoming.frames.clone()) {
                    Some(receiver) => Video::Playing {
                        media: media.clone(),
                        _receiver: receiver,
                    },
                    None => Video::Idle,
                };
            }
            (Video::Playing { media, .. }, Some(current)) if media.same(current) => {}
            (Video::Playing { .. }, _) | (Video::Offered(_), None) => self.video = Video::Idle,
            _ => {}
        }
    }
}

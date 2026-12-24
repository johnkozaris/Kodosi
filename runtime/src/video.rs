//! A video on its way to an app: which picture shows, and when to ask for the next one.

use std::time::Duration;

use bytes::Bytes;
use stream::detail::{Coverage, Update};
pub use stream::{Codec, Encoded, FrameKind, viewer::Frame};
use tokio::{sync::mpsc, time::Instant};

const MOMENT: Duration = Duration::from_millis(500);
const SILENCE: Duration = Duration::from_secs(1);
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(1);
pub(crate) const SHOWN_QUEUE: usize = 8;
pub(crate) const TOOK_QUEUE: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Message(Bytes),
    Sound(Bytes),
    Frame(Bytes),
    Detail(Bytes),
    Stale(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    Taken,
    Failed,
    Restart,
}

#[derive(Debug)]
pub struct VideoWatch {
    pub shown: mpsc::Receiver<Shown>,
    pub took: mpsc::Sender<Took>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Holds {
    Nothing,
    Stream,
    Gap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrival {
    Hand,
    Drop { ask: bool },
}

#[derive(Debug)]
pub(crate) struct Viewing {
    holds: Holds,
    last: Option<u32>,
    detail: Coverage,
    waiting_since: Option<Instant>,
    asked_at: Option<Instant>,
    heard_at: Option<Instant>,
    stale: bool,
}

impl Viewing {
    pub(crate) const fn new() -> Self {
        Self {
            holds: Holds::Nothing,
            last: None,
            detail: Coverage::empty(),
            waiting_since: None,
            asked_at: None,
            heard_at: None,
            stale: false,
        }
    }

    pub(crate) fn opened(&mut self, now: Instant) {
        self.last = None;
        self.wait(Holds::Nothing, now);
        self.asked_at = Some(now);
    }

    pub(crate) const fn has_received_frame(&self) -> bool {
        self.last.is_some()
    }

    pub(crate) fn arrived(&mut self, id: u32, kind: FrameKind, now: Instant) -> Arrival {
        self.heard_at = Some(now);
        if self.holds == Holds::Stream && self.last.map(|last| last.wrapping_add(1)) != Some(id) {
            self.wait(Holds::Gap, now);
            self.asked_at = Some(now);
        }
        self.last = Some(id);
        let decodable = match kind {
            FrameKind::Key => true,
            FrameKind::Anchor => self.holds != Holds::Nothing,
            FrameKind::Delta => self.holds == Holds::Stream,
        };
        if decodable {
            return Arrival::Hand;
        }
        let ask = self.asked_at.is_none_or(|at| now >= at + ASK_AGAIN);
        if ask {
            self.asked_at = Some(now);
        }
        Arrival::Drop { ask }
    }

    pub(crate) fn stamped(&mut self, frame: &Frame) {
        self.detail.show(frame.picture.detail.as_ref());
    }

    pub(crate) fn reached(&self, tile: &Update) -> bool {
        self.holds == Holds::Stream && !self.stale && self.detail.reached(tile)
    }

    pub(crate) fn detail(&self, tile: &Update) -> Option<Bytes> {
        self.detail.display(tile)
    }

    pub(crate) const fn taken(&mut self, now: Instant) {
        self.holds = Holds::Stream;
        self.waiting_since = None;
        self.asked_at = None;
        self.heard_at = Some(now);
        self.stale = false;
    }

    pub(crate) const fn unchanged(&mut self, now: Instant) -> bool {
        self.heard_at = Some(now);
        let newest = self.stale && matches!(self.holds, Holds::Stream);
        if newest {
            self.stale = false;
        }
        newest
    }

    pub(crate) fn missed(&mut self, now: Instant) {
        if self.holds == Holds::Stream {
            self.wait(Holds::Gap, now);
            self.asked_at = Some(now);
        }
    }

    pub(crate) fn failed(&mut self, now: Instant) {
        self.wait(Holds::Nothing, now);
        self.asked_at = Some(now);
    }

    pub(crate) fn stale_due(&self) -> Option<Instant> {
        let repair = self.waiting_since.map(|since| since + MOMENT);
        let silence = self.heard_at.map(|at| at + SILENCE);
        [repair, silence]
            .into_iter()
            .flatten()
            .min()
            .filter(|_| !self.stale)
    }

    pub(crate) const fn went_stale(&mut self) {
        self.stale = true;
    }

    fn wait(&mut self, holds: Holds, now: Instant) {
        self.holds = holds;
        self.detail.show(None);
        if self.waiting_since.is_none() {
            self.waiting_since = Some(now);
        }
    }
}

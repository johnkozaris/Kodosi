//! The screen of a session on another computer, and the views here that follow it.

use std::{collections::VecDeque, time::Duration};

use bytes::Bytes;
use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    Error, Result,
    network::CheckpointCut,
    terminal::{
        CellPixels, Checkpoint, ControlFrame, DataFrame, Resize, Subscription, TerminalSize,
        mailbox::Reply,
        subscribers::{DATA_BYTES, DATA_CAPACITY, MAX_RAW_BYTES, Subscribers},
        validation::validate_terminal_checkpoint,
    },
    text::Text,
};

const MOST_WAITING: usize = 32;
const FIRST_SCREEN: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// The last output, for a view that starts from a snapshot of a moment ago.
#[derive(Default)]
struct Recent {
    frames: VecDeque<DataFrame>,
    bytes: usize,
}

impl Recent {
    fn push(&mut self, frame: DataFrame) {
        self.bytes += frame.bytes.len();
        self.frames.push_back(frame);
        while (self.frames.len() > DATA_CAPACITY || self.bytes > DATA_BYTES)
            && let Some(oldest) = self.frames.pop_front()
        {
            self.bytes -= oldest.bytes.len();
        }
    }

    fn reaches(&self, cut: u64) -> bool {
        self.frames
            .front()
            .is_some_and(|frame| frame.sequence <= cut)
    }

    fn since(&self, cut: u64) -> Vec<DataFrame> {
        self.frames
            .iter()
            .filter(|frame| frame.sequence >= cut)
            .cloned()
            .collect()
    }
}

/// A view that waits for its first screen.
struct Waiting {
    reply: Reply<Subscription>,
    until: Instant,
}

pub(super) struct Screen {
    incarnation: Uuid,
    views: Subscribers,
    waiting: Vec<Waiting>,
    /// The output that comes next, once a snapshot said where it goes on.
    next: Option<u64>,
    /// Where the output stopped when the last connection ended.
    stopped: u64,
    recent: Recent,
    size: Option<(TerminalSize, CellPixels)>,
    resized: Option<u64>,
    /// A snapshot that came before the output that leads to it.
    ahead: Option<CheckpointCut>,
    /// The latest snapshot that no view was there for. The next view starts from it.
    kept: Option<CheckpointCut>,
    starts_over: bool,
    asked: Instant,
    awaits_snapshot: bool,
}

impl Screen {
    pub(super) fn new(incarnation: Uuid) -> Self {
        Self {
            incarnation,
            views: Subscribers::default(),
            waiting: Vec::new(),
            next: None,
            stopped: 0,
            recent: Recent::default(),
            size: None,
            resized: None,
            ahead: None,
            kept: None,
            starts_over: false,
            asked: Instant::now(),
            awaits_snapshot: false,
        }
    }

    /// The output has a gap now. The views go on from the next snapshot.
    pub(super) fn start_over(&mut self) {
        if let Some(next) = self.next.take() {
            self.stopped = next;
        }
        self.recent = Recent::default();
        self.resized = None;
        self.ahead = None;
        self.kept = None;
        self.starts_over = true;
    }

    pub(super) fn disconnected(&mut self) {
        self.start_over();
        self.awaits_snapshot = false;
    }

    pub(super) const fn is_there(&self) -> bool {
        self.next.is_some()
    }

    pub(super) fn size(&self) -> Option<TerminalSize> {
        self.size.map(|(size, _)| size)
    }

    /// The views on this device, to ask them. Only the screen changes them.
    pub(super) const fn views(&self) -> &Subscribers {
        &self.views
    }

    /// Lets go of the views that left.
    pub(super) fn forget_left(&mut self) {
        self.views.prune();
    }

    pub(super) fn is_idle(&self) -> bool {
        self.waiting.is_empty() && !self.views.behind()
    }

    pub(super) fn subscribe(&mut self, reply: Reply<Subscription>) {
        let kept = self.kept.take();
        if let Some(kept) = kept.filter(|kept| self.leads_here(kept.next_sequence)) {
            self.welcome(reply, kept.checkpoint, kept.next_sequence);
        } else if self.waiting.len() >= MOST_WAITING {
            drop(reply.send(Err(Error::Busy)));
        } else {
            let until = Instant::now() + FIRST_SCREEN;
            self.waiting.push(Waiting { reply, until });
        }
    }

    /// A view that nobody takes leaves by itself.
    fn welcome(&mut self, reply: Reply<Subscription>, checkpoint: Checkpoint, cut: u64) {
        let view = self.views.subscribe(self.incarnation, checkpoint, cut);
        let view = view.and_then(|view| {
            let missed = self.recent.since(cut);
            let caught_up = self.views.replay(view.connection_id, &missed);
            caught_up.then_some(view).ok_or(Error::Busy)
        });
        drop(reply.send(view));
    }

    /// Whether the output from `cut` until now is known here.
    fn leads_here(&self, cut: u64) -> bool {
        self.next == Some(cut)
            || self.next.is_some_and(|next| cut < next)
                && self.recent.reaches(cut)
                && self.resized.is_none_or(|resized| resized < cut)
    }

    pub(super) fn output(&mut self, sequence: u64, bytes: Bytes) -> Result<()> {
        let expected = self.next.ok_or_else(|| {
            Error::Other("Remote output arrived before a terminal snapshot.".to_owned())
        })?;
        if sequence != expected || bytes.len() > MAX_RAW_BYTES {
            return Err(Error::Other(
                "Remote output is out of order or exceeds its buffer bound.".to_owned(),
            ));
        }
        let next = sequence
            .checked_add(1)
            .ok_or_else(|| Error::Other("Terminal output sequence exhausted.".to_owned()))?;
        let frame = DataFrame { sequence, bytes };
        self.views.data(&frame);
        self.recent.push(frame);
        self.next = Some(next);
        if let Some(cut) = self.ahead.take_if(|cut| cut.next_sequence == next) {
            self.show(cut.checkpoint, next);
        }
        Ok(())
    }

    pub(super) fn snapshot(&mut self, checkpoint: Checkpoint, cut: u64) -> Result<()> {
        validate_terminal_checkpoint(&checkpoint)?;
        self.awaits_snapshot = false;
        if self.next.is_none() {
            self.next = Some(cut);
            if std::mem::take(&mut self.starts_over) {
                self.views.control(&ControlFrame::Snapshot {
                    checkpoint: checkpoint.clone(),
                    next_sequence: cut,
                });
            }
        }
        if self.next.is_some_and(|next| cut <= next) {
            self.show(checkpoint, cut);
        } else if self
            .ahead
            .as_ref()
            .is_none_or(|ahead| ahead.next_sequence <= cut)
        {
            self.ahead = Some(CheckpointCut {
                checkpoint,
                next_sequence: cut,
            });
        }
        Ok(())
    }

    fn show(&mut self, checkpoint: Checkpoint, cut: u64) {
        if self.next == Some(cut) {
            self.fit(checkpoint.size(), checkpoint.cell(), cut);
            self.views.refresh(&checkpoint, cut);
        }
        if !self.leads_here(cut) {
            return;
        }
        for view in std::mem::take(&mut self.waiting) {
            if !view.reply.is_closed() {
                self.welcome(view.reply, checkpoint.clone(), cut);
            }
        }
        if self.views.is_empty() {
            self.kept = Some(CheckpointCut {
                checkpoint,
                next_sequence: cut,
            });
        }
    }

    pub(super) fn resized(&mut self, resize: Resize) -> Result<()> {
        if self.next != Some(resize.at_sequence) {
            return Err(Error::Other(
                "Remote resize arrived out of order.".to_owned(),
            ));
        }
        let size = TerminalSize::new(resize.rows, resize.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        self.fit(size, resize.cell, resize.at_sequence);
        Ok(())
    }

    fn fit(&mut self, size: TerminalSize, cell: CellPixels, at: u64) {
        let before = self.size.replace((size, cell));
        if before.is_some_and(|before| before != (size, cell)) {
            self.views.control(&ControlFrame::Resize(Resize {
                rows: size.rows(),
                cols: size.cols(),
                cell,
                at_sequence: at,
            }));
            self.resized = Some(at);
            self.kept = None;
        }
    }

    /// Whether a view needs a snapshot that nobody asked the other computer for.
    pub(super) fn needs_snapshot(&self) -> bool {
        self.may_ask() && (!self.waiting.is_empty() || self.views.caught_up())
    }

    /// Whether a view that fell behind must read on before a snapshot helps it.
    pub(super) fn reads_on(&self) -> bool {
        self.may_ask() && self.views.reading_behind()
    }

    const fn may_ask(&self) -> bool {
        !self.awaits_snapshot && self.ahead.is_none()
    }

    pub(super) fn may_look_again(&self) -> bool {
        self.asked.elapsed() >= LOOK_AGAIN
    }

    pub(super) fn asked(&mut self) {
        self.asked = Instant::now();
        self.awaits_snapshot = true;
    }

    /// Gives up what took too long.
    pub(super) fn tend(&mut self) {
        self.forget_left();
        let now = Instant::now();
        let late = self
            .waiting
            .extract_if(.., |view| view.reply.is_closed() || now >= view.until);
        for view in late {
            drop(view.reply.send(Err(Error::Other(
                "The host did not send a current terminal snapshot.".to_owned(),
            ))));
        }
        self.awaits_snapshot &= now < self.asked + FIRST_SCREEN;
    }

    pub(super) fn due(&self, connected: bool) -> Option<Instant> {
        let answer = self.awaits_snapshot.then_some(self.asked + FIRST_SCREEN);
        let again = (connected && self.needs_snapshot()).then_some(self.asked + LOOK_AGAIN);
        let views = self.waiting.iter().map(|view| view.until);
        views.chain(answer).chain(again).min()
    }

    /// The connection that would have brought the screen is gone.
    pub(super) fn refuse(&mut self, reason: &Text) {
        for view in self.waiting.drain(..) {
            drop(view.reply.send(Err(Error::Text(reason.clone()))));
        }
    }

    pub(super) fn close(&mut self, reason: &Text, ended_at: Option<u64>) {
        self.refuse(reason);
        let last = ended_at.or(self.next).unwrap_or(self.stopped);
        self.views.close(reason, last);
    }
}

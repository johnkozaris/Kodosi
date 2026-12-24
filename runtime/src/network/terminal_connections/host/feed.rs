//! The screen on its way to a viewer: first the whole of it, then each change in its order. A viewer
//! that falls behind gets the whole screen again instead of the changes that it missed.

use std::{collections::VecDeque, time::Duration};

use bytes::Bytes;
use tokio::time::Instant;

use crate::{
    network::{CheckpointCut, Result, invalid, terminal_connections::wire::Frame, wire},
    terminal::Resize,
};

const KEYFRAME_SPACING: Duration = Duration::from_millis(500);
const EXACT_AFTER_QUIET: Duration = Duration::from_secs(1);

enum Waiting {
    Output { sequence: u64, bytes: Bytes },
    Resize(Resize),
}

/// Whether the viewer has the history too. On a slow link it gets only the visible screen at first.
#[derive(PartialEq, Eq)]
enum Exact {
    Held,
    Owed,
    Due,
}

pub(super) struct Feed {
    /// Dosi's session has a canvas and no terminal.
    terminal: bool,
    /// What is left to send of the whole screen.
    parts: VecDeque<Bytes>,
    /// The changes since then.
    waiting: VecDeque<Waiting>,
    waiting_bytes: usize,
    /// The changes follow what the viewer has. Otherwise it needs the whole screen.
    live: bool,
    exact: Exact,
    next_sequence: u64,
    output_at: Instant,
    keyframe_bytes: usize,
    keyframe_at: Option<Instant>,
}

impl Feed {
    pub(super) fn new(terminal: bool) -> Self {
        Self {
            terminal,
            parts: VecDeque::new(),
            waiting: VecDeque::new(),
            waiting_bytes: 0,
            live: !terminal,
            exact: if terminal { Exact::Owed } else { Exact::Held },
            next_sequence: 0,
            output_at: Instant::now(),
            keyframe_bytes: 0,
            keyframe_at: None,
        }
    }

    pub(super) const fn has_terminal(&self) -> bool {
        self.terminal
    }

    pub(super) const fn is_live(&self) -> bool {
        self.live
    }

    pub(super) const fn next_sequence(&self) -> u64 {
        self.next_sequence
    }

    pub(super) fn sends_whole_screen(&self) -> bool {
        !self.parts.is_empty()
    }

    pub(super) fn has_more(&self) -> bool {
        self.sends_whole_screen() || (self.live && !self.waiting.is_empty())
    }

    /// When the viewer needs the whole screen, if it does. `coming` says that output comes next.
    pub(super) fn snapshot_at(&self, coming: bool) -> Option<Instant> {
        if self.sends_whole_screen() {
            return None;
        }
        let next = self.keyframe_at.map(|at| at + KEYFRAME_SPACING);
        if !self.live {
            return Some(next.unwrap_or_else(Instant::now));
        }
        if self.exact != Exact::Owed || !self.waiting.is_empty() || coming {
            return None;
        }
        let quiet = self.output_at + EXACT_AFTER_QUIET;
        Some(next.map_or(quiet, |next| quiet.max(next)))
    }

    /// Asks for the whole screen now, and says whether the history comes with it.
    pub(super) fn starts_snapshot(&mut self, window: usize) -> bool {
        if std::mem::take(&mut self.live) {
            self.exact = Exact::Due;
        }
        self.keyframe_at = Some(Instant::now());
        self.exact == Exact::Due || (self.keyframe_bytes > 0 && self.keyframe_bytes <= window / 2)
    }

    pub(super) fn restarts(&mut self, cut: &CheckpointCut, full: bool) -> Result<()> {
        self.parts = wire::snapshot_parts(&cut.checkpoint)?.into();
        if full {
            self.keyframe_bytes = self.parts.iter().map(Bytes::len).sum();
        }
        self.next_sequence = cut.next_sequence;
        self.waiting.clear();
        self.waiting_bytes = 0;
        self.live = true;
        self.exact = if full { Exact::Held } else { Exact::Owed };
        Ok(())
    }

    /// The changes do not follow what the viewer has any more.
    pub(super) fn falls_behind(&mut self) {
        if self.terminal {
            self.live = false;
            self.waiting.clear();
            self.waiting_bytes = 0;
        }
    }

    /// The viewer asks for the whole screen again.
    pub(super) fn refresh(&mut self) -> Result<()> {
        if !self.terminal {
            return Err(invalid("This session has no terminal to send again."));
        }
        if self.exact == Exact::Held {
            self.exact = Exact::Owed;
        }
        self.falls_behind();
        Ok(())
    }

    pub(super) fn output(&mut self, sequence: u64, bytes: Bytes, window: usize) {
        if self.follows(sequence, window) {
            self.output_at = Instant::now();
            self.waiting_bytes += bytes.len();
            self.waiting.push_back(Waiting::Output { sequence, bytes });
        }
    }

    pub(super) fn resized(&mut self, resize: Resize, window: usize) {
        if self.follows(resize.at_sequence, window) {
            self.waiting.push_back(Waiting::Resize(resize));
        }
    }

    fn follows(&mut self, sequence: u64, window: usize) -> bool {
        if !self.terminal || !self.live {
            return false;
        }
        let expected = match self.waiting.back() {
            Some(Waiting::Output { sequence, .. }) => sequence + 1,
            Some(Waiting::Resize(resize)) => resize.at_sequence,
            None => self.next_sequence,
        };
        if sequence < expected {
            return false;
        }
        // Resizes affect wrapping even without output. Preserve their order until
        // the queue fills, then restore the screen with a fresh snapshot.
        let queued = self.waiting_bytes + self.waiting.len() * size_of::<Waiting>();
        if sequence != expected || queued >= window {
            self.falls_behind();
            return false;
        }
        true
    }

    pub(super) fn next_frame(&mut self, window: usize) -> Option<Frame> {
        if let Some(part) = self.parts.pop_front() {
            return Some(Frame::Keyframe {
                next_sequence: self.next_sequence,
                more: !self.parts.is_empty(),
                part,
            });
        }
        if !self.live {
            return None;
        }
        Some(match self.waiting.pop_front()? {
            Waiting::Resize(resize) => Frame::Resize(resize),
            Waiting::Output { sequence, bytes } => {
                let limit = wire::OUTPUT_FRAME.min(window);
                let mut size = bytes.len();
                self.waiting_bytes -= bytes.len();
                let mut chunks = vec![bytes];
                while chunks.len() < wire::RAW_BATCH_LIMIT
                    && let Some(Waiting::Output { bytes, .. }) = self.waiting.front()
                    && size + bytes.len() <= limit
                    && let Some(Waiting::Output { bytes, .. }) = self.waiting.pop_front()
                {
                    size += bytes.len();
                    self.waiting_bytes -= bytes.len();
                    chunks.push(bytes);
                }
                self.next_sequence = sequence + chunks.len() as u64;
                Frame::Output {
                    first_sequence: sequence,
                    chunks,
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Feed {
        /// A viewer that has the screen, and gets this of the next whole screen.
        pub(in super::super) fn sending(parts: Vec<Bytes>) -> Self {
            Self {
                live: true,
                parts: parts.into(),
                ..Self::new(true)
            }
        }
    }

    #[test]
    fn a_stalled_viewer_replaces_a_resize_backlog_with_an_ordered_snapshot() {
        let window = 64 * 1024;
        let mut feed = Feed::sending(Vec::new());
        let resize = |at_sequence| Resize {
            rows: 25,
            cols: 80,
            cell: Default::default(),
            at_sequence,
        };
        feed.resized(resize(0), window);
        feed.output(0, Bytes::from_static(b"typing"), window);
        feed.resized(resize(1), window);
        assert!(matches!(
            feed.next_frame(window),
            Some(Frame::Resize(Resize { at_sequence: 0, .. }))
        ));
        assert!(matches!(
            feed.next_frame(window),
            Some(Frame::Output {
                first_sequence: 0,
                ..
            })
        ));
        assert!(matches!(
            feed.next_frame(window),
            Some(Frame::Resize(Resize { at_sequence: 1, .. }))
        ));
        for _ in 0..window / size_of::<Waiting>() + 2 {
            feed.resized(resize(1), window);
        }
        assert!(!feed.has_more());
        assert!(feed.snapshot_at(false).is_some());
    }
}

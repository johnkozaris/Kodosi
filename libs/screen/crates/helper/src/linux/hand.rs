use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, Instant},
};

use stream::viewer::Input;

use crate::{common::Frames, touch};

// The desktop connection can outlive a capture. Queue the original capture with
// each event, without keeping the old encoder alive while the worker is busy.
pub(super) struct Pending {
    pub(super) input: Input,
    /// Where on the desktop the pointer goes.
    pub(super) at: Option<(f64, f64)>,
    capture: Weak<Frames>,
}

impl Pending {
    pub(super) fn new(input: Input, at: Option<(f64, f64)>, frames: &Arc<Frames>) -> Self {
        Self {
            input,
            at,
            capture: Arc::downgrade(frames),
        }
    }

    pub(super) fn current(&self) -> bool {
        self.capture
            .upgrade()
            .is_some_and(|frames| frames.showing())
            && (self.input.releases() || !touch::busy())
    }
}

/// Where the input lands on a desktop that shows its display at `origin`.
pub(super) fn placed(input: &Input, origin: (f64, f64)) -> Option<(f64, f64)> {
    match input {
        Input::Mouse { x, y, .. } => Some((origin.0 + x, origin.1 + y)),
        Input::Key { .. } | Input::Text { .. } => None,
    }
}

const SHOWING: Duration = Duration::from_secs(1);
const NEAR: f64 = 2.0;

#[derive(Default)]
pub(super) struct Hand(Mutex<Seen>);

#[derive(Default)]
struct Seen {
    put: VecDeque<(Instant, (f64, f64))>,
    shown: Option<(f64, f64)>,
}

impl Hand {
    pub(super) fn put(&self, at: (f64, f64)) {
        let now = Instant::now();
        let mut seen = self.lock();
        while seen
            .put
            .front()
            .is_some_and(|(when, _)| now.duration_since(*when) >= SHOWING)
        {
            seen.put.pop_front();
        }
        seen.put.push_back((now, at));
    }

    pub(super) fn shown(&self, at: (f64, f64)) {
        let now = Instant::now();
        let mut seen = self.lock();
        let moved = seen.shown.replace(at).is_some_and(|before| before != at);
        let put = seen
            .put
            .iter()
            .rev()
            .enumerate()
            .any(|(index, (when, put))| {
                (index == 0 || now.duration_since(*when) < SHOWING) && near(*put, at)
            });
        if moved && !put {
            touch::touched();
        }
    }

    pub(super) fn showed(&self, at: (f64, f64)) -> bool {
        self.lock().shown.is_some_and(|shown| near(shown, at))
    }

    pub(super) fn forget_position(&self) {
        let mut seen = self.lock();
        seen.shown = None;
        seen.put.clear();
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn near(one: (f64, f64), other: (f64, f64)) -> bool {
    (one.0 - other.0).abs() <= NEAR && (one.1 - other.1).abs() <= NEAR
}

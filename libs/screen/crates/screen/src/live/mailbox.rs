use std::sync::{Arc, PoisonError};

use bytes::Bytes;
use stream::viewer::{self, Pictures};
use tokio::sync::Notify;

use crate::{
    link::{self, Pointer, Shape},
    wire::{State, Update},
};

pub(crate) struct Mailbox {
    pub(crate) pictures: Arc<Pictures>,
    state: std::sync::Mutex<Waiting>,
    pub(crate) ready: Arc<Notify>,
}

impl Default for Mailbox {
    fn default() -> Self {
        let ready = Arc::default();
        Self {
            pictures: Pictures::waking(&ready),
            state: std::sync::Mutex::default(),
            ready,
        }
    }
}

#[derive(Default)]
struct Waiting {
    update: Option<Update>,
    delivered: link::CursorCache<()>,
    after_motion: bool,
}

impl Waiting {
    fn take(&mut self) -> Option<Update> {
        let update = self.update.take()?;
        self.after_motion = matches!(update, Update::Motion { .. });
        if let Update::State(state) = &update {
            for shape in &state.shapes {
                self.delivered.remember(shape.id, ());
            }
        }
        Some(update)
    }
}

impl Mailbox {
    pub(super) fn put(&self, mut state: State, shape: Option<&Shape>) {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shape) = shape
            && waiting.delivered.get(shape.id).is_none()
        {
            state.shapes.push(shape.clone());
        }
        let state = match waiting.update.take() {
            Some(Update::State(earlier)) => state.after(earlier),
            _ => state,
        };
        waiting.update = Some(Update::State(state));
        drop(waiting);
        self.ready.notify_one();
    }

    pub(super) fn motion(&self, pointer: Option<Pointer>) {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Update::State(state)) = waiting.update.as_mut() {
            state.pointer = pointer;
            if pointer.is_none() {
                state.shapes.clear();
            }
        } else {
            waiting.update = Some(Update::Motion { pointer });
        }
        drop(waiting);
        self.ready.notify_one();
    }

    pub(crate) fn next(&self) -> Option<Bytes> {
        let mut waiting = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // Screen and control changes take priority. Continuous motion shares
        // turns with pictures, leaving only the most recent pointer pending.
        if !matches!(waiting.update, Some(Update::State(_)))
            && (waiting.after_motion || waiting.update.is_none())
            && let Some(picture) = self.pictures.take()
        {
            waiting.after_motion = false;
            return Some(picture);
        }
        let update = waiting.take()?;
        drop(waiting);
        Some(viewer::json(&update))
    }

    #[cfg(test)]
    pub(super) fn take(&self) -> Option<Update> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub(super) fn forget_cursors(&self) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .delivered = link::CursorCache::default();
    }
}

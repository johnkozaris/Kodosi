use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use bytes::Bytes;
use stream::viewer::Pictures;
use tokio::sync::Notify;

use crate::message::{Pointer, State, ToViewer};

pub(super) const SOUND_LIFETIME: Duration = Duration::from_millis(40);

pub(crate) struct Mailbox {
    pub(crate) pictures: Arc<Pictures>,
    pub(super) waiting: Mutex<MailboxContents>,
    pub(super) ready: Arc<Notify>,
}

impl Default for Mailbox {
    fn default() -> Self {
        let ready = Arc::default();
        Self {
            pictures: Pictures::waking(&ready),
            waiting: Mutex::default(),
            ready,
        }
    }
}

#[derive(Default)]
pub(super) struct MailboxContents {
    state: Option<ToViewer>,
    pub(super) sound: VecDeque<(Instant, Bytes)>,
    after_motion: bool,
    after_sound: bool,
}

impl MailboxContents {
    fn take_sound(&mut self) -> Option<Bytes> {
        while let Some((at, message)) = self.sound.pop_front() {
            if at.elapsed() <= SOUND_LIFETIME {
                self.after_sound = true;
                return Some(message);
            }
        }
        None
    }
}

impl Mailbox {
    pub(super) fn silence(&self) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sound
            .clear();
    }

    pub(super) fn listen(&self, message: Bytes, at: Instant) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = &mut waiting.sound;
        if queue.len() == stream::sound::MAX_QUEUED {
            queue.pop_front();
        }
        queue.push_back((at, message));
        drop(waiting);
        self.ready.notify_one();
    }

    pub(super) fn put(&self, mut state: State) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(ToViewer::State(earlier)) = waiting.state.take() {
            if state.copied.is_none() {
                state.copied = earlier.copied;
            }
            for (tab, icon) in earlier.icons {
                state.icons.entry(tab).or_insert(icon);
            }
        }
        waiting.state = Some(ToViewer::State(Box::new(state)));
        drop(waiting);
        self.ready.notify_one();
    }

    pub(super) fn motion(&self, pointer: &Pointer) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let pointers = match waiting
            .state
            .get_or_insert_with(|| ToViewer::Motion { motion: Vec::new() })
        {
            ToViewer::State(state) => &mut state.pointers,
            ToViewer::Motion { motion } => motion,
        };
        if let Some(old) = pointers.iter_mut().find(|old| old.viewer == pointer.viewer) {
            old.clone_from(pointer);
        } else {
            pointers.push(pointer.clone());
        }
        drop(waiting);
        self.ready.notify_one();
    }

    pub(super) fn next(&self) -> Option<Bytes> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(waiting.state, Some(ToViewer::State(_))) {
            if !waiting.after_sound
                && let Some(sound) = waiting.take_sound()
            {
                return Some(sound);
            }
            if (waiting.after_motion || waiting.state.is_none())
                && let Some(frame) = self.pictures.take()
            {
                waiting.after_motion = false;
                waiting.after_sound = false;
                return Some(frame);
            }
        }
        let Some(update) = waiting.state.take() else {
            return waiting.take_sound();
        };
        waiting.after_motion = matches!(update, ToViewer::Motion { .. });
        waiting.after_sound = false;
        drop(waiting);
        Some(update.encode())
    }

    #[cfg(test)]
    pub(super) fn take(&self) -> Option<ToViewer> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .state
            .take()
    }
}

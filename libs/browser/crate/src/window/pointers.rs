//! Where the people of a window point, for the others in it.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use super::{Live, News};
use crate::message::{Motion, Pointer};

const POINTER_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);

/// Whose pointers moved since the others heard of them, and when they hear next.
pub(super) struct Moves {
    moved: HashSet<String>,
    next: Instant,
}

impl Moves {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            moved: HashSet::new(),
            next: now,
        }
    }

    pub(super) fn due(&self) -> Option<Instant> {
        (!self.moved.is_empty()).then_some(self.next)
    }

    /// The others heard it with all else.
    pub(super) fn told(&mut self) {
        self.moved.clear();
    }
}

impl Live {
    pub(super) fn point(&mut self, viewer: &str, x: f64, y: f64) {
        let Some(seat) = self.seats.get(viewer) else {
            return;
        };
        let person = &seat.place.viewer.person;
        let pointer = Pointer {
            viewer: viewer.to_owned(),
            person: person.clone(),
            name: seat.place.viewer.name.clone(),
            x,
            y,
        };
        if self.state.pointers.contains(&pointer) {
            return;
        }
        put(&mut self.state.pointers, &pointer);
        if self
            .seats
            .values()
            .any(|other| other.watching.is_some() && other.place.viewer.person != *person)
        {
            self.motion.moved.insert(viewer.to_owned());
        }
    }

    pub(super) fn forget_pointer(&mut self, viewer: &str) {
        self.state.pointers.retain(|p| p.viewer != viewer);
        self.motion.moved.remove(viewer);
    }

    pub(super) fn publish_motion(&mut self) {
        self.motion.next = Instant::now() + POINTER_INTERVAL;
        for pointer in self
            .state
            .pointers
            .iter()
            .filter(|p| self.motion.moved.contains(&p.viewer))
        {
            for seat in self.seats.values() {
                if seat.watching.is_some() && seat.place.viewer.person != pointer.person {
                    seat.place.mailbox.put(|news| match news {
                        Some(News::State(mut state)) => {
                            put(&mut state.pointers, pointer);
                            News::State(state)
                        }
                        Some(News::Motion(mut moved)) => {
                            put(&mut moved.motion, pointer);
                            News::Motion(moved)
                        }
                        None => News::Motion(Motion {
                            motion: vec![pointer.clone()],
                        }),
                    });
                }
            }
        }
        self.motion.moved.clear();
    }

    /// Another page is in front.
    pub(super) fn forget_pointers(&mut self) {
        self.dirty |= !self.state.pointers.is_empty();
        self.state.pointers.clear();
        self.motion.told();
    }
}

/// Each viewer has one pointer.
fn put(pointers: &mut Vec<Pointer>, pointer: &Pointer) {
    let mut known = pointers.iter_mut();
    match known.find(|known| known.viewer == pointer.viewer) {
        Some(known) => known.clone_from(pointer),
        None => pointers.push(pointer.clone()),
    }
}

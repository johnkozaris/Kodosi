//! What a computer asks about the attention to the sessions that run on it.

use tokio::time::Instant;

use super::{Attention, Kept};
use crate::{
    protocol::{Cue, Presence},
    terminal::Waiting,
};

impl Attention {
    pub(in crate::runtime) fn marked_state(&self, id: &str) -> Option<Waiting> {
        self.kept
            .get(id)
            .filter(|kept| kept.marked())
            .and_then(|kept| kept.wait)
    }

    pub(in crate::runtime) fn seen_elsewhere(&mut self, id: &str) -> bool {
        self.kept.get_mut(id).is_some_and(Kept::end_by_look)
    }

    pub(in crate::runtime) fn away(&self) -> bool {
        !self.person_present()
    }

    pub(in crate::runtime) fn notification_cue(&mut self, now: Instant) -> Option<Cue> {
        let can_be_here = match self.device() {
            Presence::Kodosi => return None,
            Presence::Here => true,
            Presence::Idle => !self.elsewhere.kodosi && !self.elsewhere.here,
            Presence::Away => false,
        };
        Some(self.cue(can_be_here, false, now))
    }
}

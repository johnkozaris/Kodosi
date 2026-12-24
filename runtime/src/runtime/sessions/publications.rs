//! What changes in the server's list of sessions, while the change is on its way.

use std::collections::BTreeSet;

use uuid::Uuid;

#[cfg(feature = "host")]
use crate::runtime::MAX_SESSIONS;

#[cfg(feature = "host")]
const MOST_AT_ONCE: usize = 8;

/// The sessions whose place in the server's list changes right now: those that it is asked to
/// list, those that it has to forget and is asked to forget, and those of which a command changes
/// what it keeps.
#[derive(Default)]
pub(in crate::runtime) struct Publications {
    publishing: BTreeSet<Uuid>,
    retiring: BTreeSet<Uuid>,
    unpublishing: BTreeSet<Uuid>,
    administering: BTreeSet<Uuid>,
}

impl Publications {
    /// A command changes what the server keeps of the session. False while another change of it
    /// is on its way.
    pub(in crate::runtime) fn administer(&mut self, id: Uuid) -> bool {
        let free = !self.administering.contains(&id) && !self.publishing.contains(&id);
        if free {
            self.administering.insert(id);
        }
        free
    }

    pub(in crate::runtime) fn administered(&mut self, id: Uuid) {
        self.administering.remove(&id);
    }

    /// Whether the server is being asked to forget the session.
    pub(in crate::runtime) fn unpublishes(&self, id: Uuid) -> bool {
        self.unpublishing.contains(&id)
    }

    pub(in crate::runtime) fn unpublish(&mut self, id: Uuid) {
        self.unpublishing.insert(id);
    }

    /// The server answered. `forgotten` says whether it forgot the session.
    pub(in crate::runtime) fn unpublished(&mut self, id: Uuid, forgotten: bool) {
        self.unpublishing.remove(&id);
        if forgotten {
            self.retiring.remove(&id);
        }
    }
}

/// What only a computer asks, because only it has sessions for the list.
#[cfg(feature = "host")]
impl Publications {
    /// Whether a command changes what the server keeps of the session.
    pub(in crate::runtime) fn administers(&self, id: Uuid) -> bool {
        self.administering.contains(&id)
    }

    /// Whether the server is being asked to list the session.
    pub(in crate::runtime) fn publishes(&self, id: Uuid) -> bool {
        self.publishing.contains(&id)
    }

    /// Whether what the server lists of the session is about to be old.
    pub(in crate::runtime) fn changes(&self, id: Uuid) -> bool {
        self.administers(id) || self.publishes(id)
    }

    /// How many more sessions the server can be asked to list now. It lists `listed` already.
    pub(in crate::runtime) fn room(&self, listed: usize) -> usize {
        let coming = self.publishing.len();
        let kept = listed + coming + self.retiring.len();
        MOST_AT_ONCE
            .saturating_sub(coming)
            .min(MAX_SESSIONS.saturating_sub(kept))
    }

    pub(in crate::runtime) fn publish(&mut self, id: Uuid) {
        self.publishing.insert(id);
    }

    pub(in crate::runtime) fn published(&mut self, id: Uuid) {
        self.publishing.remove(&id);
    }

    /// The session is gone. The server has to forget it, if it lists it or is being asked to.
    pub(in crate::runtime) fn retire(&mut self, id: Uuid, listed: bool) {
        if listed || self.publishes(id) {
            self.retiring.insert(id);
        }
    }

    /// At most this many sessions that the server has to forget, and is not being asked about.
    pub(in crate::runtime) fn to_retire(&self, most: usize) -> Vec<Uuid> {
        let waiting = self.retiring.iter().filter(|id| !self.unpublishes(**id));
        waiting.take(most).copied().collect()
    }
}

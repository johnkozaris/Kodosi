//! The account of this device, and what changes with it.

use uuid::Uuid;

use super::{dosi, speech};
use crate::runtime::{Publications, Remotes, Runtime, Scope, lists, sessions::unread};
use crate::{
    Error, EventBody, Result,
    network::{SavedSignIn, Waits},
};

impl Runtime {
    pub(in crate::runtime) fn synchronize_account(&mut self) -> Result<()> {
        let identity = self.network.identity();
        let enrolled = identity.as_ref().is_some_and(|identity| identity.enrolled);
        let user = identity.map(|identity| identity.user_id);
        let generation = self.network.generation();
        if user == self.scope.user && generation == self.scope.network_generation {
            if !enrolled {
                self.speech_unapproved();
            }
            return Ok(());
        }
        self.account_leaves_here(user.as_ref());
        self.scope = Scope {
            user,
            network_generation: generation,
            epoch: self.scope.epoch.checked_add(1).ok_or(Error::Stopped)?,
        };
        self.forget_views();
        self.details.forget_account();
        self.dosi_watch = dosi::Watch::default();
        self.dosi_told = dosi::Told::default();
        self.dosi_picked = None;
        self.speech = speech::Speech::default();
        self.wakes.forget_account();
        self.remotes = Remotes::default();
        self.inputs.retain(|_| false);
        self.pipes.reopen(&self.scope);
        self.faces.forget_transitions();
        self.lists = lists::Lists::default();
        self.projects.forget_account();
        self.attention.forget_account();
        self.unread = unread::UnreadMarks::default();
        self.sign_in.account_changed();
        self.forget_approvals();
        self.publications = Publications::default();
        self.account_comes_here();
        self.tell_account();
        self.emit(self.speech.state());
        self.publish_catalog();
        self.publish_power();
        self.dosi_account(true);
        self.resume_asks();
        self.notes_account();
        self.notes_orphan();
        Ok(())
    }

    pub(in crate::runtime) fn approved_account(&self) -> Option<(Uuid, String)> {
        let identity = self.network.identity().filter(|identity| {
            identity.enrolled && self.scope.user.as_ref() == Some(&identity.user_id)
        })?;
        Some((Uuid::parse_str(&identity.user_id).ok()?, identity.device_id))
    }

    pub(in crate::runtime) const fn connection_event(&self) -> EventBody {
        EventBody::Connection {
            online: self.online,
        }
    }

    pub(in crate::runtime) fn publish_connection(&mut self) {
        let restoring = matches!(
            self.network.saved_sign_in(),
            SavedSignIn::Waits(Some(Waits::Offline | Waits::Server))
        );
        let online = !restoring
            && self
                .network
                .link()
                .down_since()
                .is_none_or(|since| since.elapsed() < crate::network::RECONNECT_WAIT);
        if online != self.online {
            self.online = online;
            self.emit(self.connection_event());
            // Each session says whether this device reaches it.
            self.publish_catalog();
            self.publish_power();
            self.notes_account();
        }
    }
}

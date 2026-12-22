//! The account of this device, and what changes with it.

use uuid::Uuid;

use super::{
    Runtime, Scope,
    backend::{Publications, typed},
    dosi, speech, unread,
};
use crate::{
    Error, EventBody, Result,
    protocol::{AuthRequiredReason, AuthRestoringReason},
};

impl Runtime {
    pub(super) fn synchronize_account(&mut self) -> Result<()> {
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
        for id in self.views.keys().copied().collect::<Vec<_>>() {
            self.forget_view(id);
        }
        self.details.watches.clear();
        self.dosi_watch = dosi::Watch::default();
        self.speech = speech::Speech::default();
        self.wakes.forget_account();
        self.remotes.clear();
        self.inputs.retain(|_| false);
        self.reopen_pipes();
        self.starting.clear();
        self.faces.forget_transitions();
        self.lists.clear();
        self.dosi_canvases_told = None;
        self.projects.forget_account();
        self.attention.forget_account();
        self.unread = unread::UnreadMarks::default();
        self.latest_auth = None;
        self.forget_approvals();
        self.publications = Publications::default();
        self.account_comes_here();
        self.emit(self.auth_event());
        self.emit(self.speech.state());
        self.publish_catalog();
        self.publish_power();
        self.dosi_account(true);
        self.notes_account();
        Ok(())
    }

    pub(super) fn approved_account(&self) -> Option<(Uuid, String)> {
        let identity = self.network.identity().filter(|identity| {
            identity.enrolled && self.scope.user.as_ref() == Some(&identity.user_id)
        })?;
        Some((Uuid::parse_str(&identity.user_id).ok()?, identity.device_id))
    }

    pub(super) fn auth_event(&self) -> EventBody {
        if let Some(event) = &self.latest_auth {
            return event.clone();
        }
        let event = match self.network.identity() {
            Some(identity) if self.scope.user.as_ref() == Some(&identity.user_id) => {
                let ready = self
                    .network
                    .ready_event(&identity.user_id, identity.enrolled);
                typed(ready)
            }
            None if !self.initializing => {
                let signed_out = EventBody::AuthRequired {
                    reason: AuthRequiredReason::SignedOut,
                };
                let restoring = self.network.restoring_event();
                restoring.map_or(Some(signed_out), typed)
            }
            _ => None,
        };
        event.unwrap_or(EventBody::AuthFinalizing {})
    }

    pub(super) const fn connection_event(&self) -> EventBody {
        EventBody::Connection {
            online: self.online,
        }
    }

    pub(super) fn publish_connection(&mut self) {
        let restoring = matches!(
            self.latest_auth,
            Some(EventBody::AuthRestoring {
                reason: AuthRestoringReason::Offline | AuthRestoringReason::Unavailable,
                ..
            })
        );
        let online = !restoring
            && self
                .network
                .inner
                .link
                .down_since()
                .is_none_or(|since| since.elapsed() < crate::network::RECONNECT_WAIT);
        if online != self.online {
            self.online = online;
            self.emit(self.connection_event());
            self.publish_power();
            self.notes_account();
        }
    }
}

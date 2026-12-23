//! The account of this device, and what changes with it.

use uuid::Uuid;

use super::{Runtime, Scope, backend::Publications, dosi, lists, speech, unread};
use crate::{
    Error, EventBody, Result,
    protocol::{AuthRequiredReason, AuthRestoringReason},
};

/// What the sign-in is at, as the apps hear it.
pub(super) struct SignIn {
    /// The name that others see, once the account is ready.
    person: Option<String>,
    starting: bool,
    /// A command signs in or out now.
    changing: bool,
    /// What it waits for, until the account is ready or signed out.
    waits: Option<EventBody>,
}

impl SignIn {
    pub(super) const fn starting() -> Self {
        Self {
            person: None,
            starting: true,
            changing: false,
            waits: None,
        }
    }

    pub(super) const fn started(&mut self) {
        self.starting = false;
    }

    #[cfg(test)]
    pub(super) fn of(person: &str) -> Self {
        Self {
            person: Some(person.to_owned()),
            starting: false,
            ..Self::starting()
        }
    }

    pub(super) fn person(&self) -> Option<&str> {
        self.person.as_deref()
    }

    pub(super) fn shown_name(&self) -> String {
        self.person().unwrap_or("Someone").to_owned()
    }

    pub(super) fn begins_change(&mut self) -> Result<()> {
        if std::mem::replace(&mut self.changing, true) {
            return Err(Error::Busy);
        }
        Ok(())
    }

    pub(super) const fn change_ended(&mut self) {
        self.changing = false;
    }

    /// Whether it waited for something until now.
    pub(super) fn waits_no_more(&mut self) -> bool {
        self.waits.take().is_some()
    }

    pub(super) fn hear(&mut self, event: &EventBody) {
        match event {
            EventBody::AuthFinalizing {} | EventBody::AuthRestoring { .. } => {
                self.waits = Some(event.clone());
            }
            EventBody::AuthRequired {
                reason: AuthRequiredReason::AccountBanned,
            } => {
                self.waits = Some(event.clone());
                self.person = None;
            }
            EventBody::AuthRequired { .. } => {
                self.waits = None;
                self.person = None;
            }
            EventBody::AuthReady { display_name, .. } => {
                self.waits = None;
                self.person.clone_from(display_name);
            }
            _ => {}
        }
    }
}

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
        self.forget_views();
        self.details.watches.clear();
        self.dosi_watch = dosi::Watch::default();
        self.speech = speech::Speech::default();
        self.wakes.forget_account();
        self.remotes.clear();
        self.inputs.retain(|_| false);
        self.pipes.reopen(&self.scope);
        self.starting.clear();
        self.faces.forget_transitions();
        self.lists = lists::Lists::default();
        self.projects.forget_account();
        self.attention.forget_account();
        self.unread = unread::UnreadMarks::default();
        self.sign_in.waits_no_more();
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
        if let Some(event) = &self.sign_in.waits {
            return event.clone();
        }
        match self.network.identity() {
            Some(identity) if self.scope.user.as_ref() == Some(&identity.user_id) => {
                self.network.ready_event(&identity)
            }
            None if !self.sign_in.starting => {
                let reason = AuthRequiredReason::SignedOut;
                let restoring = self.network.restoring_event();
                restoring.unwrap_or(EventBody::AuthRequired { reason })
            }
            _ => EventBody::AuthFinalizing {},
        }
    }

    pub(super) const fn connection_event(&self) -> EventBody {
        EventBody::Connection {
            online: self.online,
        }
    }

    pub(super) fn publish_connection(&mut self) {
        let restoring = matches!(
            self.sign_in.waits,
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

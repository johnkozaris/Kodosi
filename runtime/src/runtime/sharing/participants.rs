//! Who takes part in a session, and who may change that.

use uuid::Uuid;

use crate::{
    Command, Error, Result,
    protocol::{SessionEntry, same_participants},
    runtime::Runtime,
};

impl Runtime {
    pub(in crate::runtime) fn membership_checks(&mut self, command: &Command) -> Result<Uuid> {
        let id = self.command_session(command)?;
        match command {
            Command::ShareSession {
                expected_user_ids, ..
            } => {
                if !self.here.hosts(&id) {
                    return Err(Error::Refused(hosted_elsewhere()));
                }
                let session = self.require_owner(id)?;
                if session.project_id.is_some() {
                    return Err(Error::Refused(shared_with_project()));
                }
                if !same_participants(&session.shared_with, expected_user_ids) {
                    return Err(Error::Refused(sharing_changed()));
                }
                self.require_publication(id)?;
            }
            Command::AttachSession {
                expected_project_id,
                expected_user_ids,
                ..
            } => {
                let session = self.require_owner(id)?;
                if session.project_id != *expected_project_id
                    || !same_participants(&session.shared_with, expected_user_ids)
                {
                    return Err(Error::Refused(sharing_changed()));
                }
                self.require_publication(id)?;
            }
            _ => {}
        }
        Ok(id)
    }

    pub(in crate::runtime) fn change_membership(&mut self, command: &Command) -> Result<()> {
        let id = self.membership_checks(command)?;
        match command {
            Command::LeaveSession { .. } if self.owned_terminal(id).is_some() => {
                return Err(Error::Refused(text!("You cannot leave your own session.")));
            }
            Command::HideSession { .. } if self.here.hosts(&id) => {
                return Err(Error::Refused(text!("This session runs on this computer.")));
            }
            Command::HideSession { .. } if self.remotes.is_online(id) => {
                return Err(Error::Text(self.remotes.computer_is(id, true)));
            }
            _ => {}
        }
        self.administer(id, command.clone())
    }

    pub(in crate::runtime) fn require_owner(&self, id: Uuid) -> Result<SessionEntry> {
        self.owned_terminal(id)
            .ok_or_else(|| Error::Refused(text!("Only the owner can change this session.")))
    }
}

pub(crate) fn hosted_elsewhere() -> crate::text::Text {
    text!("Only the computer that hosts this session can change it.")
}

pub(crate) fn shared_with_project() -> crate::text::Text {
    text!(
        "This session is shared with its project. Remove it from the project to share it with friends."
    )
}

pub(crate) fn sharing_changed() -> crate::text::Text {
    text!("The sharing of this session changed. Open sharing again before you save.")
}

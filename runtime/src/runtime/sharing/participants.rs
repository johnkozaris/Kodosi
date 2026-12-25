//! Who takes part in a session, and who may change that.

use uuid::Uuid;

use crate::{
    Command, Error, Result, network,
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
                    return Err(Error::Refused(network::hosted_elsewhere()));
                }
                let session = self.require_owner(id)?;
                if session.project_id.is_some() {
                    return Err(Error::Refused(network::shared_with_project()));
                }
                if !same_participants(&session.shared_with, expected_user_ids) {
                    return Err(Error::Refused(network::sharing_changed()));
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
                    return Err(Error::Refused(network::sharing_changed()));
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
            Command::HideSession { .. } => {
                let remote = self.remotes.get(id).ok_or(Error::NotFound)?;
                if remote.listed.online {
                    return Err(Error::Text(text!(
                        "{computer} is online.",
                        computer = &remote.listed.host_name
                    )));
                }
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

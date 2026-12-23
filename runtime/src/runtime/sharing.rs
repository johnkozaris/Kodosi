//! Who may do what: a request that changes access goes to the owner first.

use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Runtime;
use crate::{
    Command, Error, EventBody, Result, network,
    protocol::{APPROVAL_WAIT, ClientKind, SessionEntry, answer_time},
};

mod approvals;
mod facts;
mod gates;
mod lane;

use approvals::{Approval, MOST_APPROVALS, others_first};
pub(super) use facts::Facts;
pub(super) use facts::read_facts;
#[cfg(test)]
pub(super) use facts::{Friends, Members, Membership, Named, account_of};
pub(super) use gates::Gate;
use lane::Lane;

const MOST_NAME: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    App,
    Command,
    Device,
}

impl From<ClientKind> for Origin {
    fn from(kind: ClientKind) -> Self {
        match kind {
            ClientKind::App => Self::App,
            ClientKind::Command => Self::Command,
        }
    }
}

pub(super) struct Requester {
    pub(super) consumer: Uuid,
    pub(super) lifetime: CancellationToken,
    pub(super) origin: Origin,
}

pub(super) struct Held {
    command: Command,
    computer: Option<String>,
    requester: Requester,
    account: Option<String>,
}

impl Held {
    pub(super) fn new(command: &Command, computer: Option<&str>, requester: Requester) -> Self {
        Self {
            command: command.clone(),
            computer: computer.map(str::to_owned),
            requester,
            account: None,
        }
    }
}

/// The requests that change who has access. One goes on at a time, and the owner may have to allow it.
#[derive(Default)]
pub(super) struct Sharing {
    pub(super) lane: Lane,
    approvals: BTreeMap<Uuid, Approval>,
}

#[cfg(test)]
impl Sharing {
    pub(super) fn asks(&self) -> bool {
        !self.approvals.is_empty()
    }
}

impl Runtime {
    pub(super) fn admit(
        &mut self,
        command: &Command,
        computer: Option<&str>,
        requester: Requester,
    ) -> Result<()> {
        if let Command::AnswerSharing {
            approval_id, allow, ..
        } = command
        {
            return self.answer_sharing(command, approval_id, *allow, requester.origin);
        }
        self.note_sign_in(command, requester.origin);
        if requester.origin == Origin::Device || !guarded(command, requester.origin) {
            return self.carry_out(command, computer, requester, None);
        }
        let held = Held::new(command, computer, requester);
        if !changes_access(command) {
            return self.decide(held);
        }
        self.advance_lane();
        if self.sharing.lane.is_free() {
            return self.run_in_lane(held);
        }
        if self.sharing.lane.is_full() {
            return Err(Error::Refused(others_first()));
        }
        self.tell_waiting(
            command.request_id(),
            command.operation(),
            text!("Waiting for an earlier request to end."),
        );
        self.sharing.lane.queue(held);
        Ok(())
    }

    fn run_in_lane(&mut self, held: Held) -> Result<()> {
        self.sharing.lane.start(held.command.request_id());
        self.decide(held)
    }

    pub(super) fn advance_lane(&mut self) {
        for command in self.sharing.lane.overdue() {
            self.error(&command, &Error::Refused(others_first()));
        }
        while let Some(held) = self.sharing.lane.next() {
            let command = held.command.clone();
            if let Err(error) = self.run_in_lane(held) {
                self.error(&command, &error);
            }
        }
    }

    fn decide(&mut self, held: Held) -> Result<()> {
        if self.scope.user.is_none() {
            return Err(network::Error::SignedOut.into());
        }
        self.precheck(&held)?;
        match self.needs(&held.command, held.requester.origin)? {
            None => self.ask_first(held, &Facts::default()),
            Some(needs) => {
                self.job_capacity()?;
                let network = self.network.clone();
                self.spawn(
                    async move { read_facts(&network, needs).await },
                    move |runtime, facts, current| runtime.checked(held, &facts, current),
                );
                Ok(())
            }
        }
    }

    fn precheck(&mut self, held: &Held) -> Result<()> {
        let elsewhere = self.destination(
            &held.command,
            held.computer.as_deref(),
            held.requester.origin,
        )?;
        match (&held.command, elsewhere) {
            (Command::ShareSession { .. } | Command::AttachSession { .. }, None) => {
                self.membership_checks(&held.command).map(drop)
            }
            (Command::CreateSession { .. }, Some(computer)) => self.computer_online(&computer),
            (Command::CreateSession { .. }, None) => self.may_start(&held.command),
            _ => Ok(()),
        }
    }

    fn computer_online(&self, computer: &str) -> Result<()> {
        if self.wakes.hosts.borrow().asleep(computer) {
            return Err(Error::Text(text!("That computer is not online.")));
        }
        Ok(())
    }

    pub(super) fn checked(&mut self, held: Held, facts: &Facts, current: bool) {
        let command = held.command.clone();
        let outcome = if !current || held.requester.lifetime.is_cancelled() {
            Err(Error::Stale)
        } else if changes_access(&command) && !self.sharing.lane.runs(command.request_id()) {
            Err(Error::Busy)
        } else {
            self.precheck(&held)
                .and_then(|()| self.ask_first(held, facts))
        };
        if let Err(error) = outcome {
            self.error(&command, &error);
        }
    }

    fn ask_first(&mut self, mut held: Held, facts: &Facts) -> Result<()> {
        held.account = facts.account.clone().and_then(std::result::Result::ok);
        match self.gate(&held.command, held.requester.origin, facts)? {
            Gate::Open => self.run_held(held),
            Gate::Ask(question) => self.ask_about(held, &question),
        }
    }

    fn run_held(&mut self, held: Held) -> Result<()> {
        let Held {
            command,
            computer,
            requester,
            account,
        } = held;
        let until = Instant::now() + answer_time(command.operation());
        self.sharing.lane.hold(command.request_id(), until);
        self.carry_out(&command, computer.as_deref(), requester, account)
    }

    fn carry_out(
        &mut self,
        command: &Command,
        computer: Option<&str>,
        requester: Requester,
        account: Option<String>,
    ) -> Result<()> {
        match (
            self.destination(command, computer, requester.origin)?,
            account,
        ) {
            (Some(computer), _) => self.ask_computer(command, computer),
            (None, Some(account)) => self.befriend(command.clone(), account),
            (None, None) => {
                self.apply_for_consumer(command, requester.consumer, requester.lifetime)
            }
        }
    }

    pub(super) fn destination(
        &self,
        command: &Command,
        computer: Option<&str>,
        origin: Origin,
    ) -> Result<Option<String>> {
        if origin == Origin::Device {
            return Ok(None);
        }
        let own = self.network.identity().map(|identity| identity.device_id);
        if let Some(computer) = computer.filter(|computer| own.as_deref() != Some(*computer)) {
            return Ok(Some(computer.to_owned()));
        }
        if !matches!(command, Command::ShareSession { .. }) {
            return Ok(None);
        }
        let id = self.command_session(command)?;
        let Some(remote) = self.remotes.get(&id) else {
            return Ok(None);
        };
        let listed = &remote.listed;
        if !self.owns(listed) {
            return Err(Error::Refused(text!(
                "Only the owner can share this session."
            )));
        }
        if !listed.online {
            return Err(Error::Text(text!(
                "{computer} is offline. Share when it is back.",
                computer = shown(&listed.host_name)
            )));
        }
        Ok(Some(listed.host_device_id.clone()))
    }

    pub(super) fn tell_apps(&mut self, event: &EventBody) {
        for app in self.clients.apps().collect::<Vec<_>>() {
            self.tell(app, event.clone());
        }
    }

    pub(super) fn owned_terminal(&self, id: Uuid) -> Option<Cow<'_, SessionEntry>> {
        self.entry(id).filter(|entry| entry.is_owner)
    }
}

fn guarded(command: &Command, origin: Origin) -> bool {
    changes_access(command)
        || origin == Origin::Command
            && matches!(
                command,
                Command::ApproveDevice { .. }
                    | Command::OfferDevice { .. }
                    | Command::CreateRecoveryKey { .. }
            )
}

const fn changes_access(command: &Command) -> bool {
    matches!(
        command,
        Command::ShareSession { .. }
            | Command::AttachSession { .. }
            | Command::CreateSession {
                project_id: Some(_),
                ..
            }
            | Command::InviteProject { .. }
            | Command::Befriend { .. }
            | Command::AcceptFriend { .. }
            | Command::TrustFriend { .. }
            | Command::VerifyFriend { .. }
    )
}

fn computer_of(terminal: &SessionEntry) -> String {
    let name = terminal.host_name.clone().or_else(super::here::own_name);
    name.as_deref().map_or_default(shown)
}

fn shown(name: &str) -> String {
    crate::terminal::display_text(name, MOST_NAME).unwrap_or_default()
}

//! Who may do what: a request that changes access goes to the owner first.

use std::{
    collections::VecDeque,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use serde_json::Value;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, completion::Completion};
use crate::{
    Command, Error, Result, network,
    protocol::{APPROVAL_WAIT, ClientKind, SessionEntry, answer_time},
};

mod approvals;
mod facts;
mod gates;

pub(super) use approvals::Approval;
use approvals::{MOST_APPROVALS, others_first};
pub(super) use facts::Facts;
use facts::read_facts;
#[cfg(test)]
pub(super) use facts::{Friends, Members, Membership, Named, account_of};
pub(super) use gates::Gate;

const MOST_NAME: usize = 64;
const READING: Duration = Duration::from_mins(5);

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

pub(super) struct Joined {
    pub(super) origin: Origin,
    pub(super) lifetime: CancellationToken,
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

#[derive(Default)]
pub(super) struct Lane {
    running: Option<Running>,
    queued: VecDeque<Queued>,
}

struct Running {
    request: String,
    until: Instant,
    ended: AtomicBool,
}

struct Queued {
    held: Held,
    until: Instant,
}

impl Lane {
    pub(super) fn ended(&self, request: &str) {
        if let Some(running) = self
            .running
            .as_ref()
            .filter(|running| running.request == request)
        {
            running.ended.store(true, Ordering::Release);
        }
    }

    fn due(&self) -> Option<Instant> {
        let running = self.running.as_ref().map(|running| {
            if running.ended.load(Ordering::Acquire) {
                Instant::now()
            } else {
                running.until
            }
        });
        running
            .into_iter()
            .chain(self.queued.iter().map(|queued| queued.until))
            .min()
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
        #[cfg(feature = "host")]
        if matches!(command, Command::Login { .. } | Command::FinishLogin { .. }) {
            self.sign_in_origin = Some(requester.origin);
        }
        if requester.origin == Origin::Device || !guarded(command, requester.origin) {
            return self.carry_out(command, computer, requester, None);
        }
        let held = Held::new(command, computer, requester);
        if !changes_access(command) {
            return self.decide(held);
        }
        self.advance_lane();
        if self.lane.running.is_none() {
            return self.run_in_lane(held);
        }
        if self.lane.queued.len() >= MOST_APPROVALS {
            return Err(Error::Refused(others_first()));
        }
        self.tell_waiting(
            command.request_id(),
            command.operation(),
            &text!("Waiting for an earlier request to end."),
        );
        self.lane.queued.push_back(Queued {
            held,
            until: Instant::now() + APPROVAL_WAIT,
        });
        Ok(())
    }

    fn run_in_lane(&mut self, held: Held) -> Result<()> {
        self.lane.running = Some(Running {
            request: held.command.request_id().to_owned(),
            until: Instant::now() + READING,
            ended: AtomicBool::new(false),
        });
        self.decide(held)
    }

    pub(super) fn advance_lane(&mut self) {
        let now = Instant::now();
        let mut overdue = Vec::new();
        self.lane.queued.retain(|queued| {
            let waits = queued.until > now;
            if !waits && !queued.held.requester.lifetime.is_cancelled() {
                overdue.push(queued.held.command.clone());
            }
            waits
        });
        for command in overdue {
            self.error(&command, &Error::Refused(others_first()));
        }
        if let Some(running) = &self.lane.running {
            let ended = running.ended.load(Ordering::Acquire);
            if !ended && running.until > now {
                return;
            }
            if !ended {
                tracing::warn!(
                    "a request that changes who has access took too long, so the next one goes on"
                );
            }
            self.lane.running = None;
        }
        while self.lane.running.is_none()
            && let Some(Queued { held, .. }) = self.lane.queued.pop_front()
        {
            if held.requester.lifetime.is_cancelled() {
                continue;
            }
            let command = held.command.clone();
            if let Err(error) = self.run_in_lane(held) {
                self.error(&command, &error);
            }
        }
    }

    fn hold_lane(&mut self, request: &str, until: Instant) {
        if let Some(running) = self
            .lane
            .running
            .as_mut()
            .filter(|running| running.request == request)
        {
            running.until = until;
        }
    }

    pub(super) fn lane_due(&self) -> Option<Instant> {
        self.lane.due()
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
                self.spawn(async move {
                    let facts = read_facts(&network, needs).await;
                    Completion::Checked {
                        held: Box::new(held),
                        facts,
                    }
                });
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
            #[cfg(feature = "host")]
            (Command::CreateSession { request_id, .. }, None) => {
                if self.started_by(request_id) {
                    Ok(())
                } else {
                    self.can_start(&held.command).map(drop)
                }
            }
            _ => Ok(()),
        }
    }

    fn computer_online(&self, computer: &str) -> Result<()> {
        self.cached_events
            .get("devices.hosts")
            .and_then(|hosts| hosts["deviceIds"].as_array())
            .is_none_or(|hosts| hosts.iter().any(|host| host.as_str() == Some(computer)))
            .ok_or_else(|| Error::Text(text!("That computer is not online.")))
    }

    pub(super) fn checked(&mut self, held: Held, facts: &Facts, current: bool) {
        let command = held.command.clone();
        let outcome = if !current || held.requester.lifetime.is_cancelled() {
            Err(Error::Stale)
        } else if changes_access(&command)
            && self
                .lane
                .running
                .as_ref()
                .is_none_or(|running| running.request != command.request_id())
        {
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
        self.hold_lane(
            command.request_id(),
            Instant::now() + answer_time(command.operation()),
        );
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
        let Some(entry) = self.remotes.get(&id) else {
            return Ok(None);
        };
        if !entry.is_owner {
            return Err(Error::Refused(text!(
                "Only the owner can share this session."
            )));
        }
        if !self.host_online(id) {
            return Err(entry.host_name.as_deref().map_or_else(
                || self.offline(id),
                |computer| {
                    Error::Text(text!(
                        "{computer} is offline. Share when it is back.",
                        computer = shown(computer)
                    ))
                },
            ));
        }
        entry
            .host_device_id
            .clone()
            .map(Some)
            .ok_or(Error::NotFound)
    }

    pub(super) fn apps(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.consumers
            .iter()
            .filter(|(_, joined)| joined.origin == Origin::App && !joined.lifetime.is_cancelled())
            .map(|(consumer, _)| *consumer)
    }

    pub(super) fn tell_apps(&self, value: &Value) {
        for app in self.apps() {
            self.tell(app, value.clone());
        }
    }

    pub(super) fn owned_terminal(&self, id: Uuid) -> Option<&SessionEntry> {
        #[cfg(feature = "host")]
        if let Some(local) = self.local.get(&id) {
            return Some(&local.entry);
        }
        self.remotes.get(&id).filter(|entry| entry.is_owner)
    }

    fn owned(&self) -> impl Iterator<Item = &SessionEntry> {
        let owned = self.remotes.values().filter(|entry| entry.is_owner);
        #[cfg(feature = "host")]
        let owned = owned.chain(self.local.values().map(|local| &local.entry));
        owned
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
    let name = terminal.host_name.clone();
    #[cfg(feature = "host")]
    let name = name.or_else(|| Some(network::host_label()));
    name.as_deref().map_or_default(shown)
}

fn shown(name: &str) -> String {
    crate::terminal::display_text(name, MOST_NAME).unwrap_or_default()
}

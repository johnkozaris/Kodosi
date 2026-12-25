//! When the host can restart for an update without a loss, and which agents go on after it.

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Here, Runtime, local::Local, target::type_with};
use crate::protocol::{SessionEntry, SessionStatus};
use crate::terminal::{ProgramState, Waiting};
use crate::{Error, EventBody, HostKind, Result};

const READY_WITHIN: Duration = Duration::from_secs(120);
const QUIET_FOR: Duration = Duration::from_secs(120);

/// What the host knows about its own restart: the agents that go on by themselves after an update,
/// and whether it is quiet enough for the next one.
#[derive(Debug, Default)]
pub(super) struct Restart {
    continuing: HashMap<Uuid, (Instant, CancellationToken)>,
    quiet_since: Option<Instant>,
    told: Option<(bool, u32)>,
}

impl Restart {
    pub(super) fn continue_when_ready(&mut self, id: Uuid, token: CancellationToken) {
        self.continuing
            .insert(id, (Instant::now() + READY_WITHIN, token));
    }

    /// The restored agents whose wait is over: those that go on now, and those that only offer it.
    fn ready(
        &mut self,
        locals: &HashMap<Uuid, Local>,
        now: Instant,
    ) -> (Vec<(Uuid, CancellationToken)>, Vec<Uuid>) {
        let (mut going_on, mut offered) = (Vec::new(), Vec::new());
        self.continuing.retain(|id, (until, token)| {
            if token.is_cancelled() {
                return false;
            }
            let Some(local) = locals.get(id) else {
                return false;
            };
            let state = local.record.status.as_ref().map(|status| status.state);
            match next(state, local.takes_messages(), now >= *until) {
                Next::Wait => true,
                Next::GoOn => {
                    going_on.push((*id, token.clone()));
                    false
                }
                Next::Offer => {
                    offered.push(*id);
                    false
                }
                Next::Forget => false,
            }
        });
        (going_on, offered)
    }

    /// Whether a restored agent still waits to go on.
    fn continues(&self) -> bool {
        !self.continuing.is_empty()
    }

    pub(super) fn retell(&mut self) {
        self.quiet_since = None;
        self.told = None;
    }

    /// Whether the host counts how long it has been quiet.
    const fn counts_quiet(&self) -> bool {
        self.quiet_since.is_some()
    }

    /// Something happens on the host, so its quiet starts anew.
    const fn disturb(&mut self) {
        self.quiet_since = None;
    }

    /// Whether the host has been quiet for long enough. `idle` says whether it is quiet now.
    fn quiet(&mut self, idle: bool, now: Instant) -> bool {
        if idle {
            let since = *self.quiet_since.get_or_insert(now);
            now.duration_since(since) >= QUIET_FOR
        } else {
            self.disturb();
            false
        }
    }

    /// How many programs a restart stops, if the apps heard last that the host is quiet.
    const fn told_quiet(&self) -> Option<u32> {
        match self.told {
            Some((true, stops)) => Some(stops),
            _ => None,
        }
    }

    /// Takes what the apps hear now. False if they heard the same before.
    fn tell(&mut self, quiet: bool, stopping: u32) -> bool {
        let news = self.told != Some((quiet, stopping));
        self.told = Some((quiet, stopping));
        news
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Wait,
    GoOn,
    Offer,
    Forget,
}

fn next(state: Option<ProgramState>, takes_messages: bool, late: bool) -> Next {
    match state {
        Some(ProgramState::Error) => Next::Forget,
        Some(ProgramState::Idle | ProgramState::Done) if takes_messages && !late => Next::GoOn,
        Some(ProgramState::Working) if late => Next::Forget,
        _ if late => Next::Offer,
        _ => Next::Wait,
    }
}

fn stops(prompt: bool, program: Option<&str>) -> bool {
    !prompt && !program.is_some_and(crate::agents::is_agent_name)
}

pub(super) fn busy(entry: &SessionEntry) -> bool {
    entry.working
        || entry.helpers > 0
        || entry.waiting == Some(Waiting::Blocked)
        || entry
            .canvas
            .as_ref()
            .is_some_and(|c| c.desktop_revision.is_some())
}

fn joined(entry: &SessionEntry, me: Option<&str>) -> bool {
    entry
        .connected_users
        .iter()
        .any(|user| Some(user.as_str()) != me)
}

fn cost<'a>(entries: impl IntoIterator<Item = &'a SessionEntry>, me: Option<&str>) -> (u32, bool) {
    entries
        .into_iter()
        .fold((0u32, false), |(stopping, used), entry| {
            (
                stopping.saturating_add(u32::from(stops(entry.prompt, entry.program.as_deref()))),
                used || busy(entry) || joined(entry, me),
            )
        })
}

impl Here {
    pub(super) fn offer_continue(&self, id: Uuid) {
        if let Some(local) = self.local.get(&id)
            && local.terminal.offer_continue().is_err()
        {
            tracing::debug!("a terminal closed before it offered to go on");
        }
    }
}

impl Runtime {
    pub(super) fn continue_restored(&mut self) {
        let (going_on, offered) = self.here.restart.ready(&self.here.local, Instant::now());
        for id in offered {
            self.here.offer_continue(id);
        }
        for (id, token) in going_on {
            let terminal = self.here.local[&id].terminal.clone();
            let input = token.clone();
            let delivery = type_with(
                crate::runtime::sessions::acts::GO_ON.to_owned(),
                true,
                move |text, delivery| terminal.resume_input(text.into(), input.clone(), delivery),
            );
            self.spawn_for_person(delivery, move |runtime, result| {
                if let Err(error) = result
                    && !token.is_cancelled()
                {
                    tracing::debug!(%error, "an agent waits for someone to let it go on");
                    runtime.here.offer_continue(id);
                }
            });
        }
    }

    pub(in crate::runtime) fn postpone_restart(&mut self) {
        self.here.restart.disturb();
        if let Some(stops) = self.here.restart.told_quiet() {
            self.publish_restart(false, stops);
        }
    }

    pub(super) fn sessions_changed_for_restart(&mut self) {
        if self.here.restart.counts_quiet() {
            let (stops, used) = self.restart_cost();
            if stops > 0 || used {
                self.here.restart.disturb();
                self.publish_restart(false, stops);
            }
        }
    }

    fn restart_cost(&self) -> (u32, bool) {
        let stays = |entry: &SessionEntry| entry.status == SessionStatus::Running;
        let entries = self.local_entries().filter(stays).collect::<Vec<_>>();
        cost(&entries, self.scope.user.as_deref())
    }

    pub(super) fn allow_host_stop(&mut self, force: bool, update: bool) -> Result<()> {
        if self.here.config.host == HostKind::Foreground {
            return Err(Error::HostBusy(text!(
                "You started this host with `kodosi host`. Stop it from its terminal."
            )));
        }
        if force {
            return Ok(());
        }
        if update {
            // The desktop saw an earlier snapshot. Check again at the stop decision,
            // while its presence and session subscriptions are still connected.
            return self.tell_restart().then_some(()).ok_or(Error::Busy);
        }
        if !self.here.local.is_empty() {
            return Err(Error::HostBusy(text!(
                "Sessions that still run on this host: {count}. Close them first.",
                count = self.here.local.len()
            )));
        }
        if self.host_busy() {
            return Err(Error::Busy);
        }
        Ok(())
    }

    fn host_busy(&self) -> bool {
        !self.here.creating.is_empty()
            || self.here.restart.continues()
            || self.here.services.screen.keeps_a_desktop()
            || self.here.services.desktop.busy()
            || self.dosi.works()
            || self.here.records()
            || self.here.power.installing()
    }

    pub(super) fn tell_restart(&mut self) -> bool {
        let (stopping, used) = self.restart_cost();
        // A host that somebody started in a terminal ends there.
        let idle = self.here.config.host == HostKind::Background
            && stopping == 0
            && !used
            && !self.host_busy()
            && self.attention.away();
        let quiet = self.here.restart.quiet(idle, Instant::now());
        let ready = quiet && self.here.restore.ready_for_update();
        self.publish_restart(ready, stopping);
        ready
    }

    fn publish_restart(&mut self, quiet: bool, stopping: u32) {
        if !self.here.restart.tell(quiet, stopping) {
            return;
        }
        let event = EventBody::SystemRestart {
            quiet,
            stops: stopping,
        };
        self.lists.keep(event.clone());
        self.emit(event);
    }
}

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::Duration;

use serde_json::json;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, messages, target::type_with};
use crate::protocol::SessionEntry;
use crate::terminal::{ProgramState, Waiting};
use crate::{Error, HostKind, Result};

const READY_WITHIN: Duration = Duration::from_secs(120);
const QUIET_FOR: Duration = Duration::from_secs(120);

#[derive(Debug, Default)]
pub(in crate::runtime) struct Restart {
    continuing: HashMap<Uuid, (Instant, CancellationToken)>,
    quiet_since: Option<Instant>,
    told: Option<(bool, u32)>,
}

impl Restart {
    pub(super) fn continue_when_ready(&mut self, id: Uuid, token: CancellationToken) {
        self.continuing
            .insert(id, (Instant::now() + READY_WITHIN, token));
    }

    pub(super) fn retell(&mut self) {
        self.quiet_since = None;
        self.told = None;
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
    super::entry::works(entry)
        || entry.helpers > 0
        || super::entry::waits(entry) == Some(Waiting::Blocked)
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

impl Runtime {
    pub(super) fn continue_restored(&mut self) {
        let now = Instant::now();
        let (mut going_on, mut offered) = (Vec::new(), Vec::new());
        let locals = &self.here.local;
        self.here.restart.continuing.retain(|id, (until, token)| {
            if token.is_cancelled() {
                return false;
            }
            let Some(local) = locals.get(id) else {
                return false;
            };
            let status = local.entry.program_status.as_ref();
            let takes = messages::takes_messages(local.entry.program.as_deref(), status);
            match next(status.map(|status| status.state), takes, now >= *until) {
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
        for id in offered {
            self.offer_continue(id);
        }
        for (id, token) in going_on {
            let terminal = self.here.local[&id].terminal.clone();
            let input = token.clone();
            let delivery = type_with(
                crate::runtime::commands::GO_ON.to_owned(),
                true,
                move |text, delivery| terminal.resume_input(text.into(), input.clone(), delivery),
            );
            self.spawn_for_person(delivery, move |runtime, result| {
                if let Err(error) = result
                    && !token.is_cancelled()
                {
                    tracing::debug!(%error, "an agent waits for someone to let it go on");
                    runtime.offer_continue(id);
                }
            });
        }
    }

    pub(super) fn offer_continue(&self, id: Uuid) {
        if let Some(local) = self.here.local.get(&id)
            && local.terminal.offer_continue().is_err()
        {
            tracing::debug!("a terminal closed before it offered to go on");
        }
    }

    pub(in crate::runtime) fn postpone_restart(&mut self) {
        self.here.restart.quiet_since = None;
        if let Some((true, stops)) = self.here.restart.told {
            self.publish_restart(false, stops);
        }
    }

    pub(super) fn sessions_changed_for_restart(&mut self) {
        if self.here.restart.quiet_since.is_some() {
            let (stops, used) = self.restart_cost();
            if stops > 0 || used {
                self.here.restart.quiet_since = None;
                self.publish_restart(false, stops);
            }
        }
    }

    fn restart_cost(&self) -> (u32, bool) {
        cost(
            self.here
                .local
                .values()
                .filter(|local| local.comes_back())
                .map(|local| &local.entry),
            self.scope.user.as_deref(),
        )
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
            || !self.here.restart.continuing.is_empty()
            || self.here.services.screen.keeps_a_desktop()
            || self.here.services.desktop.busy()
            || self.dosi.works()
            || self.here.meeting.is_some()
            || self.here.power.installing()
    }

    pub(super) fn tell_restart(&mut self) -> bool {
        let now = Instant::now();
        let (stopping, used) = self.restart_cost();
        let quiet = if stopping == 0 && !used && !self.host_busy() && self.attention.away() {
            let since = *self.here.restart.quiet_since.get_or_insert(now);
            now.duration_since(since) >= QUIET_FOR
        } else {
            self.here.restart.quiet_since = None;
            false
        };
        let ready = quiet && self.here.restore.ready_for_update();
        self.publish_restart(ready, stopping);
        ready
    }

    fn publish_restart(&mut self, quiet: bool, stopping: u32) {
        if self.here.restart.told == Some((quiet, stopping)) {
            return;
        }
        self.here.restart.told = Some((quiet, stopping));
        let event = json!({"type":"system.restart", "quiet":quiet, "stops":stopping});
        self.cached_events
            .insert("system.restart".to_owned(), event.clone());
        self.emit(event);
    }
}

#[cfg(test)]
#[path = "restart_tests.rs"]
mod tests;

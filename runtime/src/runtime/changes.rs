use std::{
    collections::{HashMap, VecDeque},
    time::Duration,
};

use tokio::time::Instant;
use uuid::Uuid;

use super::{Runtime, completion::Completion, target::TerminalTarget};
use crate::{
    Error, Result,
    agents::AgentSettings,
    terminal::{ProgramState, ProgramStatus},
};

pub(super) const SPACING: Duration = Duration::from_millis(1500);

#[derive(Debug, Default)]
pub(super) struct AgentChanges {
    waiting: HashMap<Uuid, VecDeque<(String, AgentSettings)>>,
    typing: HashMap<Uuid, AgentSettings>,
    typed: HashMap<Uuid, Instant>,
}

impl AgentChanges {
    pub(super) fn add(&mut self, id: Uuid, lines: Vec<(String, AgentSettings)>) {
        let waiting = self.waiting.entry(id).or_default();
        for (line, part) in lines {
            waiting.retain(|(_, earlier)| {
                let replaced =
                    overlaps(earlier, &part) || (part.model.is_some() && earlier.context.is_some());
                !replaced
            });
            let efforts = if part.model.is_some() {
                let (efforts, rest): (VecDeque<_>, VecDeque<_>) = waiting
                    .drain(..)
                    .partition(|(_, earlier)| earlier.effort.is_some() && earlier.model.is_none());
                *waiting = rest;
                efforts
            } else {
                VecDeque::new()
            };
            waiting.push_back((line, part));
            waiting.extend(efforts);
        }
    }

    pub(super) fn forget(&mut self, id: Uuid) {
        self.waiting.remove(&id);
        self.typing.remove(&id);
        self.typed.remove(&id);
    }

    pub(super) fn pending(&self, id: Uuid) -> Option<AgentSettings> {
        let parts = self.typing.get(&id).into_iter().chain(
            self.waiting
                .get(&id)
                .into_iter()
                .flatten()
                .map(|(_, part)| part),
        );
        let change = parts.fold(AgentSettings::default(), |change, part| AgentSettings {
            model: part.model.clone().or(change.model),
            effort: part.effort.clone().or(change.effort),
            context: part.context.clone().or(change.context),
            permissions: part.permissions.or(change.permissions),
            output: part.output.or(change.output),
            fast: part.fast.or(change.fast),
        });
        (!change.is_empty()).then_some(change)
    }

    pub(super) fn due(&self, now: Instant) -> Vec<Uuid> {
        self.waiting
            .iter()
            .filter(|(id, lines)| {
                !lines.is_empty()
                    && !self.typing.contains_key(*id)
                    && self
                        .typed
                        .get(*id)
                        .is_none_or(|at| now.duration_since(*at) >= SPACING)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub(super) fn take(&mut self, id: Uuid) -> Option<(String, AgentSettings)> {
        let next = self.waiting.get_mut(&id)?.pop_front();
        if let Some((_, part)) = &next {
            self.typing.insert(id, part.clone());
        }
        next
    }

    pub(super) fn typed(
        &mut self,
        id: Uuid,
        line: (String, AgentSettings),
        done: bool,
        now: Instant,
    ) {
        if self.typing.remove(&id).is_none() {
            return;
        }
        self.typed.insert(id, now);
        if done {
            if self.waiting.get(&id).is_some_and(VecDeque::is_empty) {
                self.waiting.remove(&id);
            }
        } else if let Some(waiting) = self.waiting.get_mut(&id) {
            if !waiting.iter().any(|(_, later)| overlaps(later, &line.1)) {
                waiting.push_front(line);
            }
        } else {
            self.waiting.insert(id, VecDeque::from([line]));
        }
    }
}

pub(super) fn takes_commands(program: Option<&str>, status: Option<&ProgramStatus>) -> bool {
    program.is_some_and(crate::agents::is_agent_name)
        && status.is_some_and(|status| {
            matches!(
                status.state,
                ProgramState::Idle | ProgramState::Done | ProgramState::Error
            )
        })
}

fn overlaps(earlier: &AgentSettings, later: &AgentSettings) -> bool {
    (earlier.model.is_some() && later.model.is_some())
        || (earlier.effort.is_some() && later.effort.is_some())
        || (earlier.context.is_some() && later.context.is_some())
        || (earlier.permissions.is_some() && later.permissions.is_some())
        || (earlier.output.is_some() && later.output.is_some())
        || (earlier.fast.is_some() && later.fast.is_some())
}

impl Runtime {
    pub(super) fn change_agent_here(
        &mut self,
        id: Uuid,
        change: &crate::agents::AgentSettings,
    ) -> Result<()> {
        let entry = &self.local.get(&id).ok_or(Error::NotFound)?.entry;
        let agent = entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        let lines = agent
            .live_lines(
                change,
                entry.face,
                entry
                    .program_settings
                    .as_ref()
                    .and_then(|settings| settings.permissions),
            )
            .map_err(Error::Invalid)?;
        self.agent_changes.add(id, lines);
        self.show_pending(id);
        self.type_agent_changes();
        Ok(())
    }

    pub(super) fn rename_here(&mut self, id: Uuid, name: &str) {
        let Some(local) = self
            .local
            .get_mut(&id)
            .filter(|local| local.entry.name != name)
        else {
            return;
        };
        name.clone_into(&mut local.entry.name);
        let Some(line) = local
            .entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
            .and_then(|agent| agent.rename_line(name))
        else {
            return;
        };
        self.agent_changes
            .add(id, vec![(line, crate::agents::AgentSettings::default())]);
        self.type_agent_changes();
    }

    fn show_pending(&mut self, id: Uuid) {
        let pending = self.agent_changes.pending(id);
        if let Some(local) = self.local.get_mut(&id)
            && local.entry.program_pending != pending
        {
            local.entry.program_pending.clone_from(&pending);
            drop(local.terminal.set_pending(pending));
            self.publish_catalog();
        }
    }

    pub(super) fn type_agent_changes(&mut self) {
        let now = tokio::time::Instant::now();
        for id in self.agent_changes.due(now) {
            let Some(local) = self.local.get(&id).filter(|local| {
                local.comes_back()
                    && takes_commands(
                        local.entry.program.as_deref(),
                        local.entry.program_status.as_ref(),
                    )
            }) else {
                continue;
            };
            let agent = local
                .entry
                .program
                .as_deref()
                .and_then(crate::agents::Agent::named);
            let questions = agent.map_or(&[][..], crate::agents::Agent::screen_questions);
            let session = local.terminal.clone();
            let terminal = TerminalTarget::Local(local.terminal.clone());
            let Some(line) = self.agent_changes.take(id) else {
                continue;
            };
            let typed = agent.is_none_or(|agent| agent.types(&line.1));
            self.spawn(async move {
                let result = async {
                    if session.chat.change(line.0.clone()).await {
                        return Ok(());
                    }
                    if !typed
                        || (!questions.is_empty()
                            && crate::agents::asks(questions, &session.read(false).await?))
                    {
                        return Err(Error::Busy);
                    }
                    terminal.type_line(line.0.clone(), true).await
                }
                .await;
                Completion::AgentTyped { id, line, result }
            });
        }
    }

    pub(super) fn agent_typed(
        &mut self,
        id: Uuid,
        line: (String, crate::agents::AgentSettings),
        result: Result<()>,
        current: bool,
    ) {
        let done = match &result {
            Ok(())
            | Err(
                Error::EnterHeld
                | Error::Input {
                    unconfirmed: true, ..
                },
            ) => true,
            Err(error) => {
                tracing::debug!(%id, error = %error.text(), "a change of the agent waits");
                false
            }
        };
        let part = line.1.clone();
        self.agent_changes
            .typed(id, line, done, tokio::time::Instant::now());
        if !current {
            return;
        }
        self.show_pending(id);
        if result.is_ok()
            && let Some(local) = self.local.get_mut(&id)
        {
            local.changed = local.changed.changed(&part);
            local.conversation.choices_changed();
            let settings = local
                .entry
                .program_settings
                .clone()
                .unwrap_or_default()
                .changed(&part);
            local.entry.program_settings = Some(settings.clone());
            drop(local.terminal.set_settings(None, settings));
            self.publish_catalog();
        }
        self.spawn(async {
            tokio::time::sleep(SPACING).await;
            Completion::AgentChangeDue
        });
    }
}

//! New settings for an agent that runs, until it takes them.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    Runtime,
    target::{Target, type_line},
};
use crate::{
    Error, Result,
    agents::{Agent, AgentSettings},
    chat::Change,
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
            waiting.retain(|(_, earlier)| !replaces(&part, earlier));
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
            if !waiting.iter().any(|(_, later)| replaces(later, &line.1)) {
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

/// Whether a later change makes an earlier one needless. Another model comes with its window, and what
/// is chosen after a model goes in after it.
fn replaces(later: &AgentSettings, earlier: &AgentSettings) -> bool {
    match (&later.model, &earlier.model) {
        (Some(_), _) => earlier.context.is_some() || overlaps(earlier, later),
        (None, Some(_)) => false,
        (None, None) => overlaps(earlier, later),
    }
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
        let local = self.here.local.get(&id).ok_or(Error::NotFound)?;
        let agent = local
            .agent()
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        let (face, settings) = (local.record.face, local.record.settings.as_ref());
        let permissions = settings.and_then(|settings| settings.permissions);
        let mut change = change.clone();
        if let (Some(model), None) = (&change.model, &change.context)
            && agent.live_in(face, permissions).context
        {
            // Who picks another model did not ask for a smaller window.
            let waits = self.here.agent_changes.pending(id);
            let window = waits
                .and_then(|waits| waits.context)
                .or_else(|| settings.and_then(|settings| settings.context.clone()));
            change.context =
                window.filter(|window| self.here.launcher.has_window(agent, model, window));
        }
        let lines = agent
            .live_lines(&change, face, permissions)
            .map_err(Error::Invalid)?;
        self.here.agent_changes.add(id, lines);
        self.show_pending(id);
        self.type_agent_changes();
        Ok(())
    }

    pub(super) fn rename_here(&mut self, id: Uuid, name: &str) {
        let local = self.here.local.get_mut(&id);
        let Some(local) = local.filter(|local| local.name != name) else {
            return;
        };
        name.clone_into(&mut local.name);
        let Some(line) = local.agent().and_then(|agent| agent.rename_line(name)) else {
            return;
        };
        self.here
            .agent_changes
            .add(id, vec![(line, crate::agents::AgentSettings::default())]);
        self.type_agent_changes();
    }

    fn show_pending(&mut self, id: Uuid) {
        let pending = self.here.agent_changes.pending(id).map(Box::new);
        if let Some(local) = self.here.local.get(&id) {
            local.describe(|record| record.pending = pending);
            self.hear_terminal(id);
        }
    }

    pub(super) fn type_agent_changes(&mut self) {
        let now = tokio::time::Instant::now();
        for id in self.here.agent_changes.due(now) {
            let local = self.here.local.get(&id);
            let Some(local) = local.filter(|local| local.comes_back()) else {
                continue;
            };
            let (agent, chat) = (local.agent(), local.terminal.chat.clone());
            let rests = takes_commands(
                local.record.program.as_deref(),
                local.record.status.as_ref(),
            );
            let linked = chat.linked().borrow().is_some();
            if !rests && !(linked && agent.is_some_and(|agent| agent.known().changes_any_time)) {
                continue;
            }
            let terminal: Target = Arc::new(local.terminal.clone());
            let Some(line) = self.here.agent_changes.take(id) else {
                continue;
            };
            // Copilot's terminal asks before a compaction, hidden behind the chat. Its link asks in both. The
            // line waits while the link reads the history again.
            let waits = linked && agent == Some(Agent::Copilot) && line.1.model.is_some();
            let typed = rests && !waits && agent.is_none_or(|agent| agent.types(&line.1));
            let words = line.0.clone();
            let typing = async move {
                if let Some(change) = chat.change(words.clone()).await {
                    return Ok(change);
                }
                if !typed {
                    return Err(Error::Busy);
                }
                type_line(&terminal, words, true).await?;
                Ok(Change::Went)
            };
            self.spawn(typing, move |runtime, result, current| {
                runtime.agent_typed(id, line, result, current);
            });
        }
    }

    fn agent_typed(
        &mut self,
        id: Uuid,
        line: (String, crate::agents::AgentSettings),
        result: Result<Change>,
        current: bool,
    ) {
        let done = match &result {
            Ok(_)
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
        self.here
            .agent_changes
            .typed(id, line, done, tokio::time::Instant::now());
        if !current {
            return;
        }
        if let Ok(change @ (Change::Went | Change::Done)) = result
            && let Some(local) = self.here.local.get_mut(&id)
        {
            // The chat of an agent that says it is done knows more, such as the effort of the model.
            let agent = local.agent().filter(|_| change == Change::Done);
            let now = |settings: &AgentSettings| {
                let settings = settings.changed(&part);
                match agent {
                    Some(agent) => local.ran(agent, settings),
                    None => settings,
                }
            };
            let changed = now(&local.program.changed);
            local.describe(|record| {
                let settings = record.settings.get_or_insert_default();
                **settings = now(settings);
            });
            local.program.changed = changed;
            local.conversation.choices_changed();
        }
        self.show_pending(id);
        self.spawn_for_person(tokio::time::sleep(SPACING), |runtime, ()| {
            runtime.type_agent_changes();
        });
    }
}

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use serde_json::Value;
use uuid::Uuid;

use super::{
    Runtime,
    target::{Target, type_line},
};
use crate::{
    Command, Error, Result,
    chat::relay::{self, Mention},
    protocol::SessionEntry,
    terminal::{ProgramState, ProgramStatus},
};

const MOST_WAITING: usize = 20;
const MOST_UNCHECKED: usize = 64;
pub(super) const CHECK_PATIENCE: std::time::Duration = std::time::Duration::from_mins(10);
const SPACING: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unchecked {
    pub terminal: Uuid,
    pub mention: Mention,
    pub since: tokio::time::Instant,
}

pub(super) type Author = (Uuid, String);
pub(super) type Answers = HashMap<Author, Option<bool>>;

#[derive(Default)]
pub(in crate::runtime) struct Mentions {
    seen: HashMap<Uuid, u64>,
    pub(super) waiting: HashMap<Uuid, Vec<Mention>>,
    told: HashMap<Uuid, tokio::time::Instant>,
    telling: HashMap<Uuid, Vec<Mention>>,
    checking: HashMap<Uuid, Vec<Unchecked>>,
    pub(super) unchecked: Vec<Unchecked>,
}

impl Mentions {
    /// Apply removals to both waiting messages and author checks already in flight.
    /// The latest position never moves backwards when a page is cleared or reordered.
    pub(super) fn observe<'a>(&mut self, project: Uuid, content: &'a Value) -> Vec<&'a Value> {
        let messages = content["messages"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let cleared = content["clearedPosition"].as_u64().unwrap_or_default();
        let deleted: HashSet<_> = messages
            .iter()
            .chain(content["replacements"].as_array().into_iter().flatten())
            .filter(|message| message["deleted"] == true)
            .filter_map(|message| message["position"].as_u64())
            .collect();
        if cleared > 0 || !deleted.is_empty() {
            self.retain(|_, mention| {
                mention.project_id != project
                    || (mention.position > cleared && !deleted.contains(&mention.position))
            });
        }
        let previous = self.seen.get(&project).copied();
        let mut latest = previous.unwrap_or_default().max(cleared);
        let mut fresh = Vec::new();
        for message in messages {
            let Some(position) = message["position"].as_u64() else {
                continue;
            };
            latest = latest.max(position);
            if previous.is_some_and(|seen| position > seen)
                && position > cleared
                && !deleted.contains(&position)
                && message["text"]
                    .as_str()
                    .is_some_and(|text| text.contains('@'))
            {
                fresh.push(message);
            }
        }
        self.seen.insert(project, latest);
        fresh
    }

    fn keep(&mut self, terminal: Uuid, mention: Mention) {
        let waiting = self.waiting.entry(terminal).or_default();
        if waiting
            .iter()
            .any(|kept| kept.position == mention.position && kept.project_id == mention.project_id)
        {
            return;
        }
        waiting.push(mention);
        let extra = waiting.len().saturating_sub(MOST_WAITING);
        waiting.drain(..extra);
    }

    fn retain(&mut self, mut keep: impl FnMut(Uuid, &Mention) -> bool) {
        for (&id, mentions) in self.waiting.iter_mut().chain(&mut self.telling) {
            mentions.retain(|mention| keep(id, mention));
        }
        self.waiting.retain(|_, waiting| !waiting.is_empty());
        for checks in self.checking.values_mut().chain([&mut self.unchecked]) {
            checks.retain(|check| keep(check.terminal, &check.mention));
        }
    }

    pub(super) fn wait_for_check(&mut self, unchecked: Unchecked) {
        self.unchecked.push(unchecked);
        let extra = self.unchecked.len().saturating_sub(MOST_UNCHECKED);
        self.unchecked.drain(..extra);
    }

    pub(super) fn start_check(
        &mut self,
        now: tokio::time::Instant,
    ) -> Option<(Uuid, BTreeSet<Author>)> {
        let mut checks = std::mem::take(&mut self.unchecked);
        checks.retain(|waiting| now.duration_since(waiting.since) < CHECK_PATIENCE);
        if checks.is_empty() {
            return None;
        }
        let authors = checks
            .iter()
            .map(|check| (check.mention.project_id, check.mention.author.clone()))
            .collect();
        let id = Uuid::now_v7();
        self.checking.insert(id, checks);
        Some((id, authors))
    }

    #[cfg(test)]
    pub(super) fn running_check(&self) -> Option<Uuid> {
        self.checking.keys().next().copied()
    }

    pub(super) fn checked(&mut self, id: Uuid, answers: &Answers) {
        let Some(checks) = self.checking.remove(&id) else {
            return;
        };
        for check in checks {
            match answers.get(&(check.mention.project_id, check.mention.author.clone())) {
                Some(Some(true)) => self.keep(check.terminal, check.mention),
                Some(Some(false)) => {}
                Some(None) | None => self.wait_for_check(check),
            }
        }
    }

    pub(super) fn retain_projects(&mut self, present: &BTreeSet<String>) {
        self.seen.retain(|id, _| present.contains(&id.to_string()));
        self.retain(|_, mention| present.contains(&mention.project_id.to_string()));
    }

    pub(super) fn forget(&mut self, terminal: Uuid) {
        self.retain(|id, _| id != terminal);
        self.told.remove(&terminal);
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

pub(super) fn takes_messages(program: Option<&str>, status: Option<&ProgramStatus>) -> bool {
    program.is_some_and(crate::agents::is_agent_name)
        && status.is_some_and(|status| status.state != ProgramState::Blocked)
}

fn can_mention(entry: &SessionEntry, owner: Option<&str>, author: &str) -> bool {
    Some(author) == owner || entry.shared_with.iter().any(|user| user == author)
}

impl Runtime {
    // Drop queued messages and pending author checks at the point access changes.
    // Rejoining later must not revive them.
    pub(super) fn prune_mentions(&mut self) {
        let owner = self.scope.user.as_deref();
        self.here.mentions.retain(|terminal, mention| {
            self.here
                .local
                .get(&terminal)
                .is_some_and(|local| can_mention(&local.entry, owner, &mention.author))
        });
    }

    pub(in crate::runtime) fn note_mentions(&mut self, content: &Value) {
        let Some(id) = content["projectId"].as_str() else {
            return;
        };
        let Ok(project) = Uuid::parse_str(id) else {
            return;
        };
        let fresh = self.here.mentions.observe(project, content);
        if fresh.is_empty() {
            return;
        }
        let in_project = |entry: &SessionEntry| entry.project_id.as_deref() == Some(id);
        let terminals = self
            .here
            .local
            .iter()
            .filter(|(_, local)| in_project(&local.entry))
            .map(|(terminal, local)| (Some(*terminal), local.entry.name.as_str()))
            .chain(
                self.remotes
                    .iter()
                    .filter(|(remote, entry)| {
                        !self.here.local.contains_key(remote) && in_project(entry)
                    })
                    .map(|(_, entry)| (None, entry.name.as_str())),
            )
            .collect::<Vec<_>>();
        let names = crate::names::MentionNames::new(terminals.iter().map(|(_, name)| *name));
        let now = tokio::time::Instant::now();
        for message in fresh {
            let text = message["text"].as_str().unwrap_or_default();
            let targets = names
                .find(text)
                .into_iter()
                .filter_map(|(_, index)| terminals[index].0)
                .collect::<HashSet<_>>();
            if targets.is_empty() {
                continue;
            }
            let from = message["terminalId"]
                .as_str()
                .and_then(|terminal| Uuid::parse_str(terminal).ok());
            let person = message["authorName"]
                .as_str()
                .unwrap_or("Someone")
                .to_owned();
            let sender = match message["agent"].as_str() {
                Some(agent) => relay::Sender::Agent {
                    person,
                    agent: agent.to_owned(),
                    terminal: from.and_then(|terminal| self.place(terminal)),
                },
                None => relay::Sender::Person(person),
            };
            let Some(author) = message["authorId"].as_str() else {
                continue;
            };
            for terminal in targets {
                let entry = &self.here.local[&terminal].entry;
                let owner = self.scope.user.as_deref();
                if Some(terminal) == from || !can_mention(entry, owner, author) {
                    continue;
                }
                let mention = Mention {
                    author: author.to_owned(),
                    project: entry
                        .project_name
                        .clone()
                        .or_else(|| self.project_name(id))
                        .unwrap_or_else(|| "project".to_owned()),
                    project_id: project,
                    from: sender.clone(),
                    text: text.to_owned(),
                    position: message["position"].as_u64().unwrap_or_default(),
                };
                if Some(author) == owner {
                    self.here.mentions.keep(terminal, mention);
                } else {
                    self.here.mentions.wait_for_check(Unchecked {
                        terminal,
                        mention,
                        since: now,
                    });
                }
            }
        }
        self.check_mentions();
        self.tell_mentions();
    }

    pub(super) fn check_mentions(&mut self) {
        if self.here.mentions.unchecked.is_empty() || self.job_capacity().is_err() {
            return;
        }
        let Some((id, authors)) = self.here.mentions.start_check(tokio::time::Instant::now())
        else {
            return;
        };
        let network = self.network.clone();
        let checking = async move {
            let mut answers = HashMap::new();
            if let Ok(credentials) = network.credentials() {
                for (project, author) in authors {
                    let answer = match network
                        .project_identity(&credentials, project, &author)
                        .await
                    {
                        Ok(_) => Some(true),
                        Err(error) if error.unanswered() => None,
                        Err(_) => Some(false),
                    };
                    answers.insert((project, author), answer);
                }
            }
            answers
        };
        self.spawn_for_person(checking, move |runtime, answers| {
            runtime.here.mentions.checked(id, &answers);
            runtime.tell_mentions();
        });
    }

    fn place(&self, id: Uuid) -> Option<relay::Place> {
        let entry = self
            .here
            .local
            .get(&id)
            .map(|local| &local.entry)
            .or_else(|| self.remotes.get(&id))?;
        Some(relay::Place {
            id,
            name: entry.name.clone(),
            folder: entry.working_dir.clone(),
        })
    }

    pub(super) fn send_message(
        &mut self,
        command: &Command,
        text: &str,
        from: Option<&str>,
        agent: Option<&str>,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let from = from.map(crate::protocol::parse_id).transpose()?;
        if from == Some(id) {
            return Err(Error::Invalid(
                "This is your own session. Send the message to another session.".to_owned(),
            ));
        }
        let line = crate::chat::relay::message_line(&self.sender(from, agent), text);
        let delivery = type_line(&self.target(id)?, line, true);
        self.terminal_job(command, delivery);
        Ok(())
    }

    pub(super) fn sender(&self, from: Option<Uuid>, agent: Option<&str>) -> relay::Sender {
        let person = self
            .person
            .clone()
            .unwrap_or_else(|| relay::LOCAL_PERSON.to_owned());
        let agent = agent.map(str::to_owned).or_else(|| {
            let program = self.here.local.get(&from?)?.entry.program.as_deref()?;
            crate::agents::Agent::named(program).map(|agent| agent.label().to_owned())
        });
        match agent {
            Some(agent) => relay::Sender::Agent {
                person,
                agent,
                terminal: from.and_then(|id| self.place(id)),
            },
            None => relay::Sender::Person(person),
        }
    }

    pub(super) fn tell_mentions(&mut self) {
        let now = tokio::time::Instant::now();
        let ready = self
            .here
            .mentions
            .waiting
            .keys()
            .copied()
            .filter(|id| {
                !self.here.mentions.telling.contains_key(id)
                    && self
                        .here
                        .mentions
                        .told
                        .get(id)
                        .is_none_or(|at| now.duration_since(*at) >= SPACING)
                    && self.here.local.get(id).is_some_and(|local| {
                        local.comes_back()
                            && takes_messages(
                                local.entry.program.as_deref(),
                                local.entry.program_status.as_ref(),
                            )
                    })
            })
            .collect::<Vec<_>>();
        for id in ready {
            let Some(mut waiting) = self.here.mentions.waiting.remove(&id) else {
                continue;
            };
            let local = &self.here.local[&id];
            let project = local
                .entry
                .project_id
                .as_deref()
                .and_then(|id| Uuid::parse_str(id).ok());
            waiting.retain(|mention| {
                Some(mention.project_id) == project
                    && can_mention(&local.entry, self.scope.user.as_deref(), &mention.author)
            });
            let Some(line) = relay::mention_line(&waiting) else {
                continue;
            };
            let terminal: Target = Arc::new(local.terminal.clone());
            let delivery = type_line(&terminal, line, true);
            self.here.mentions.telling.insert(id, waiting);
            self.spawn_for_person(delivery, move |runtime, result| runtime.told(id, result));
        }
    }

    fn told(&mut self, id: Uuid, result: Result<()>) {
        let Some(told) = self.here.mentions.telling.remove(&id) else {
            return;
        };
        if told.is_empty() || !self.here.local.contains_key(&id) {
            return;
        }
        match result {
            Ok(())
            | Err(
                Error::EnterHeld
                | Error::Input {
                    unconfirmed: true, ..
                },
            ) => {
                self.here
                    .mentions
                    .told
                    .insert(id, tokio::time::Instant::now());
            }
            Err(error) => {
                tracing::debug!(%id, %error, "a project message waits for the agent");
                for mention in told {
                    self.here.mentions.keep(id, mention);
                }
            }
        }
    }
}

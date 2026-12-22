//! The sessions that come back after a restart of the host.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    io::{self, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use uuid::Uuid;

use super::{
    MAX_JOBS, MAX_SESSIONS, Runtime, restart,
    saver::{SaveState, Saver, read_json},
};
use crate::{Command, agents::Agent, text::Text, worktree::Worktree};

mod lines;

pub(super) use lines::{
    AgentLine, Conversation, agent_line, chosen_line, resume_words, usual_line,
};
#[cfg(test)]
pub(super) use lines::{restart_command, resume_line};

const FILE: &str = "terminals.json";
const UPDATING: &str = "updating.json";
const UPDATE_RETURN: Duration = Duration::from_mins(10);
const MOST_BYTES: usize = super::MAX_SESSIONS * 64 * 1024;
const SCREENS: &str = "screens";
const SCREEN_MOST_BYTES: usize = 1024 * 1024;
const RESTORED: &[u8] = b"\x1b]8;;\x1b\\\x1b[0m\r\n\x1b[2mRestored\x1b[0m\r\n";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::runtime) struct Saved {
    pub id: Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharing: Option<Sharing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub canvas: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_pick: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_settings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<Agent>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unfinished {
    Continue,
    Offer,
}

#[derive(Serialize, Deserialize)]
struct Updating {
    at: u64,
    manifest: String,
}

fn fingerprint(sessions: &[Saved]) -> serde_json::Result<String> {
    serde_json::to_vec(sessions).map(|bytes| crate::hex::sha256_hex(&bytes))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::runtime) struct Sharing {
    pub owner: String,
    #[serde(rename = "room", default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
}

impl Sharing {
    pub(super) fn of(
        owner: Option<&String>,
        project: Option<&String>,
        people: &[String],
    ) -> Option<Self> {
        let owner = owner?.clone();
        (project.is_some() || !people.is_empty()).then(|| Self {
            owner,
            project: project.cloned(),
            people: people.to_vec(),
        })
    }
}

pub(in crate::runtime) struct Restore {
    screens: PathBuf,
    updating: PathBuf,
    updated_at: Option<u64>,
    can_prune: bool,
    pending: Vec<Saved>,
    pub(super) waiting: VecDeque<Saved>,
    pub starting: BTreeMap<Uuid, Saved>,
    requested: Vec<Saved>,
    save_rejected: bool,
    saver: Saver,
}

fn read_terminals(path: &Path) -> io::Result<Vec<Saved>> {
    read_json(path, MOST_BYTES)
}

impl Restore {
    pub(super) fn load(data_root: &Path) -> Self {
        let file = data_root.join(FILE);
        let (pending, can_prune) = match read_terminals(&file) {
            Ok(saved) => (saved, true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => {
                tracing::warn!(%error, "could not read the terminals that come back");
                (Vec::new(), false)
            }
        };
        let updating = data_root.join(UPDATING);
        let marker = std::fs::File::open(&updating)
            .ok()
            .and_then(|file| serde_json::from_reader::<_, Updating>(file.take(1024)).ok());
        let consumed = std::fs::remove_file(&updating).is_ok();
        let updated_at = marker
            .filter(|record| {
                consumed && can_prune && fingerprint(&pending).is_ok_and(|id| id == record.manifest)
            })
            .map(|record| record.at);
        Self {
            screens: data_root.join(SCREENS),
            updating,
            updated_at,
            can_prune,
            requested: pending.clone(),
            // A failed read prevents pruning. Leave that list untouched while
            // idle. Only an unsaved change can hold up an update.
            save_rejected: false,
            pending,
            waiting: VecDeque::new(),
            starting: BTreeMap::new(),
            saver: Saver::file(file, "the terminals that come back"),
        }
    }

    pub(super) fn ready_for_update(&self) -> bool {
        !self.save_rejected && self.saver.state() == SaveState::Saved
    }

    pub(super) async fn finish(&self, update: bool) {
        self.saver.saved().await;
        if !self.save_rejected && self.saver.retry_failed() {
            self.saver.saved().await;
        }
        if !self.ready_for_update() {
            return;
        }
        if self.can_prune {
            self.prune_screens();
        }
        if !update || self.requested.is_empty() {
            return;
        }
        let written = fingerprint(&self.requested)
            .and_then(|manifest| {
                serde_json::to_vec(&Updating {
                    at: crate::identity::now_ms(),
                    manifest,
                })
            })
            .map_err(std::io::Error::other)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.updating, &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "could not note that the host stops for an update");
        }
    }

    pub(super) fn unfinished(&self, saved: &Saved) -> Option<Unfinished> {
        if !saved.busy {
            return None;
        }
        let mut tail = saved.line.as_deref()?.rsplit(' ');
        if matches!(
            (tail.next(), tail.next(), tail.next()),
            (Some(id), Some("attach"), Some(name)) if !id.is_empty() && name == Agent::Claude.program()
        ) {
            return None;
        }
        Some(
            if self
                .updated_at
                .is_some_and(|at| came_back(at, crate::identity::now_ms()))
            {
                Unfinished::Continue
            } else {
                Unfinished::Offer
            },
        )
    }

    pub(super) fn take(&mut self) -> Vec<Saved> {
        std::mem::take(&mut self.pending)
    }

    pub(super) fn failed(&mut self, id: Uuid) -> Option<Text> {
        let saved = self.starting.remove(&id)?;
        // Wait for the next restore request, not the next free job. Notify once per batch.
        self.pending.push(saved);
        (self.pending.len() == 1)
            .then(|| text!("Kodosi could not reopen every session. Reopen the app to try again."))
    }

    pub(super) fn owner(&self) -> Option<String> {
        self.pending
            .iter()
            .find_map(|terminal| terminal.owner.clone())
    }

    pub(super) async fn keep_returning(&self, data_root: &Path) {
        if !self.can_prune {
            return;
        }
        let sessions = self.pending.iter().map(|terminal| terminal.id).collect();
        crate::canvas::keep_profiles(data_root, &sessions);
        let files = self
            .pending
            .iter()
            .map(|terminal| terminal.files.unwrap_or(terminal.id))
            .collect();
        super::local::keep_files(data_root, files).await;
    }

    pub(super) fn save(&mut self, live: Vec<Saved>) {
        let terminals = self
            .pending
            .iter()
            .chain(&self.waiting)
            .chain(self.starting.values())
            .cloned()
            .chain(live)
            .collect::<Vec<_>>();
        if terminals == self.requested {
            if !self.save_rejected {
                self.saver.retry_failed();
            }
            return;
        }
        self.requested = terminals;
        self.save_rejected = true;
        match serde_json::to_vec(&self.requested) {
            Ok(bytes) if bytes.len() > MOST_BYTES => {
                tracing::warn!(
                    bytes = bytes.len(),
                    "the list of terminals is too large to save"
                );
            }
            Ok(bytes) => {
                self.saver.save(bytes);
                self.save_rejected = false;
            }
            Err(error) => tracing::warn!(%error, "could not save the terminals that come back"),
        }
    }

    pub(super) fn screen_file(&self, id: Uuid) -> PathBuf {
        self.screens.join(id.to_string())
    }

    fn prune_screens(&self) {
        let saved = self
            .requested
            .iter()
            .map(|terminal| terminal.id)
            .collect::<HashSet<_>>();
        for file in std::fs::read_dir(&self.screens)
            .into_iter()
            .flatten()
            .flatten()
        {
            let id = file
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok());
            if !id.is_some_and(|id| saved.contains(&id)) {
                drop(std::fs::remove_file(file.path()));
            }
        }
    }

    pub(super) fn keep_screens(&self, screens: Vec<(Uuid, Vec<u8>)>) {
        for (id, screen) in screens {
            let screen = newest_lines(&screen, SCREEN_MOST_BYTES);
            if screen.is_empty() {
                continue;
            }
            if let Err(error) = kodosi_os::fs::write_private(&self.screen_file(id), screen) {
                tracing::warn!(%error, "could not save the screen of a terminal");
            }
        }
    }
}

pub(super) fn newest_lines(screen: &[u8], most: usize) -> &[u8] {
    if screen.len() <= most {
        return screen;
    }
    let start = screen.len() - most;
    screen[start..]
        .windows(2)
        .position(|pair| pair == b"\r\n")
        .map_or(&[], |line| &screen[start + line + 2..])
}

pub(super) fn earlier_screen(file: &Path) -> Vec<u8> {
    let mut screen = Vec::new();
    let read = std::fs::File::open(file).and_then(|file| {
        file.take(SCREEN_MOST_BYTES as u64 + 1)
            .read_to_end(&mut screen)
    });
    if read.is_err() || screen.is_empty() || screen.len() > SCREEN_MOST_BYTES {
        return Vec::new();
    }
    screen.extend_from_slice(RESTORED);
    screen
}

fn came_back(stopped: u64, now: u64) -> bool {
    now.checked_sub(stopped)
        .is_some_and(|age| u128::from(age) <= UPDATE_RETURN.as_millis())
}

pub(super) fn nearest_folder(folder: Option<&str>) -> Option<String> {
    Path::new(folder?)
        .ancestors()
        .find(|folder| folder.is_dir())
        .and_then(Path::to_str)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_session() -> Saved {
        serde_json::from_value(serde_json::json!({
            "id": Uuid::now_v7(), "name": "Build", "busy": true, "line": "agent"
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn an_update_only_continues_the_exact_saved_sessions_once() {
        let root = tempfile::tempdir().unwrap();
        let session = Saved {
            line: Some("kodosi acp --resume abc -- tool attach abc".to_owned()),
            ..busy_session()
        };
        let mut host = Restore::load(root.path());
        host.save(vec![session.clone()]);
        host.finish(true).await;
        let mut restored = Restore::load(root.path());
        assert_eq!(restored.unfinished(&session), Some(Unfinished::Continue));
        restored.updated_at = Some(0);
        assert_eq!(restored.unfinished(&session), Some(Unfinished::Offer));
        let attached = Saved {
            line: Some(lines::attach_line(
                "env 'CLAUDE_CONFIG_DIR=/accounts/work tree' claude",
                "90e54ff0-6148-45ac-8631-db0debe78ccd",
            )),
            ..session.clone()
        };
        assert_eq!(restored.unfinished(&attached), None);
        let ordinary = Restore::load(root.path());
        assert_eq!(ordinary.unfinished(&session), Some(Unfinished::Offer));

        host.finish(true).await;
        let other = busy_session();
        host.save(vec![other.clone()]);
        host.finish(false).await;
        let replaced = Restore::load(root.path());
        assert_eq!(replaced.unfinished(&other), Some(Unfinished::Offer));
    }

    #[tokio::test]
    async fn a_failed_session_save_defers_updates_and_recovers_without_a_new_edit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE);
        let mut host = Restore::load(root.path());
        std::fs::create_dir(&path).unwrap();
        let session = busy_session();
        host.save(vec![session.clone()]);
        host.finish(true).await;
        assert!(!host.ready_for_update());
        assert!(!root.path().join(UPDATING).exists());

        std::fs::remove_dir(&path).unwrap();
        host.save(vec![session.clone()]);
        host.finish(false).await;
        assert!(host.ready_for_update());
        assert_eq!(read_terminals(&path).unwrap(), vec![session.clone()]);
        let mut too_big = session.clone();
        too_big.line = Some("x".repeat(MOST_BYTES));
        host.save(vec![too_big]);
        host.finish(true).await;
        assert!(!host.ready_for_update());
        assert_eq!(read_terminals(&path).unwrap(), vec![session]);
        assert!(!root.path().join(UPDATING).exists());

        host.save(Vec::new());
        host.finish(true).await;
        assert!(host.ready_for_update());
        assert!(read_terminals(&path).unwrap().is_empty());
    }
}

const AGENT_ANSWER: Duration = Duration::from_secs(2);

impl Runtime {
    pub(super) async fn agent_lines(&self) -> HashMap<Uuid, AgentLine> {
        let mut asking = JoinSet::new();
        for (id, local) in &self.here.local {
            if let Some(program) = local.entry.program.clone().filter(|_| local.comes_back()) {
                let (id, terminal, home) =
                    (*id, local.terminal.clone(), self.here.config.home.clone());
                let folder = local.entry.working_dir.clone().map(PathBuf::from);
                let notes = self.here.launcher.notes();
                let changed = local.changed.clone();
                asking.spawn(async move {
                    (
                        id,
                        agent_line(terminal, program, home, notes, folder, changed).await,
                    )
                });
            }
        }
        let mut lines = HashMap::new();
        let answered = tokio::time::timeout(AGENT_ANSWER, async {
            while let Some(answer) = asking.join_next().await {
                if let Ok((id, Some(line))) = answer {
                    lines.insert(id, line);
                }
            }
        })
        .await;
        if answered.is_err() {
            tracing::warn!("an agent conversation was not found before the host stopped");
        }
        lines
    }

    pub(super) fn remember_conversations(&mut self) {
        let now = tokio::time::Instant::now();
        let mut asking = Vec::new();
        for (id, local) in &mut self.here.local {
            let Some(program) = local.entry.program.clone().filter(|program| {
                crate::agents::Agent::named(program)
                    .is_some_and(|agent| agent.known().home.is_some() || agent.runs_in_chat())
            }) else {
                continue;
            };
            if local.comes_back() && local.conversation.ask(now) {
                let folder = local.entry.working_dir.clone().map(PathBuf::from);
                asking.push((
                    *id,
                    local.terminal.clone(),
                    program,
                    folder,
                    local.changed.clone(),
                ));
            }
        }
        let notes = self.here.launcher.notes();
        for (id, terminal, program, folder, changed) in asking {
            let (home, notes) = (self.here.config.home.clone(), notes.clone());
            let line = agent_line(terminal, program.clone(), home, notes, folder, changed);
            self.spawn(line, move |runtime, line, _| {
                if let Some(local) = runtime.here.local.get_mut(&id) {
                    let current = local.entry.program.as_deref() == Some(program.as_str());
                    local.conversation.found(line.filter(|_| current));
                }
            });
        }
    }

    pub(super) async fn save_screens(&self) {
        let mut asking = JoinSet::new();
        for (id, local) in &self.here.local {
            if local.comes_back() {
                let (id, history) = (*id, local.terminal.primary_history());
                asking.spawn(async move { (id, history.await) });
            }
        }
        let mut screens = Vec::new();
        while let Some(answer) = asking.join_next().await {
            if let Ok((id, Ok(screen))) = answer {
                screens.push((id, screen));
            }
        }
        self.here.restore.keep_screens(screens);
    }

    pub(super) fn save_terminals(&mut self, mut lines: HashMap<Uuid, AgentLine>) {
        let notes = self.here.launcher.notes();
        let now = tokio::time::Instant::now();
        let mut ids = self
            .here
            .local
            .iter()
            .filter(|(_, local)| local.comes_back())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        ids.sort_unstable();
        let live = ids
            .into_iter()
            .map(|id| {
                let local = &self.here.local[&id];
                let line = chosen_line(lines.remove(&id), &local.conversation, now).or_else(|| {
                    local
                        .entry
                        .program
                        .as_deref()
                        .and_then(|program| usual_line(program, &notes))
                });
                let quiet_settings = line.as_ref().and_then(|_| {
                    if local.entry.program.as_deref() == Some(crate::agents::Agent::Copilot.name())
                    {
                        self.here.launcher.quiet.held_by(id)
                    } else {
                        local.conversation.quiet_settings(now)
                    }
                });
                let chat = line
                    .as_ref()
                    .filter(|_| local.entry.face == Some(crate::terminal::TerminalFace::Chat))
                    .and(local.entry.program.as_deref())
                    .and_then(crate::agents::Agent::named);
                let canvas = local.terminal.canvas.saved();
                Saved {
                    id,
                    name: local.entry.name.clone(),
                    folder: local.entry.working_dir.clone(),
                    sharing: local.wanted.clone().or_else(|| {
                        Sharing::of(
                            local.entry.owner_user_id.as_ref(),
                            local.entry.project_id.as_ref(),
                            &local.entry.shared_with,
                        )
                    }),
                    owner: self.here.terminals_owner.clone(),
                    line,
                    worktree: local.branch.as_ref().map(|branch| branch.tree.clone()),
                    files: (local.files.0 != id).then_some(local.files.0),
                    canvas: canvas.paths,
                    canvas_pick: canvas.preferred,
                    browser: canvas.browser,
                    screen: canvas.screen,
                    chat,
                    quiet_settings,
                    busy: local
                        .entry
                        .program
                        .as_deref()
                        .is_some_and(crate::agents::is_agent_name)
                        && restart::busy(&local.entry),
                }
            })
            .collect();
        self.here.restore.save(live);
        if !self.here.restore.ready_for_update() {
            self.postpone_restart();
        }
    }

    pub(super) fn restore_saved(&mut self) {
        let saved = self.here.restore.take();
        if !saved.is_empty() {
            tracing::info!(
                terminals = saved.len(),
                "the terminals of the last host come back"
            );
        }
        self.here.restore.waiting.extend(saved);
        self.start_waiting_restores();
    }

    pub(in crate::runtime) fn start_waiting_restores(&mut self) {
        while !self.here.restore.waiting.is_empty()
            && self.jobs.len() < MAX_JOBS
            && self.here.local.len() + self.here.creating.len() < MAX_SESSIONS
            && let Some(saved) = self.here.restore.waiting.pop_front()
        {
            let command = Command::CreateSession {
                request_id: Uuid::now_v7().to_string(),
                name: saved.name.clone(),
                working_dir: nearest_folder(saved.folder.as_deref()),
                project_id: None,
                resume: None,
                branch: None,
                worktrees: None,
                command: saved.line.clone(),
                agent: None,
                prompt: None,
                like: None,
                size: None,
            };
            match self.begin_creation(
                command,
                None,
                super::creation::Restored {
                    files: Some(saved.files.unwrap_or(saved.id)),
                    screen: Some(self.here.restore.screen_file(saved.id)),
                    quiet_settings: saved.quiet_settings.clone(),
                    chat: saved.chat,
                },
            ) {
                Ok(id) => {
                    self.here.restore.starting.insert(id, saved);
                }
                Err(error) => {
                    self.here.restore.waiting.push_front(saved);
                    tracing::debug!(%error, "a terminal waits for room to come back");
                    break;
                }
            }
        }
    }

    pub(super) fn apply_wanted(&mut self) {
        let Some(user) = self.scope.user.clone() else {
            return;
        };
        for (&id, local) in &mut self.here.local {
            if let Some(sharing) = local.wanted.take_if(|sharing| sharing.owner == user) {
                local.entry.shared_with = if sharing.project.is_some() {
                    Vec::new()
                } else {
                    sharing.people
                };
                local.set_project(id, sharing.project, &mut self.here.mentions);
            }
        }
    }
}

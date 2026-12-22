use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    AGENTS, DosiAgent, DosiBody, DosiComputer, DosiFile, DosiFound, DosiItem, DosiLive,
    DosiLiveItem, DosiQueued, DosiRecord, DosiSnapshot, DosiState, DosiTone, DosiVoice, PerFile,
    SharedText, WorkspaceEdit,
    adapters::Adapter,
    chat::{Account, Chat, Heard, Message, Output},
    conversation, expression, folder, live,
    process::Child,
};
use crate::{
    Error, Result,
    agents::{self, Agent, AgentChoice, AgentChoiceChange, Launcher},
};

mod provider;
mod saved;
mod turn;
mod workspace;

pub(super) use saved::TurnTime;
use saved::{ProviderConversation, Saved};
use turn::effective_effort;

const IDLE_LIFE: Duration = Duration::from_mins(10);
const SETUP_WAIT: Duration = Duration::from_secs(30);
const STOP_GRACE: Duration = Duration::from_secs(6);
const FLUSH_DELAY: Duration = Duration::from_millis(80);
const BEAT: Duration = Duration::from_mins(3);
const MAX_QUEUED: usize = super::chat::MAX_WAITING;
const MAX_CONVERSATIONS: usize = 8;

pub(crate) enum Run {
    Attachments {
        id: String,
        result: Result<String>,
    },
    Prepared {
        process: u64,
        result: std::result::Result<agents::Runner, String>,
    },
    Line {
        process: u64,
        line: String,
    },
    Exited {
        process: u64,
        error: Option<String>,
    },
    SetupExpired {
        process: u64,
    },
    Idle {
        process: u64,
        turns: u64,
    },
    Late {
        process: u64,
        turns: u64,
    },
    Flush,
    Agents(Vec<DosiAgent>),
    Beat {
        generation: u64,
        turns: u64,
    },
}

pub(crate) struct Typing {
    pub session: String,
    pub text: String,
}

pub(crate) type Answer<T> = futures_util::future::BoxFuture<'static, T>;

pub(crate) trait Runners: Send + Sync {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>>;
    fn runner(
        &self,
        agent: Agent,
        account: String,
    ) -> Answer<std::result::Result<agents::Runner, String>>;
}

pub(crate) struct Installed {
    pub launcher: Arc<Launcher>,
    pub shell: PathBuf,
    pub home: PathBuf,
}

impl Runners for Installed {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>> {
        let launcher = Arc::clone(&self.launcher);
        Box::pin(async move {
            let catalog = launcher.catalog().await.ok()?;
            Some(installed(&catalog))
        })
    }

    fn runner(
        &self,
        agent: Agent,
        account: String,
    ) -> Answer<std::result::Result<agents::Runner, String>> {
        let launcher = Arc::clone(&self.launcher);
        let (shell, home) = (self.shell.clone(), self.home.clone());
        Box::pin(async move { prepare(&launcher, &shell, &home, agent, &account).await })
    }
}

fn installed(catalog: &agents::AgentCatalog) -> Vec<DosiAgent> {
    AGENTS
        .into_iter()
        .map(|agent| DosiAgent {
            agent,
            installed: catalog
                .agents
                .iter()
                .any(|info| info.agent == agent && info.installed),
        })
        .collect()
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Idle,
    Working,
    Stopping,
}

/// The work at hand. A new chat or another account starts without it.
#[derive(Default)]
struct Doing {
    phase: Phase,
    /// The message whose files are looked at.
    checking: Option<String>,
    preparing: Option<(u64, Key, Option<String>, String)>,
    /// What the agent hears with its next message, or at once with `wake`.
    notes: Vec<String>,
    wake: bool,
    /// The process ends after the turn, because its prompt changed.
    restart: bool,
    ran_tool: bool,
    /// Items with words that no app got yet.
    dirty: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
struct Key {
    conversation: String,
    agent: Agent,
    account: String,
    effort: Option<String>,
}

impl Key {
    fn record<'a>(&self, saved: &'a mut Saved) -> Option<&'a mut ProviderConversation> {
        saved.conversations.iter_mut().find(|row| self.matches(row))
    }

    fn matches(&self, saved: &ProviderConversation) -> bool {
        saved.conversation == self.conversation
            && saved.agent == self.agent
            && saved.account == self.account
    }
}

struct Running {
    child: Child,
    adapter: Adapter,
    key: Key,
    text: String,
    resuming: bool,
}

pub(crate) struct Engine {
    runners: Arc<dyn Runners>,
    pub(crate) chat: Chat,
    folder: PathBuf,
    saved: Saved,
    agents: Vec<DosiAgent>,
    doing: Doing,
    turns: u64,
    queue: VecDeque<(DosiQueued, Option<String>)>,
    process: Option<Running>,
    processes: u64,
    token: String,
    files: PerFile<workspace::FileState>,
    skills_text: Option<String>,
    told: live::Book,
    pub(crate) transcript: Option<String>,
}

impl Engine {
    pub(crate) fn desktop_decisions(&self) -> Option<agents::decisions::Account> {
        (self.saved.on && self.agent() == Some(Agent::Copilot)).then(|| {
            agents::decisions::Account::Dosi(self.saved.setup.pick(Agent::Copilot).account)
        })
    }

    pub(crate) fn desktop_process(&self) -> Option<kodosi_os::process::Identity> {
        self.process
            .as_ref()
            .filter(|_| self.doing.phase == Phase::Working)?
            .child
            .identity
    }

    pub(crate) fn load(
        data_root: &Path,
        home: &Path,
        runners: Arc<dyn Runners>,
    ) -> (Self, mpsc::Receiver<Message>) {
        let (chat, receiver) = Chat::load(data_root);
        let mut engine = Self {
            runners,
            folder: folder::path(home),
            saved: chat.store.load(),
            agents: Vec::new(),
            doing: Doing::default(),
            turns: 0,
            queue: VecDeque::new(),
            process: None,
            processes: 0,
            token: Uuid::now_v7().to_string(),
            files: PerFile::default(),
            skills_text: None,
            told: live::Book::default(),
            transcript: None,
            chat,
        };
        engine.open_files(false);
        (engine, receiver)
    }

    pub(crate) fn share(
        &mut self,
        account: Option<(Uuid, String)>,
        computer: impl FnOnce() -> String,
        out: &mut Output,
    ) {
        let account = account.map(|(user, device)| Account {
            user,
            device,
            computer: String::new(),
        });
        let user = account.as_ref().map(|account| account.user);
        let switching = self.saved.mirrored_user != user;
        if !self.chat.differs(account.as_ref()) && !switching {
            return;
        }
        self.transcript = None;
        self.queue.clear();
        self.quiet();
        // The local book opens before sign-in is restored. Only take along what nobody owns.
        let joining =
            self.chat.book_user().is_none() && user.is_some() && self.saved.mirrored_user.is_none();
        if joining && self.folder.exists() {
            self.sync_local_files(out);
        }
        let account = account.map(|account| Account {
            computer: computer(),
            ..account
        });
        self.chat.switch_account(account, out);
        if self.agents.is_empty() {
            self.refresh_agents();
        }
        self.open_files(joining);
        if self.folder.exists() {
            if !switching {
                self.sync_local_files(out);
            }
            let replace: &[DosiFile] = if switching { &DosiFile::ALL } else { &[] };
            if let Err(error) = self.prepare_folder(replace) {
                tracing::warn!(%error, "Dosi's folder did not update for the account");
            }
        } else {
            for file in DosiFile::ALL {
                *self.saved.mirrored(file) = None;
            }
            self.saved.mirrored_user = user;
            self.save();
        }
        self.chat.resume_workspace(out);
    }

    fn quiet(&mut self) {
        self.end_process();
        self.doing = Doing::default();
        self.skills_text = None;
        for file in DosiFile::ALL {
            self.files[file].unusable = false;
        }
    }

    pub(crate) fn learn(&mut self, catalog: &agents::AgentCatalog, out: &mut Output) {
        self.run(Run::Agents(installed(catalog)), out);
    }

    fn refresh_agents(&self) {
        let installed = self.runners.installed();
        let messages = self.chat.sender();
        tokio::spawn(async move {
            if let Some(agents) = installed.await {
                drop(messages.send(Message::Run(Run::Agents(agents))).await);
            }
        });
    }

    fn later(&self, delay: Duration, run: Run) {
        self.chat.later(delay, Message::Run(run));
    }

    fn agent(&self) -> Option<Agent> {
        let installed = |agent: Agent| {
            self.agents.is_empty()
                || self
                    .agents
                    .iter()
                    .any(|known| known.agent == agent && known.installed)
        };
        self.saved
            .setup
            .agent
            .filter(|agent| installed(*agent))
            .or_else(|| AGENTS.into_iter().find(|agent| installed(*agent)))
    }

    fn account(&self, agent: Agent) -> String {
        self.saved
            .setup
            .pick(agent)
            .account
            .unwrap_or_else(|| "default".to_owned())
    }

    fn free(&self) -> bool {
        self.doing.phase == Phase::Idle
            && self.doing.checking.is_none()
            && self.chat.remote().is_none()
            && self.chat.ready()
    }

    pub(crate) fn snapshot(&self) -> Value {
        let chat = self.chat.details();
        let state = match self.doing.phase {
            _ if !self.saved.on => DosiState::Off,
            Phase::Stopping => DosiState::Stopping,
            _ if self.doing.checking.is_some() => DosiState::Working,
            Phase::Working => DosiState::Working,
            Phase::Idle if chat.remote.is_none() && self.agent().is_none() => {
                DosiState::Unavailable
            }
            Phase::Idle => chat.state,
        };
        let snapshot = DosiSnapshot {
            state,
            working_here: self.works(),
            setup: AgentChoice {
                agent: self.agent(),
                picks: AGENTS.map(|agent| self.saved.setup.pick(agent)).to_vec(),
            },
            agents: self.agents.clone(),
            instructions_edited: self.files.instructions.edited,
            memory_edited: self.files.memory.edited,
            instructions_problem: self.file_problem(DosiFile::Instructions),
            memory_problem: self.file_problem(DosiFile::Memory),
            folder: self.folder.to_string_lossy().into_owned(),
            queued: self
                .queue
                .iter()
                .map(|(message, _)| message.clone())
                .collect(),
            ..chat
        };
        json!({"type":"dosi.snapshot","dosi":snapshot})
    }

    fn unfinished(&self) -> Option<(&str, Vec<&DosiItem>)> {
        self.chat
            .conversation()
            .filter(|_| self.doing.phase != Phase::Idle)?
            .unfinished()
    }

    pub(crate) fn live_version(&self) -> u64 {
        self.unfinished()
            .map_or(0, |(turn, items)| live::version(turn, &items))
    }

    pub(crate) fn live_since(&mut self, after: Option<u64>) -> (u64, Option<DosiLive>) {
        let Some((turn, items)) = self.unfinished() else {
            return (0, None);
        };
        let version = live::version(turn, &items);
        if after == Some(version) {
            return (version, None);
        }
        let live = DosiLive {
            turn: turn.to_owned(),
            items: items
                .into_iter()
                .map(|item| DosiLiveItem {
                    item: item.clone(),
                    from: None,
                })
                .collect(),
        };
        self.told.note(version, &live);
        (version, Some(self.told.since(after, live)))
    }

    #[cfg(feature = "talk")]
    pub(crate) fn works_on(&self, turn: &str) -> bool {
        let here = self.doing.phase != Phase::Idle
            && self
                .chat
                .conversation()
                .is_some_and(|conversation| conversation.turn() == Some(turn));
        here || self.chat.works_on(turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn awaits(&self, turn: &str) -> bool {
        self.works_on(turn) || self.chat.awaits(turn)
    }

    fn save(&self) {
        self.chat.store.save(&self.saved);
    }

    pub(crate) const fn is_on(&self) -> bool {
        self.saved.on
    }

    pub(crate) fn works(&self) -> bool {
        self.doing.phase != Phase::Idle
            || self.doing.checking.is_some()
            || self.transcript.is_some()
    }

    pub(crate) fn folder(&mut self) -> std::io::Result<PathBuf> {
        self.prepare_folder(&[])?;
        Ok(self.folder.clone())
    }

    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        voice: Option<DosiVoice>,
        out: &mut Output,
    ) -> Result<()> {
        let text = text.trim();
        if let Some(computer) = computer.filter(|computer| computer.device != self.chat.device()) {
            return self
                .chat
                .ask(text, attachments, context, computer, voice, out);
        }
        if !self.saved.on {
            return Err(Error::Refused(text!(
                "Dosi is off on this computer. Turn it on in Settings."
            )));
        }
        if self.agent().is_none() {
            return Err(Error::Refused(text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )));
        }
        if self.queue.len() >= MAX_QUEUED {
            return Err(Error::Busy);
        }
        self.queue.push_back((
            DosiQueued {
                id: Uuid::now_v7().to_string(),
                text: text.to_owned(),
                attachments,
                voice,
            },
            context,
        ));
        out.snapshot = true;
        self.advance(out);
        Ok(())
    }

    pub(crate) fn input_folder(&self) -> PathBuf {
        super::attachments::folder(&self.folder, self.chat.book_user())
    }

    pub(crate) fn warm(&mut self, conversation: &str, out: &mut Output) {
        if !self.free() || self.check_fresh() || self.doing.preparing.is_some() {
            return;
        }
        let Some(agent) = self.agent().filter(|_| self.saved.on) else {
            return;
        };
        let effort = effective_effort(self.saved.setup.pick(agent).effort.as_deref(), true);
        let key = Key {
            conversation: conversation.to_owned(),
            agent,
            account: self.account(agent),
            effort,
        };
        let keeps = Adapter::new(agent).is_some_and(|adapter| !adapter.per_turn());
        let known = self.chat.conversation().is_some_and(|open| {
            open.id == conversation
                && self.saved.conversations.iter().any(|saved| {
                    key.matches(saved) && saved.native_conversation_id.is_some() && !saved.retired
                })
        });
        let waits = self
            .process
            .as_ref()
            .is_some_and(|running| running.key == key);
        if keeps && known && !waits {
            self.end_process();
            self.launch(key, None, String::new(), out);
        }
    }

    pub(crate) fn handle(&mut self, message: Message, out: &mut Output) {
        match message {
            Message::Written { generation, result } => self.chat.written(generation, result, out),
            Message::Synced { generation, result } => {
                let Some(mut synced) = self.chat.synced(generation, result, out) else {
                    return;
                };
                self.heard(synced.heard, out);
                for file in DosiFile::ALL {
                    if let Some(SharedText { text }) = synced.files[file].take()
                        && let Err(error) = self.adopt(&WorkspaceEdit { file, text }, &[], out)
                    {
                        tracing::warn!(%error, file = file.name(), "Dosi's file from another computer was not kept");
                    }
                }
                self.advance(out);
            }
            Message::Saved {
                generation,
                edit,
                result,
            } => self.chat.saved(generation, &edit, result, out),
            Message::Retry { generation } => self.chat.retry(generation, out),
            Message::Gone { generation, turn } => {
                if self.chat.gone(generation, &turn, out) {
                    self.advance(out);
                }
            }
            Message::Run(run) => self.run(run, out),
        }
    }

    fn heard(&mut self, heard: Vec<Heard>, out: &mut Output) {
        for heard in heard {
            match heard {
                Heard::RecordsLost => self.quiet(),
                Heard::Missing(file) => self.offer(file, out),
                Heard::ConversationReplaced => self.replaced(out),
                Heard::Stopped(turn) => {
                    let running = self
                        .chat
                        .conversation()
                        .and_then(conversation::Conversation::turn)
                        == Some(turn.as_str());
                    if running && self.doing.phase == Phase::Working {
                        self.stop(out);
                    }
                }
                Heard::Answered(item) => self.go_on(item, out),
            }
        }
    }

    fn run(&mut self, run: Run, out: &mut Output) {
        match run {
            Run::Attachments { id, result } => {
                if self.doing.checking.as_ref() == Some(&id) {
                    self.doing.checking = None;
                    self.dispatch(Some((id, result)), out);
                }
            }
            Run::Agents(agents) => {
                if agents != self.agents {
                    self.agents = agents;
                    out.snapshot = true;
                }
            }
            Run::Prepared { process, result } => self.prepared(process, result, out),
            Run::Line { process, line } => self.line(process, &line, out),
            Run::Exited { process, error } => self.exited(process, error, out),
            Run::SetupExpired { process } => {
                if self.process.as_ref().is_some_and(|running| {
                    running.child.id == process && running.adapter.setting_up()
                }) {
                    self.finish(true, None, out);
                }
            }
            Run::Idle { process, turns } => {
                if self.doing.phase == Phase::Idle && self.current(process) && self.turns == turns {
                    self.end_process();
                }
            }
            Run::Late { process, turns } => {
                if self.doing.phase == Phase::Stopping
                    && self.current(process)
                    && self.turns == turns
                    && let Some(running) = self.process.as_mut()
                {
                    running.child.end();
                }
            }
            Run::Flush => self.flush(out),
            Run::Beat { generation, turns } => self.beat(generation, turns, out),
        }
    }

    pub(crate) fn stop(&mut self, out: &mut Output) {
        if let Some(id) = self.doing.checking.take() {
            let stopped =
                Error::Refused(text!("You stopped this message before Dosi received it."));
            self.dispatch(Some((id, Err(stopped))), out);
            out.snapshot = true;
            return;
        }
        if self.doing.phase == Phase::Idle {
            self.chat.stop_remote(out);
            return;
        }
        if self.doing.phase != Phase::Working {
            return;
        }
        self.doing.phase = Phase::Stopping;
        out.snapshot = true;
        if self.doing.preparing.take().is_some() {
            self.finish(false, None, out);
            return;
        }
        let turns = self.turns;
        let Some(running) = self.process.as_mut() else {
            self.finish(false, None, out);
            return;
        };
        let asked = running
            .adapter
            .interrupt()
            .is_some_and(|line| running.child.write(line));
        if asked {
            let process = running.child.id;
            self.later(STOP_GRACE, Run::Late { process, turns });
        } else {
            running.child.end();
        }
    }

    pub(crate) fn unqueue(&mut self, id: &str, out: &mut Output) -> Result<()> {
        let before = self.queue.len();
        self.queue.retain(|(queued, _)| queued.id != id);
        if self.queue.len() < before {
            out.snapshot = true;
            return Ok(());
        }
        self.chat.take_back(id, out)
    }

    pub(crate) fn answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<()> {
        if let Some(answered) = self.chat.submit_answer(item, choices, out)? {
            self.go_on(answered, out);
            self.advance(out);
        }
        Ok(())
    }

    pub(crate) fn ask(
        &mut self,
        token: &str,
        question: String,
        options: Vec<String>,
        keys: Vec<String>,
        multiple: bool,
        session: Option<String>,
        out: &mut Output,
    ) -> Result<()> {
        if token != self.token || self.doing.phase != Phase::Working {
            return Err(Error::Invalid(
                "Only Dosi in the Kodosi app asks with buttons. Ask in your answer.".to_owned(),
            ));
        }
        let conversation = self
            .chat
            .conversation_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        let item = conversation.push(DosiBody::Question {
            question,
            options,
            keys,
            multiple,
            terminal: session,
            answer: None,
        });
        out.item(&item);
        self.chat.write(item, out);
        Ok(())
    }

    pub(crate) fn renew(&mut self, out: &mut Output) -> Result<()> {
        self.chat.renew(out)?;
        self.replaced(out);
        Ok(())
    }

    fn replaced(&mut self, out: &mut Output) {
        self.quiet();
        let reason = text!("This message was not sent to the new conversation.");
        self.fail_queued(&reason, out);
    }

    fn fail_queued(&mut self, reason: &crate::text::Text, out: &mut Output) {
        let queued = self.queue.drain(..).map(|(message, _)| message);
        self.chat.fail_queued(queued, reason, out);
    }

    pub(crate) fn turn(&mut self, on: bool, out: &mut Output) {
        if self.saved.on == on {
            return;
        }
        self.saved.on = on;
        self.save();
        if !on {
            self.transcript = None;
            let reason = text!("Dosi is off on this computer. Turn it on in Settings.");
            self.fail_queued(&reason, out);
            self.doing.notes.clear();
            self.doing.wake = false;
            if self.doing.phase == Phase::Working {
                self.stop(out);
            }
            self.chat.close_own_questions(out);
        }
        out.snapshot = true;
        self.advance(out);
    }

    pub(crate) fn configure(&mut self, change: &AgentChoiceChange, out: &mut Output) -> Result<()> {
        let agent = match change {
            AgentChoiceChange::Tab { agent } => *agent,
            AgentChoiceChange::Pick(pick) => Some(pick.agent),
            AgentChoiceChange::View { .. } => {
                return Err(Error::Invalid("Dosi has no terminal to open.".to_owned()));
            }
        };
        if agent.is_some_and(|agent| !AGENTS.contains(&agent)) {
            return Err(Error::Refused(text!("Dosi cannot run on that agent.")));
        }
        let used = |engine: &Self| engine.agent().map(|agent| engine.saved.setup.pick(agent));
        let before = used(self);
        self.saved.setup.apply(change);
        if used(self) != before {
            self.restart_process();
        }
        self.save();
        self.refresh_agents();
        out.snapshot = true;
        Ok(())
    }

    fn restart_process(&mut self) {
        if self.doing.phase == Phase::Idle {
            self.end_process();
        } else {
            self.doing.restart = true;
        }
    }

    pub(crate) fn meeting_folder(&mut self) -> Result<PathBuf> {
        if !self.saved.on {
            return Err(Error::Refused(text!(
                "Dosi is off on this computer. Turn it on in Settings."
            )));
        }
        if self.agent().is_none() {
            return Err(Error::Refused(text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            )));
        }
        self.folder().map_err(Error::Io)
    }

    pub(crate) fn search(&self, words: &str) -> Vec<DosiFound> {
        self.chat
            .conversation()
            .map_or_default(|conversation| conversation.search(words))
    }

    pub(crate) fn read(&self, id: &str) -> Result<Vec<DosiFound>> {
        self.chat
            .conversation()
            .and_then(|conversation| conversation.read(id))
            .ok_or_else(|| {
                Error::Invalid("That message is not in Dosi's retained conversation.".to_owned())
            })
    }

    pub(crate) fn retry_now(&mut self, out: &mut Output) {
        self.check_fresh();
        self.chat.retry_now(out);
    }

    pub(crate) fn check_fresh(&mut self) -> bool {
        self.retire_at(conversation::now())
    }

    fn retire_at(&mut self, now: i64) -> bool {
        if self.doing.phase != Phase::Idle || !self.saved.on || self.chat.remote().is_some() {
            return false;
        }
        let Some(chat) = self.chat.conversation() else {
            return false;
        };
        let already_retired = self
            .saved
            .conversations
            .iter()
            .any(|s| s.conversation == chat.id && s.retired);
        if !already_retired {
            let Some(work) = self.saved.last_turn(&chat.id) else {
                return false;
            };
            if !work.expired(now) {
                return false;
            }
            for saved in self
                .saved
                .conversations
                .iter_mut()
                .filter(|s| s.conversation == chat.id)
            {
                saved.last_turn = None;
                saved.retired = true;
            }
            self.save();
        }
        self.doing.preparing = None;
        self.end_process();
        true
    }

    fn end_process(&mut self) {
        if let Some(mut running) = self.process.take() {
            running.child.end();
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(running) = self.process.take() {
            running.child.end_now();
        }
    }
}

async fn prepare(
    launcher: &Arc<Launcher>,
    shell: &Path,
    home: &Path,
    agent: Agent,
    account: &str,
) -> std::result::Result<agents::Runner, String> {
    let find = |catalog: &agents::AgentCatalog| {
        let info = catalog
            .agents
            .iter()
            .find(|info| info.agent == agent)
            .filter(|info| info.installed)
            .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))?;
        info.account_named(account).cloned()
    };
    let catalog = launcher.known_catalog(false).await?;
    let account = match find(&catalog) {
        Ok(account) => account,
        Err(_) => find(&launcher.known_catalog(true).await?)?,
    };
    agents::runner(shell, home, agent, &account)
        .await
        .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))
}

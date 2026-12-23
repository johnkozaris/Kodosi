//! Dosi on a computer where it runs. It works on one turn of the conversation at a time, with an
//! agent whose process can outlive the turn.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    AGENTS, DosiAgent, DosiAttachment, DosiBody, DosiComputer, DosiFile, DosiFound, DosiItem,
    DosiLive, DosiLiveItem, DosiQueued, DosiSnapshot, DosiState, DosiTone, DosiVoice, PerFile,
    attachments,
    chat::{Account, Chat, Heard},
    conversation::{self, Conversation},
};
use crate::{
    Error, Result,
    agents::{self, Agent, AgentChoice, AgentChoiceChange, Launcher},
    steps::{Jobs, Step},
    text::Text,
};

pub(super) mod adapters;
mod context;
mod expression;
pub(super) mod folder;
pub(super) mod process;
mod provider;
mod saved;
mod saves;
mod told;
mod turn;
mod workspace;
mod writing;

use adapters::per_turn;
pub(crate) use folder::SKILL;
use provider::{Key, Process};
pub(super) use saved::TurnTime;
use saved::{ProviderConversation, Saved};
pub(crate) use saves::{WorkspaceEdit, WorkspaceResult, WorkspaceWrite};
use told::Told;
use turn::{Check, Turn, effective_effort};
pub(super) use writing::Writing;

const IDLE_LIFE: Duration = Duration::from_mins(10);
const SETUP_WAIT: Duration = Duration::from_secs(30);
const STOP_GRACE: Duration = Duration::from_secs(6);
const FLUSH_DELAY: Duration = Duration::from_millis(80);
const BEAT: Duration = Duration::from_mins(3);
const MAX_QUEUED: usize = super::chat::MAX_WAITING;
const MAX_CONVERSATIONS: usize = 8;

/// Keys for a terminal, from an answer of the person.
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
            let catalog = launcher.catalog().await;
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

pub(crate) fn off_here() -> Text {
    text!("Dosi is off on this computer. Turn it on in Settings.")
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

pub(crate) struct Engine {
    runners: Arc<dyn Runners>,
    pub(crate) chat: Chat,
    folder: PathBuf,
    saved: Saved,
    agents: Vec<DosiAgent>,
    /// Messages from this computer that wait for the turns before them, with what belongs to them.
    queue: VecDeque<(DosiQueued, Option<String>)>,
    check: Option<Check>,
    turn: Option<Turn>,
    process: Option<Process>,
    /// What the agent hears with its next message, or at once with `wake`.
    notes: Vec<String>,
    wake: bool,
    token: String,
    files: PerFile<workspace::File>,
    skills_text: Option<String>,
    told: Told,
    jobs: Jobs<Self>,
    pub(crate) typing: Vec<Typing>,
    pub(crate) transcript: Option<String>,
}

impl Engine {
    pub(crate) fn load(data_root: &Path, home: &Path, runners: Arc<dyn Runners>) -> Self {
        let chat = Chat::load(data_root);
        let mut engine = Self {
            runners,
            folder: folder::path(home),
            saved: chat.store.load(),
            agents: Vec::new(),
            queue: VecDeque::new(),
            check: None,
            turn: None,
            process: None,
            notes: Vec::new(),
            wake: false,
            token: Uuid::now_v7().to_string(),
            files: PerFile::default(),
            skills_text: None,
            told: Told::default(),
            jobs: Jobs::default(),
            typing: Vec::new(),
            transcript: None,
            chat,
        };
        engine.open_files(false);
        engine
    }

    /// What follows from the work that ends next, or from what the agent says.
    pub(crate) async fn next(&mut self) -> Step<Self> {
        let agent = async {
            match &mut self.process {
                Some(process) => process.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            step = self.jobs.next() => step,
            step = agent => step,
        }
    }

    /// When time alone changes something here.
    pub(crate) fn due(&self) -> Option<Instant> {
        let turn = self.turn.as_ref().and_then(Turn::due);
        let process = self.process.as_ref().and_then(Process::over_at);
        [turn, process, self.chat.due()].into_iter().flatten().min()
    }

    pub(crate) fn desktop_decisions(&self) -> Option<agents::decisions::Account> {
        (self.saved.on && self.agent() == Some(Agent::Copilot)).then(|| {
            agents::decisions::Account::Dosi(self.saved.setup.pick(Agent::Copilot).account)
        })
    }

    pub(crate) fn desktop_process(&self) -> Option<kodosi_os::process::Identity> {
        self.turn.as_ref().filter(|turn| !turn.stopping)?;
        self.process.as_ref()?.child()?.identity
    }

    pub(crate) fn share(
        &mut self,
        account: Option<(Uuid, String)>,
        computer: impl FnOnce() -> String,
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
            self.sync_local_files();
        }
        let account = account.map(|account| Account {
            computer: computer(),
            ..account
        });
        self.chat.switch_account(account);
        if self.agents.is_empty() {
            self.look_for_agents();
        }
        self.open_files(joining);
        if self.folder.exists() {
            if !switching {
                self.sync_local_files();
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
    }

    /// Drops the work at hand. Another chat starts without it.
    fn quiet(&mut self) {
        self.process = None;
        self.turn = None;
        self.check = None;
        self.notes.clear();
        self.wake = false;
        self.skills_text = None;
        for file in DosiFile::ALL {
            self.files[file].unusable = false;
        }
    }

    pub(crate) fn learn(&mut self, catalog: &agents::AgentCatalog) {
        self.know_agents(installed(catalog));
    }

    fn know_agents(&mut self, agents: Vec<DosiAgent>) {
        self.chat.out.snapshot |= agents != self.agents;
        self.agents = agents;
    }

    fn look_for_agents(&mut self) {
        let installed = self.runners.installed();
        self.jobs.start(installed, |engine: &mut Self, agents| {
            if let Some(agents) = agents {
                engine.know_agents(agents);
            }
        });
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

    pub(crate) fn snapshot(&self) -> DosiSnapshot {
        let chat = self.chat.snapshot();
        let state = match &self.turn {
            _ if !self.saved.on => DosiState::Off,
            Some(turn) if turn.stopping => DosiState::Stopping,
            Some(_) => DosiState::Working,
            None if self.checks() => DosiState::Working,
            None if chat.remote.is_none() && self.agent().is_none() => DosiState::Unavailable,
            None => chat.state,
        };
        let queued = self.queue.iter().map(|(message, _)| message.clone());
        DosiSnapshot {
            state,
            working_here: self.works(),
            setup: AgentChoice {
                agent: self.agent(),
                picks: AGENTS.map(|agent| self.saved.setup.pick(agent)).to_vec(),
            },
            agents: self.agents.clone(),
            instructions_edited: self.files.instructions.text.is_some(),
            memory_edited: self.files.memory.text.is_some(),
            instructions_problem: self.file_problem(DosiFile::Instructions),
            memory_problem: self.file_problem(DosiFile::Memory),
            folder: self.folder.to_string_lossy().into_owned(),
            queued: queued.collect(),
            ..chat
        }
    }

    fn unfinished(&self) -> Option<(&str, Vec<&DosiItem>)> {
        let writing = &self.turn.as_ref()?.writing;
        Some((
            writing.turn(),
            writing.unfinished(self.chat.conversation()?),
        ))
    }

    pub(crate) fn live_version(&self) -> u64 {
        self.unfinished()
            .map_or(0, |(turn, items)| told::version(turn, &items))
    }

    pub(crate) fn live_since(&mut self, after: Option<u64>) -> (u64, Option<DosiLive>) {
        let Some((turn, items)) = self.unfinished() else {
            return (0, None);
        };
        let version = told::version(turn, &items);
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

    fn save(&self) {
        self.chat.store.save(&self.saved);
    }

    pub(crate) const fn is_on(&self) -> bool {
        self.saved.on
    }

    pub(crate) fn works(&self) -> bool {
        self.turn.is_some() || self.checks() || self.transcript.is_some()
    }

    pub(crate) fn folder(&mut self) -> std::io::Result<PathBuf> {
        self.prepare_folder(&[])?;
        Ok(self.folder.clone())
    }

    /// The agent that works here. Without one it says why, with `off` if Dosi is turned off.
    fn agent_here(&self, off: Text) -> Result<Agent> {
        if !self.saved.on {
            return Err(Error::Refused(off));
        }
        self.agent().ok_or_else(|| {
            Error::Refused(text!(
                "Install Claude Code, Codex, or Copilot CLI, then choose it for Dosi in Settings."
            ))
        })
    }

    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        voice: Option<DosiVoice>,
    ) -> Result<()> {
        if computer
            .as_ref()
            .is_some_and(|computer| computer.device != self.chat.device())
        {
            let sent = self.chat.send(text, attachments, context, computer, voice);
            return sent.map(drop);
        }
        self.agent_here(off_here())?;
        if self.queue.len() >= MAX_QUEUED {
            return Err(Error::Busy);
        }
        self.queue.push_back((
            DosiQueued {
                id: Uuid::now_v7().to_string(),
                text: text.trim().to_owned(),
                attachments,
                voice,
            },
            context,
        ));
        self.chat.out.snapshot = true;
        Ok(())
    }

    pub(crate) fn input_folder(&self) -> PathBuf {
        attachments::folder(&self.folder, self.chat.book_user())
    }

    /// Starts the agent before a talk, so that its first answer comes sooner.
    pub(crate) fn warm(&mut self, conversation: &str) {
        if !self.is_free() || self.check_fresh() {
            return;
        }
        let Some(agent) = self.agent().filter(|_| self.saved.on) else {
            return;
        };
        let key = Key {
            conversation: conversation.to_owned(),
            agent,
            account: self.account(agent),
            effort: effective_effort(self.saved.setup.pick(agent).effort.as_deref(), true),
        };
        let continues = self.saved.conversations.iter().any(|saved| {
            key.matches(saved) && saved.native_conversation_id.is_some() && !saved.retired
        });
        if !per_turn(agent)
            && self.chat.conversation_id() == Some(conversation)
            && continues
            && self
                .process
                .as_ref()
                .is_none_or(|process| process.key != key)
        {
            self.process = None;
            self.sync_local_files();
            self.launch(key);
        }
    }

    fn heard(&mut self, heard: Vec<Heard>) {
        for heard in heard {
            match heard {
                Heard::Stopped(turn) => {
                    let running = self.turn.as_ref().map(|running| running.writing.turn());
                    if running == Some(turn.as_str()) {
                        self.stop();
                    }
                }
                Heard::Answered(item) => self.go_on(item),
            }
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some(check) = self.check.as_mut().filter(|check| check.files.is_none()) {
            check.files = Some(Err(Error::Refused(text!(
                "You stopped this message before Dosi received it."
            ))));
            return;
        }
        let Some(turn) = &mut self.turn else {
            self.chat.stop();
            return;
        };
        if std::mem::replace(&mut turn.stopping, true) {
            return;
        }
        self.chat.out.snapshot = true;
        if self.process.as_mut().is_some_and(Process::interrupt) {
            turn.ends_at = Some(Instant::now() + STOP_GRACE);
        } else if let Some(child) = self.process.as_ref().and_then(Process::child) {
            child.end();
        } else {
            // The agent got nothing yet.
            self.process = None;
            self.finish(false, None);
        }
    }

    pub(crate) fn unqueue(&mut self, id: &str) -> Result<()> {
        let before = self.queue.len();
        self.queue.retain(|(queued, _)| queued.id != id);
        if self.queue.len() < before {
            self.chat.out.snapshot = true;
            return Ok(());
        }
        self.chat.unqueue(id)
    }

    pub(crate) fn answer(&mut self, item: &str, choices: Vec<String>) -> Result<()> {
        if let Some(answered) = self.chat.answer(item, choices)? {
            self.go_on(answered);
        }
        Ok(())
    }

    /// The agent asks the person with buttons. The token proves that it is the agent of this turn.
    pub(crate) fn ask(
        &mut self,
        token: &str,
        question: String,
        options: Vec<String>,
        keys: Vec<String>,
        multiple: bool,
        session: Option<String>,
    ) -> Result<()> {
        let turn = self.turn.as_ref().filter(|turn| !turn.stopping);
        let turn = turn.filter(|_| token == self.token).ok_or_else(|| {
            Error::Invalid(
                "Only Dosi in the Kodosi app asks with buttons. Ask in your answer.".to_owned(),
            )
        })?;
        let conversation = self
            .chat
            .conversation_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        let question = DosiBody::Question {
            question,
            options,
            keys,
            multiple,
            terminal: session,
            answer: None,
        };
        let item = turn.writing.push(conversation, question);
        self.chat.out.item(&item);
        self.chat.write(item);
        Ok(())
    }

    pub(crate) fn renew(&mut self) -> Result<()> {
        self.chat.renew()?;
        self.replaced();
        Ok(())
    }

    fn replaced(&mut self) {
        self.quiet();
        let reason = text!("This message was not sent to the new conversation.");
        self.fail_queued(&reason);
    }

    fn fail_queued(&mut self, reason: &Text) {
        let queued = self.queue.drain(..).map(|(message, _)| message);
        self.chat.fail_queued(queued, reason);
    }

    pub(crate) fn turn_on(&mut self, on: bool) {
        if self.saved.on == on {
            return;
        }
        self.saved.on = on;
        self.save();
        if !on {
            self.transcript = None;
            self.fail_queued(&off_here());
            self.notes.clear();
            self.wake = false;
            if self.turn.is_some() {
                self.stop();
            }
            self.chat.close_own_questions();
        }
        self.chat.out.snapshot = true;
    }

    pub(crate) fn configure(&mut self, change: &AgentChoiceChange) -> Result<()> {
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
            self.renew_agent();
        }
        self.save();
        self.look_for_agents();
        self.chat.out.snapshot = true;
        Ok(())
    }

    /// The agent learns its instructions and settings only when it starts.
    fn renew_agent(&mut self) {
        match &mut self.process {
            Some(process) if self.turn.is_some() => process.outdated = true,
            _ => self.process = None,
        }
    }

    pub(crate) fn meeting_folder(&mut self) -> Result<PathBuf> {
        self.agent_here(off_here())?;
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

    pub(crate) fn retry_now(&mut self) {
        self.check_fresh();
        self.chat.retry_now();
    }

    pub(crate) fn check_fresh(&mut self) -> bool {
        self.retire_at(conversation::now())
    }

    /// After a night or a long silence the next turn starts a new conversation of the agent.
    fn retire_at(&mut self, now: i64) -> bool {
        if self.turn.is_some() || !self.saved.on || self.chat.remote().is_some() {
            return false;
        }
        let Some(chat) = self.chat.conversation_id() else {
            return false;
        };
        let mut saved = self.saved.conversations.iter();
        if !saved.any(|saved| saved.conversation == chat && saved.retired) {
            let work = self.saved.last_turn(chat);
            if work.is_none_or(|work| !work.expired(now)) {
                return false;
            }
            for saved in &mut self.saved.conversations {
                if saved.conversation == chat {
                    saved.last_turn = None;
                    saved.retired = true;
                }
            }
            self.save();
        }
        self.process = None;
        true
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(child) = self.process.take().as_ref().and_then(Process::child) {
            child.end_now();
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
    let catalog = launcher.known_catalog(false).await;
    let account = match find(&catalog) {
        Ok(account) => account,
        Err(_) => find(&launcher.known_catalog(true).await)?,
    };
    agents::runner(shell, home, agent, &account)
        .await
        .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))
}

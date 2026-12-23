//! The chat of a session. One task owns it. The link of the agent, the people who look at it and
//! the runtime hand it steps, which run one at a time in the order they arrive.

use std::{
    collections::{HashMap, VecDeque},
    future::ready,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_util::sync::DropGuard;

use super::{
    ChatAnswer, ChatBody, ChatFrame, ChatPerson, ChatRequest, MOST_MESSAGE, MOST_QUEUED,
    agent::{self, Agent, Route, Stop},
    mention::{Message, Peer, Peers},
    message::{Kept, has_files},
    pictures::Cache,
    state::Chat,
    viewer::{Pictures, Viewer, encoded},
};
use crate::{
    Error,
    agents::PlanReading,
    canvas::PipeEnds,
    terminal::{AgentRuns, Attached, ChatAgent, TerminalFace},
    text::Text,
};

const STEPS: usize = 256;
const SILENCE: Duration = Duration::from_secs(45);
const TEXT_PACE: Duration = Duration::from_millis(66);
const GRACE: Duration = Duration::from_secs(3);
const MOST_DECISIONS: usize = 32;
const MOST_TAKEN: usize = 64;
const MOST_RETIRED_LINKS: usize = 16;

/// What the room does with its own state. Only a message waits in it, until its files are kept, so
/// that the messages after it stay behind it.
type Step = Box<dyn for<'a> FnOnce(&'a mut Room) -> BoxFuture<'a, ()> + Send>;

#[derive(Clone)]
pub(crate) struct ChatHandle {
    steps: mpsc::Sender<Step>,
    linked: watch::Receiver<Option<ChatAgent>>,
    plan: watch::Receiver<Option<PlanReading>>,
}

/// Reaches the chat as long as its session keeps it.
#[derive(Clone)]
pub(super) struct WeakChat {
    steps: mpsc::WeakSender<Step>,
    linked: watch::Receiver<Option<ChatAgent>>,
    plan: watch::Receiver<Option<PlanReading>>,
}

impl WeakChat {
    pub(super) fn upgrade(&self) -> Option<ChatHandle> {
        Some(ChatHandle {
            steps: self.steps.upgrade()?,
            linked: self.linked.clone(),
            plan: self.plan.clone(),
        })
    }

    pub(super) async fn ended(&self) {
        drop(self.linked.clone().wait_for(|_| false).await);
    }
}

fn now(work: impl FnOnce(&mut Room) + Send + 'static) -> Step {
    Box::new(|room| {
        work(room);
        Box::pin(ready(()))
    })
}

/// For the session and the runtime.
impl ChatHandle {
    pub(super) fn spawn(
        id: String,
        peers: Option<watch::Receiver<Peers>>,
        files: Option<PathBuf>,
        pictures: Option<Arc<Cache>>,
    ) -> Self {
        let (steps, waiting) = mpsc::channel(STEPS);
        let (linked, linking) = watch::channel(None);
        let (plan, planning) = watch::channel(None);
        let handle = Self {
            steps,
            linked: linking,
            plan: planning,
        };
        let home = kodosi_os::fs::home_dir().ok();
        let mut room = Room {
            id,
            peers,
            files,
            pictures,
            handle: handle.downgrade(),
            linked,
            plan,
            chat: Chat::at_home(home.and_then(|home| home.into_os_string().into_string().ok())),
            agent: None,
            link: None,
            retired: VecDeque::new(),
            process_session: None,
            opens: None,
            shown: None,
            told: Instant::now(),
            text_due: None,
            stop: None,
            waits: HashMap::new(),
            decisions: HashMap::new(),
            viewers: HashMap::new(),
            made: 0,
            taken: VecDeque::new(),
            resume: None,
        };
        room.know_peers();
        tokio::spawn(room.run(waiting));
        handle
    }

    pub(super) fn downgrade(&self) -> WeakChat {
        WeakChat {
            steps: self.steps.downgrade(),
            linked: self.linked.clone(),
            plan: self.plan.clone(),
        }
    }

    async fn step(&self, work: impl FnOnce(&mut Room) + Send + 'static) {
        drop(self.steps.send(now(work)).await);
    }

    async fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Room) -> T + Send + 'static,
    ) -> Option<T> {
        let (reply, answer) = oneshot::channel();
        self.step(move |room| drop(reply.send(work(room)))).await;
        answer.await.ok()
    }

    /// Drops the guard as soon as a person writes to the agent.
    pub(crate) fn await_resume(&self, guard: DropGuard) -> crate::Result<()> {
        let kept = self
            .steps
            .try_send(now(move |room| room.resume = Some(guard)));
        kept.map_err(|_| Error::Busy)
    }

    pub(crate) fn linked(&self) -> watch::Receiver<Option<ChatAgent>> {
        self.linked.clone()
    }

    pub(crate) fn app_plan(&self) -> Option<PlanReading> {
        self.plan.borrow().clone()
    }

    pub(crate) fn forget_app_plan(&self) {
        drop(self.steps.try_send(now(|room| {
            room.plan.send_replace(None);
        })));
    }

    pub(crate) async fn conversation(&self) -> Option<String> {
        self.ask(|room| room.linked_agent()?.conversation().map(str::to_owned))
            .await?
    }

    /// What `canvas_files` needs to reach the conversation that the chat shows now.
    pub(crate) async fn canvas_link(&self) -> Option<String> {
        self.ask(|room| {
            room.linked_agent()
                .map(|_| room.chat.destination().to_owned())
        })
        .await?
    }

    pub(crate) async fn canvas_files(&self, link: String, files: Vec<(String, String)>) {
        self.step(move |room| room.canvas_files(&link, files)).await;
    }

    pub(crate) async fn app_conversation(&self) -> Option<String> {
        self.ask(|room| room.shown.clone()).await?
    }

    /// Hands this agent, and no other, a text that it reads as it is.
    pub(crate) async fn prompt(
        &self,
        agent: crate::agents::Agent,
        text: String,
    ) -> crate::Result<()> {
        let sent = self.ask(move |room| room.prompt(None, &text, agent)).await;
        sent.ok_or(Error::Stopped)?.map_err(Error::Text)
    }

    #[cfg(unix)]
    pub(crate) async fn runs_in(&self, process_session: u32) {
        self.step(move |room| room.process_session = Some(process_session))
            .await;
    }

    pub(crate) async fn opens_in(&self, agent: Option<&'static str>) {
        self.step(move |room| room.opens = agent).await;
    }

    /// Has the agent take a command that changes how it works. `false` when only its terminal can.
    pub(crate) async fn change(&self, line: String) -> bool {
        self.ask(move |room| room.change(&line)).await == Some(true)
    }

    pub(crate) async fn attach(&self, id: String, name: String) -> Result<PipeEnds, Text> {
        self.ask(move |room| room.attach(ChatPerson { id, name }))
            .await
            .ok_or_else(|| text!("The session of this chat closed."))
    }
}

/// For the people who look at it.
impl ChatHandle {
    pub(super) async fn request(
        &self,
        viewer: u64,
        request: ChatRequest,
        attached: Result<Attached, Text>,
    ) {
        let step: Step = match request {
            ChatRequest::Send { .. } => {
                Box::new(move |room| Box::pin(room.send(viewer, request, attached)))
            }
            _ => now(move |room| room.request(viewer, request)),
        };
        drop(self.steps.send(step).await);
    }

    pub(super) async fn leave(&self, viewer: u64) {
        self.step(move |room| drop(room.viewers.remove(&viewer)))
            .await;
    }
}

/// For the link of an agent. A link names itself, because the chat follows one at a time.
impl ChatHandle {
    /// Takes a batch of events. `false` when the chat does not follow this link.
    pub(super) async fn hear(
        &self,
        link: String,
        batch: u64,
        events: Vec<Value>,
        process_session: Option<u32>,
    ) -> bool {
        self.ask(move |room| room.hear(link, batch, &events, process_session))
            .await
            == Some(true)
    }

    /// Gives the commands for the agent once there are some, or drops the sender when another
    /// link took over.
    pub(super) async fn next(&self, link: String) -> oneshot::Receiver<Vec<Value>> {
        let (poll, next) = oneshot::channel();
        self.step(move |room| {
            if let Some(link) = room.heard_from(&link) {
                link.poll = Some(poll);
            }
        })
        .await;
        next
    }

    /// Gives what the agent hears to a question, or drops the sender when the question is closed.
    pub(super) async fn decision(&self, link: String, ask: String) -> oneshot::Receiver<Value> {
        let (waits, decision) = oneshot::channel();
        self.step(move |room| {
            if room.heard_from(&link).is_some() {
                room.wait_for(ask, waits);
            }
        })
        .await;
        decision
    }

    pub(super) async fn gone(&self, link: String) {
        self.step(move |room| {
            if let Some(link) = room.link.as_mut().filter(|known| known.id == link) {
                link.gone = Some(Instant::now());
            }
        })
        .await;
    }

    /// The conversation and the plan that the agent's own app shows in the terminal.
    pub(super) async fn shows(
        &self,
        conversation: Option<String>,
        plan: Option<PlanReading>,
        process_session: Option<u32>,
    ) {
        self.step(move |room| {
            if room.from_own_terminal(process_session) {
                room.shown = conversation;
                room.plan.send_replace(plan);
            }
        })
        .await;
    }
}

/// The link that the chat follows, and what waits for it.
struct Link {
    id: String,
    batch: u64,
    /// It waits for commands, so it is there.
    poll: Option<oneshot::Sender<Vec<Value>>>,
    commands: Vec<Value>,
    seen: Instant,
    /// Its connection broke.
    gone: Option<Instant>,
}

/// A message that was taken, for when its sender asks again.
struct Taken {
    id: String,
    destination: String,
    conversation: u64,
}

struct Room {
    id: String,
    peers: Option<watch::Receiver<Peers>>,
    files: Option<PathBuf>,
    pictures: Option<Arc<Cache>>,
    handle: WeakChat,
    linked: watch::Sender<Option<ChatAgent>>,
    plan: watch::Sender<Option<PlanReading>>,
    chat: Chat,
    agent: Option<Box<dyn Agent>>,
    link: Option<Link>,
    retired: VecDeque<String>,
    process_session: Option<u32>,
    opens: Option<&'static str>,
    shown: Option<String>,
    told: Instant,
    text_due: Option<Instant>,
    /// The revision that the person saw who wants the turn to stop.
    stop: Option<u64>,
    waits: HashMap<String, oneshot::Sender<Value>>,
    decisions: HashMap<String, Value>,
    viewers: HashMap<u64, Viewer>,
    made: u64,
    taken: VecDeque<Taken>,
    resume: Option<DropGuard>,
}

impl Room {
    async fn run(mut self, mut steps: mpsc::Receiver<Step>) {
        loop {
            let (silent, text_due) = (self.silent_at(), self.text_due);
            let limits = self.chat.facts().limits.iter();
            let reset = limits
                .filter_map(|limit| limit.resets_at_ms)
                .min()
                .and_then(|ms| {
                    let left = ms.saturating_sub(crate::identity::now_ms());
                    Instant::now().checked_add(Duration::from_millis(left))
                });
            tokio::select! {
                step = steps.recv() => match step {
                    Some(step) => step(&mut self).await,
                    None => return,
                },
                () = let_go(self.link.as_mut()) => {}
                () = at(silent) => self.lose(),
                () = at(reset) => {
                    let now = crate::identity::now_ms();
                    self.chat.change_facts(|facts| facts.limits.retain(|limit| limit.active_at(now)));
                }
                () = at(text_due) => self.text_due = None,
                changed = changed(self.peers.as_mut()) => {
                    if changed { self.know_peers() } else { self.peers = None }
                }
            }
            self.tell();
        }
    }

    fn know_peers(&mut self) {
        let shown = self.peers().into_iter().map(|peer| peer.shown).collect();
        self.chat.set_peers(shown);
    }

    /// The other sessions with an agent.
    fn peers(&self) -> Vec<Peer> {
        let Some(peers) = &self.peers else {
            return Vec::new();
        };
        let peers = peers.borrow();
        let others = peers.iter().filter(|peer| peer.shown.terminal != self.id);
        others.cloned().collect()
    }

    fn silent_at(&self) -> Option<Instant> {
        self.linked_agent()?;
        let link = self.link.as_ref().filter(|link| link.poll.is_none())?;
        let silent = link.seen + SILENCE;
        Some(link.gone.map_or(silent, |gone| silent.min(gone + GRACE)))
    }

    fn linked_agent(&self) -> Option<&dyn Agent> {
        self.agent.as_deref().filter(|agent| agent.is_linked())
    }

    fn from_own_terminal(&self, process_session: Option<u32>) -> bool {
        let both = self.process_session.zip(process_session);
        both.is_none_or(|(own, sender)| own == sender)
    }

    fn hear(
        &mut self,
        link: String,
        batch: u64,
        events: &[Value],
        process_session: Option<u32>,
    ) -> bool {
        if !self.from_own_terminal(process_session) {
            return false;
        }
        if self.link.as_ref().is_none_or(|known| known.id != link)
            && !self.retired.contains(&link)
            && let Some(greeting) = events.iter().find(|event| event["k"] == "hello")
        {
            self.follow(link.clone(), greeting);
        }
        let Some(link) = self.heard_from(&link) else {
            return false;
        };
        if batch <= link.batch {
            return true;
        }
        link.batch = batch;
        for event in events {
            let closed = self
                .agent
                .as_mut()
                .map_or_default(|agent| agent.apply(&mut self.chat, event));
            self.close(closed);
        }
        if self.linked_agent().is_none() {
            self.retire_link();
        } else if self.chat.has_reset() {
            self.forget_commands();
        }
        true
    }

    fn follow(&mut self, link: String, greeting: &Value) {
        let name = greeting["agent"].as_str().unwrap_or_default();
        let known = self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.name() == name);
        let other = agent::named(name).filter(|_| !known);
        if !known && other.is_none() {
            return;
        }
        if self.link.is_some() {
            self.lose();
            self.retire_link();
        }
        if let Some(other) = other {
            self.chat.return_pending();
            self.chat.reset();
            self.chat.set_commands([]);
            self.chat.set_settings([]);
            self.agent = Some(other);
        } else if let Some(agent) = &mut self.agent {
            agent.relinked(&mut self.chat);
        }
        self.link = Some(Link {
            id: link,
            batch: 0,
            seen: Instant::now(),
            gone: None,
            poll: None,
            commands: Vec::new(),
        });
    }

    /// The link, if the chat follows the one with this name. It is there then.
    fn heard_from(&mut self, id: &str) -> Option<&mut Link> {
        let link = self.link.as_mut().filter(|link| link.id == id)?;
        link.seen = Instant::now();
        link.gone = None;
        if let Some(agent) = &mut self.agent {
            agent.back(&mut self.chat);
        }
        Some(link)
    }

    fn lose(&mut self) {
        let closed = self
            .agent
            .as_mut()
            .map_or_default(|agent| agent.lost(&mut self.chat));
        self.close(closed);
    }

    fn retire_link(&mut self) {
        if let Some(link) = self.link.take() {
            if self.retired.len() == MOST_RETIRED_LINKS {
                self.retired.pop_front();
            }
            self.retired.push_back(link.id);
        }
        self.forget_commands();
    }

    /// What was for the conversation before does not reach the next one.
    fn forget_commands(&mut self) {
        self.stop = None;
        self.decisions.clear();
        self.waits.clear();
        if let Some(link) = &mut self.link {
            link.commands.clear();
        }
    }

    fn close(&mut self, asks: Vec<String>) {
        for ask in asks {
            self.decisions.remove(&ask);
            self.waits.remove(&ask);
        }
    }

    fn wait_for(&mut self, ask: String, waits: oneshot::Sender<Value>) {
        if self.chat.asks().iter().any(|open| open.id == ask) {
            self.decisions.remove(&ask);
            self.waits.insert(ask, waits);
        } else if let Some(decision) = self.decisions.remove(&ask) {
            drop(waits.send(decision));
        }
    }

    fn canvas_files(&mut self, link: &str, files: Vec<(String, String)>) {
        if self.linked_agent().is_none() || self.chat.destination() != link {
            return;
        }
        for (key, name) in files {
            let is_shown = |body: &ChatBody| matches!(body, ChatBody::CanvasFile { key: shown, .. } if *shown == key);
            if !self.chat.items().iter().any(|item| is_shown(&item.body)) {
                let file = ChatBody::CanvasFile { key, name };
                self.chat.push(crate::identity::now_ms(), file);
            }
        }
    }

    fn change(&mut self, line: &str) -> bool {
        let agent = self.agent.as_mut().filter(|agent| agent.is_linked());
        let command = agent.and_then(|agent| agent.change(line));
        self.command(command)
    }

    /// Has a command wait for the link.
    fn command(&mut self, command: Option<Value>) -> bool {
        match (command, &mut self.link) {
            (Some(command), Some(link)) => {
                link.commands.push(command);
                true
            }
            _ => false,
        }
    }

    fn request(&mut self, viewer: u64, request: ChatRequest) {
        let Some(by) = self
            .viewers
            .get(&viewer)
            .map(|viewer| viewer.person.clone())
        else {
            return;
        };
        let current = |destination: &str| destination == self.chat.destination();
        match request {
            ChatRequest::HandOff {
                destination,
                terminal,
            } if current(&destination) => self.hand_off(by, &terminal),
            ChatRequest::Unqueue { id } => {
                if self.agent.as_ref().is_some_and(|agent| !agent.has(&id)) {
                    self.chat.unqueue(&id);
                }
            }
            ChatRequest::Answer { ask, answer } => self.answer(viewer, &by, ask, &answer),
            ChatRequest::Stop {
                destination,
                revision,
            } if current(&destination) => {
                self.resume = None;
                if self.chat.can_stop(revision) {
                    self.stop = Some(revision);
                }
            }
            ChatRequest::Settings { destination } if current(&destination) => {
                let agent = self.agent.as_mut();
                let command = agent.and_then(|agent| agent.settings(&mut self.chat));
                self.command(command);
            }
            ChatRequest::Set {
                destination,
                key,
                value,
            } if current(&destination) => {
                let agent = self.agent.as_mut();
                let command = agent.and_then(|agent| agent.set(&mut self.chat, &key, &value));
                self.command(command);
            }
            _ => {}
        }
    }

    /// Takes a message, and tells its sender whether it did. An app that lost its pipe sends it
    /// again, and then only hears so.
    async fn send(&mut self, viewer: u64, request: ChatRequest, attached: Result<Attached, Text>) {
        let ChatRequest::Send {
            destination,
            id,
            text,
            prompt_for,
            literal,
            ..
        } = request
        else {
            return;
        };
        let Some(source) = self.viewers.get(&viewer) else {
            return;
        };
        let by = source.person.clone();
        let Ok(receipt) = source.frames.clone().try_reserve_owned() else {
            self.viewers.remove(&viewer);
            return;
        };
        let current = destination == self.chat.destination();
        let known = self.taken.iter().find(|taken| taken.id == id).map(|taken| {
            taken.destination == destination
                || current && taken.conversation == self.chat.conversation
        });
        let taken = match (known, attached, prompt_for) {
            (Some(true), ..) => Ok(()),
            (None, attached, None) if !current => {
                let attached = attached.unwrap_or_default();
                self.keep_unsent(by, &text, attached, literal).await;
                Err(other_conversation())
            }
            (known, ..) if known.is_some() || !current => Err(other_conversation()),
            (_, Err(refusal), _) => Err(refusal),
            (_, Ok(attached), Some(_)) if has_files(&attached) => Err(no_files()),
            (_, Ok(_), Some(agent)) => self.prompt(Some(by), &text, agent),
            (_, Ok(attached), None) => self.message(by, &text, attached, literal).await,
        };
        if taken.is_ok() && known.is_none() {
            if self.taken.len() == MOST_TAKEN {
                self.taken.pop_front();
            }
            self.taken.push_back(Taken {
                id: id.clone(),
                destination: destination.clone(),
                conversation: self.chat.conversation,
            });
        }
        drop(receipt.send(encoded(&ChatFrame::Sent {
            id,
            destination,
            refusal: taken.err(),
        })));
    }

    /// How the agent takes this text, unless it takes none now.
    fn route(
        &self,
        text: &str,
        literal: bool,
        only: Option<crate::agents::Agent>,
    ) -> Result<Route, Text> {
        let agent = self
            .linked_agent()
            .filter(|agent| only.is_none_or(|only| only.name() == agent.name()))
            .ok_or_else(|| {
                text!("The agent takes no messages now. Send it again once it is back.")
            })?;
        if self.chat.is_full() {
            return Err(full());
        }
        agent.route(text, literal)
    }

    /// A person wrote, so what waited for that goes on.
    fn wrote(&mut self) {
        self.resume = None;
        if let Some(agent) = &mut self.agent {
            agent.retry();
        }
    }

    fn prompt(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        agent: crate::agents::Agent,
    ) -> Result<(), Text> {
        self.route(text, true, Some(agent))?;
        if text.trim().is_empty() || text.len() > MOST_MESSAGE {
            return Err(text!("The text is empty or too long."));
        }
        self.chat.queue_prompt(text, by).ok_or_else(full)?;
        self.wrote();
        Ok(())
    }

    async fn message(
        &mut self,
        by: ChatPerson,
        text: &str,
        attached: Attached,
        literal: bool,
    ) -> Result<(), Text> {
        let route = self.route(text, literal, None)?;
        if route != Route::Message && has_files(&attached) {
            return Err(no_files());
        }
        if let Some(id) = self.enqueue(by, text, attached, literal).await? {
            if route == Route::Terminal {
                self.chat.in_terminal(&id);
            }
            self.wrote();
        }
        Ok(())
    }

    /// The app has already moved on to the new conversation, so the chat shows the message with
    /// the others that were waiting when the old one ended.
    async fn keep_unsent(&mut self, by: ChatPerson, text: &str, attached: Attached, literal: bool) {
        if self.chat.is_full() {
            return;
        }
        let mut kept = self.enqueue(by.clone(), text, attached, literal).await;
        if kept.is_err() {
            // The words still count when their files cannot be kept.
            kept = self.enqueue(by, text, Attached::default(), literal).await;
        }
        if let Ok(Some(id)) = kept {
            self.chat
                .return_message(&id, other_conversation().to_string());
        }
    }

    async fn enqueue(
        &mut self,
        by: ChatPerson,
        text: &str,
        attached: Attached,
        literal: bool,
    ) -> Result<Option<String>, Text> {
        let kept = Kept::new(self.files.clone(), text, attached).await?;
        if kept.is_empty() {
            return Ok(None);
        }
        for (name, size) in kept.sizes {
            self.chat.know_size(name, size);
        }
        let message = if literal {
            Message::from(kept.text)
        } else {
            Message::naming(kept.text, &self.peers())
        };
        self.chat
            .enqueue(
                message.with_files(&kept.files),
                Some(by),
                kept.pictures,
                literal,
            )
            .map(Some)
            .ok_or_else(full)
    }

    fn hand_off(&mut self, by: ChatPerson, terminal: &str) {
        self.resume = None;
        let mut peers = self.peers().into_iter();
        if let Some(peer) = peers.find(|peer| peer.shown.terminal == terminal)
            && self.linked_agent().is_some()
            && self
                .chat
                .queue(Message::handing(&peer), Some(by), Vec::new())
                .is_some()
        {
            self.wrote();
        }
    }

    fn answer(&mut self, viewer: u64, by: &ChatPerson, ask: String, answer: &ChatAnswer) {
        self.resume = None;
        let (Some(agent), Some(native)) = (
            &mut self.agent,
            self.chat.provider_ask(&ask, answer).map(str::to_owned),
        ) else {
            return;
        };
        if let Some(decision) = agent.decision(&mut self.chat, &native, answer, Some(by)) {
            self.decide(native, decision);
        } else if let Some(source) = self.viewers.get(&viewer)
            && !source.show(encoded(&ChatFrame::AnswerRejected(ask)))
        {
            self.viewers.remove(&viewer);
        }
    }

    fn stop_if_current(&mut self) {
        let Some(revision) = self.stop else { return };
        if !self.chat.can_stop(revision) {
            self.stop = None;
            return;
        }
        let listens = self.link.as_ref().is_some_and(Link::listens);
        if self.chat.asks().is_empty() && !listens {
            return;
        }
        self.stop = None;
        let Some(agent) = &mut self.agent else { return };
        match agent.stop(&mut self.chat) {
            Stop::Decisions(decisions) => {
                for (ask, decision) in decisions {
                    self.decide(ask, decision);
                }
            }
            Stop::Command(command) => {
                self.command(Some(command));
            }
            Stop::Nothing => {}
        }
    }

    fn decide(&mut self, ask: String, decision: Value) {
        let waits = self
            .agent
            .as_mut()
            .is_some_and(|agent| agent.answered(&mut self.chat, &ask, &decision));
        if !waits {
            return;
        }
        let unheard = match self.waits.remove(&ask) {
            Some(wait) => wait.send(decision).err(),
            None => Some(decision),
        };
        if let Some(decision) = unheard
            && self.decisions.len() < MOST_DECISIONS
        {
            self.decisions.insert(ask, decision);
        }
    }

    fn attach(&mut self, person: ChatPerson) -> PipeEnds {
        self.publish();
        self.made += 1;
        let pictures = Pictures {
            shown: self.pictures.clone(),
            sent: self.files.clone(),
        };
        let first = ChatFrame::Snapshot(Box::new(self.chat.snapshot()));
        let room = self.handle.clone();
        let (viewer, ends) = Viewer::open(self.made, person, &first, room, pictures);
        self.viewers.insert(self.made, viewer);
        ends
    }

    fn publish(&mut self) {
        self.text_due = None;
        let Some(update) = self.chat.take() else {
            return;
        };
        self.told = Instant::now();
        if !self.viewers.is_empty() {
            let frame = encoded(&ChatFrame::Update(update));
            self.viewers.retain(|_, viewer| viewer.show(frame.clone()));
        }
    }

    /// Tells the agent, the session and the viewers what follows from the last step.
    fn tell(&mut self) {
        self.stop_if_current();
        if let Some(link) = &mut self.link
            && link.listens()
        {
            if let Some(agent) = &mut self.agent {
                link.commands.extend(agent.commands(&mut self.chat));
            }
            link.give();
        }
        let linked = self
            .agent
            .as_deref()
            .filter(|agent| agent.can_show_chat())
            .map(|agent| ChatAgent {
                face: if self.opens == Some(agent.name()) {
                    TerminalFace::Chat
                } else {
                    agent.works_in()
                },
                helpers: self.chat.activity().helper_count(),
                runs: runs(agent, &self.chat),
                plan: agent.plan(),
            });
        self.linked.send_if_modified(|current| {
            let changed = *current != linked;
            *current = linked;
            changed
        });
        let next = self.told + TEXT_PACE;
        if self.chat.only_grew() && !self.viewers.is_empty() && Instant::now() < next {
            self.text_due = Some(next);
        } else {
            self.publish();
        }
    }
}

impl Link {
    fn listens(&self) -> bool {
        self.poll.as_ref().is_some_and(|poll| !poll.is_closed())
    }

    fn give(&mut self) {
        if !self.commands.is_empty()
            && let Some(poll) = self.poll.take()
        {
            self.seen = Instant::now();
            let commands = std::mem::take(&mut self.commands);
            self.commands = poll.send(commands).err().unwrap_or_default();
        }
    }
}

/// Waits until the link does not wait for commands any more.
async fn let_go(link: Option<&mut Link>) {
    let Some(link) = link else {
        return std::future::pending().await;
    };
    match &mut link.poll {
        Some(poll) => poll.closed().await,
        None => std::future::pending().await,
    }
    link.poll = None;
    link.seen = Instant::now();
}

async fn at(time: Option<Instant>) {
    match time {
        Some(time) => tokio::time::sleep_until(time).await,
        None => std::future::pending().await,
    }
}

async fn changed(peers: Option<&mut watch::Receiver<Peers>>) -> bool {
    match peers {
        Some(peers) => peers.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

fn runs(agent: &dyn Agent, chat: &Chat) -> Option<AgentRuns> {
    let (model, context) = agent.runs(chat.facts())?;
    let agent = crate::agents::Agent::named(agent.name())?;
    Some(AgentRuns {
        agent,
        settings: agent.running(model, context)?,
    })
}

fn full() -> Text {
    text!(
        "There are {most} messages waiting. Remove one or wait for the agent to read one.",
        most = MOST_QUEUED,
    )
}

fn no_files() -> Text {
    text!("This command doesn't take attachments. Send them in a separate message.")
}

fn other_conversation() -> Text {
    text!("This message was not sent to the new conversation.")
}

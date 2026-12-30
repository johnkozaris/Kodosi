//! The chat of a session. One task owns it. The link of the agent, the people who look at it and
//! the runtime hand it steps, which run one at a time in the order they arrive.

mod answers;
mod handle;
mod message;
mod sending;
mod viewer;

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};

use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_util::sync::DropGuard;

use super::{
    agents::{self, Adapter},
    asks::Ask,
    mention::{Peer, Peers},
    pictures::Cache,
    state::{Chat, Doing},
};
use crate::{
    agents::{Agent, PlanReading, SessionFace},
    chat::{
        AgentRuns, Change, ChatAgent,
        facts::ChatNow,
        frames::{ChatFrame, ChatRequest},
        items::ChatPerson,
        questions::{AskBody, ChatAnswer},
    },
    clock::until,
    pipe::PipeEnds,
};

use answers::Awaited;
use handle::Step;
use sending::Taken;
use viewer::{Pictures, Viewer, encoded};

pub(crate) use handle::ChatHandle;
pub(super) use handle::WeakChat;

const STEPS: usize = 256;
const SILENCE: Duration = Duration::from_secs(45);
const TEXT_PACE: Duration = Duration::from_millis(66);
const GRACE: Duration = Duration::from_secs(3);
const MOST_TAKEN: usize = 1024;
const MOST_RETIRED_LINKS: usize = 16;
/// The terminal shows a question at about the time when the link tells the chat of it, and closes it at
/// about the time when the agent hears the answer. What stays longer, only the terminal can answer.
const ASKED_BY_BOTH: Duration = Duration::from_secs(2);
/// The name of the question that only the terminal shows.
const IN_TERMINAL: &str = "terminal";

/// Asks the terminal to press a key for this agent.
pub(crate) struct Press {
    pub(crate) agent: Agent,
    pub(crate) key: Key,
    /// Hears whether it goes in.
    pub(crate) pressed: oneshot::Sender<bool>,
}

pub(crate) enum Key {
    /// Sends the words that the link of the agent put into its composer.
    Enter,
    /// Closes what a command of the chat opened.
    Escape,
    /// Closes a question that got its answer in the chat, while the screen still shows it.
    Answered,
}

/// The link that the chat follows, and what waits for it.
struct Link {
    id: String,
    batch: u64,
    /// More of an earlier conversation comes.
    past: bool,
    /// It waits for commands, so it is there.
    poll: Option<oneshot::Sender<Vec<Value>>>,
    commands: Vec<Value>,
    seen: Instant,
    /// Its connection broke.
    gone: Option<Instant>,
}

/// The turn that a person wants to stop.
enum Stop {
    /// The one that they saw in this revision.
    Seen(u64),
    /// The one about this message. The agent can still be about to read it.
    About(String),
}

struct Room {
    id: String,
    peers: Option<watch::Receiver<Peers>>,
    pictures: Option<Arc<Cache>>,
    handle: WeakChat,
    linked: watch::Sender<Option<ChatAgent>>,
    plan: watch::Sender<Option<PlanReading>>,
    chat: Chat,
    agent: Option<Box<dyn Adapter>>,
    link: Option<Link>,
    retired: VecDeque<String>,
    process_session: Option<u32>,
    keys: Option<mpsc::Sender<Press>>,
    /// Whether the program in front of the terminal waits for a person.
    waits: Option<watch::Receiver<bool>>,
    /// Since when it waits for something that the chat does not know.
    waits_since: Option<Instant>,
    opens: Option<Agent>,
    shown: Option<String>,
    told: Instant,
    text_due: Option<Instant>,
    stop: Option<Stop>,
    /// Hears what becomes of the change that went to the agent last.
    changing: Option<oneshot::Sender<Change>>,
    viewers: HashMap<u64, Viewer>,
    made: u64,
    taken: VecDeque<Taken>,
    awaited: Vec<Awaited>,
    resume: Option<DropGuard>,
}

impl Room {
    async fn run(mut self, mut steps: mpsc::Receiver<Step>) {
        loop {
            let (silent, text_due) = (self.silent_at(), self.text_due);
            let unknown = self.waits_since.map(|since| since + ASKED_BY_BOTH);
            let limits = self.chat.facts().limits.iter();
            let reset = limits
                .filter_map(|limit| limit.resets_at_ms)
                .min()
                .and_then(|ms| {
                    let left = ms.saturating_sub(crate::clock::now_ms());
                    Instant::now().checked_add(Duration::from_millis(left))
                });
            tokio::select! {
                step = steps.recv() => match step {
                    Some(step) => step(&mut self).await,
                    None => return,
                },
                () = let_go(self.link.as_mut()) => {}
                () = until(silent) => self.lose(),
                () = until(reset) => {
                    let now = crate::clock::now_ms();
                    self.chat.change_facts(|facts| facts.limits.retain(|limit| limit.active_at(now)));
                }
                () = until(text_due) => self.text_due = None,
                () = until(unknown) => {}
                changed = changed(self.peers.as_mut()) => {
                    if changed { self.know_peers() } else { self.peers = None }
                }
                changed = changed(self.waits.as_mut()) => {
                    if !changed { self.waits = None }
                }
            }
            self.tell();
        }
    }

    fn know_peers(&mut self) {
        let shown = self.peers().into_iter().map(|peer| peer.shown).collect();
        self.chat.peers = shown;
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

    fn linked_agent(&self) -> Option<&dyn Adapter> {
        self.agent.as_deref().filter(|_| self.chat.linked)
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
        link.past = events.last().is_some_and(|event| event["more"] == true);
        let destination = self.chat.destination().to_owned();
        for event in events {
            if let Some(agent) = &mut self.agent {
                agent.apply(&mut self.chat, event);
                self.chat.does(agent.does());
            }
        }
        if !self.chat.linked {
            self.retire_link();
        } else if self.chat.destination() != destination {
            self.forget_commands();
        }
        true
    }

    fn follow(&mut self, link: String, greeting: &Value) {
        let Some(kind) = greeting["agent"].as_str().and_then(Agent::named) else {
            return;
        };
        let known = self
            .agent
            .as_ref()
            .is_some_and(|agent| agent.kind() == kind);
        let other = agents::adapter(kind).filter(|_| !known);
        if !known && other.is_none() {
            return;
        }
        if self.link.is_some() {
            self.lose();
            self.retire_link();
        }
        if let Some(other) = other {
            self.chat.return_messages();
            self.chat.reset();
            self.chat.set_commands([]);
            self.chat.set_settings([]);
            self.agent = Some(other);
        } else if let Some(agent) = &mut self.agent {
            agent.relinked();
        }
        self.link = Some(Link {
            id: link,
            batch: 0,
            past: false,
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
        if let Some(agent) = &mut self.agent {
            agent.lost(&mut self.chat);
        }
    }

    fn retire_link(&mut self) {
        self.changing = None;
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
        self.chat.asks.forget_answers();
        if let Some(link) = &mut self.link {
            link.commands.clear();
        }
    }

    fn canvas_files(&mut self, link: &str, files: Vec<(String, String)>) {
        if self.linked_agent().is_none() || self.chat.destination() != link {
            return;
        }
        for (key, name) in files {
            self.chat.showed(key, name);
        }
    }

    /// Gives the agent a line that changes how it works, and what hears of the outcome. Nothing when
    /// only its terminal takes the line.
    fn change(&mut self, line: &str) -> Option<oneshot::Receiver<Change>> {
        let agent = self.agent.as_mut().filter(|_| self.chat.linked);
        let commands = agent.map_or_default(|agent| agent.change(line));
        if commands.is_empty() {
            return None;
        }
        self.command(commands);
        let (changing, outcome) = oneshot::channel();
        self.changing = Some(changing);
        Some(outcome)
    }

    /// Has commands wait for the link.
    fn command(&mut self, commands: impl IntoIterator<Item = Value>) {
        if let Some(link) = &mut self.link {
            link.commands.extend(commands);
        }
    }

    fn request(&mut self, viewer: u64, request: ChatRequest) {
        let Some(viewing) = self.viewers.get(&viewer) else {
            return;
        };
        let by = viewing.visitor.clone();
        let current = |destination: &str| destination == self.chat.destination();
        match request {
            ChatRequest::HandOff {
                destination,
                terminal,
            } if current(&destination) => self.hand_off(by, &terminal),
            ChatRequest::AwaitAnswer { id } => self.await_answer(viewer, id),
            ChatRequest::Unqueue { id } => self.take_back(&id),
            ChatRequest::LetGo { id } => self.let_go(viewer, id),
            ChatRequest::Answer { ask, answer } => {
                self.answer(viewer, by.as_ref(), ask, &answer);
            }
            ChatRequest::Stop {
                destination,
                revision,
            } if current(&destination) => {
                self.resume = None;
                if self.chat.can_stop(revision) {
                    self.stop = Some(Stop::Seen(revision));
                }
            }
            ChatRequest::Settings { destination } if current(&destination) => {
                let agent = self.agent.as_mut().filter(|_| self.chat.linked);
                let command = agent.and_then(|agent| agent.settings(&mut self.chat));
                self.command(command);
            }
            ChatRequest::Set {
                destination,
                key,
                value,
            } if current(&destination) => {
                let agent = self.agent.as_mut().filter(|_| self.chat.linked);
                let command = agent.and_then(|agent| agent.set(&mut self.chat, &key, &value));
                self.command(command);
            }
            _ => {}
        }
    }

    /// Takes back a message that the agent does not have, or closes what a command opened in the
    /// terminal. There an Escape would answer an open question.
    fn take_back(&mut self, name: &str) {
        if !self.chat.queue.is_out(name) {
            self.chat.queue.remove(name);
        } else if self.chat.asks.is_empty()
            && let Some(agent) = &mut self.agent
            && agent.closes(&mut self.chat, name)
        {
            self.press(Key::Escape);
        }
    }

    /// Has the terminal press a key for the agent, and gives what hears whether it goes in.
    fn press(&self, key: Key) -> Option<oneshot::Receiver<bool>> {
        let agent = self.linked_agent()?.kind();
        let (pressed, hears) = oneshot::channel();
        let press = Press {
            agent,
            key,
            pressed,
        };
        self.keys.as_ref()?.try_send(press).ok()?;
        Some(hears)
    }

    fn answer(&mut self, viewer: u64, by: Option<&ChatPerson>, ask: String, answer: &ChatAnswer) {
        self.resume = None;
        if self.chat.answer(&ask, answer, by) == Some(false)
            && let Some(source) = self.viewers.get(&viewer)
            && !source.show(encoded(&ChatFrame::AnswerRejected(ask)))
        {
            self.viewers.remove(&viewer);
        }
    }

    fn stop_if_current(&mut self) {
        let current = match &self.stop {
            Some(Stop::Seen(revision)) => self.chat.can_stop(*revision),
            Some(Stop::About(message)) => self.chat.is_about(message),
            None => return,
        };
        if !current {
            self.stop = None;
            return;
        }
        let listens = self.link.as_ref().is_some_and(Link::listens);
        if !self.chat.works() || self.chat.asks.is_empty() && !listens {
            return;
        }
        self.stop = None;
        let Some(agent) = &mut self.agent else { return };
        if self.chat.asks.is_empty() && agent.stops_by_key() {
            self.press(Key::Escape);
            return;
        }
        let command = agent.stop(&mut self.chat);
        self.command(command);
    }

    fn attach(&mut self, visitor: Option<ChatPerson>) -> PipeEnds {
        self.publish();
        self.made += 1;
        let pictures = Pictures {
            shown: self.pictures.clone(),
            sent: self.chat.files.clone(),
        };
        let first = ChatFrame::Snapshot(Box::new(self.chat.snapshot()));
        let room = self.handle.clone();
        let (viewer, ends) = Viewer::open(self.made, visitor, &first, room, pictures);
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
            self.viewers
                .retain(|_, viewer| !viewer.looks || viewer.show(frame.clone()));
        }
    }

    /// Sends the person to the terminal when the agent waits there for something that the chat does
    /// not know. Only while it works, because at rest it waits for the next message.
    fn ask_in_terminal(&mut self) {
        let waits = self.waits.as_ref().is_some_and(|waits| *waits.borrow());
        let agent = self.linked_agent();
        let works = agent.is_some_and(|agent| matches!(agent.does(), Doing::Works(_)));
        let known = self.chat.asks.iter().any(|ask| ask.id != IN_TERMINAL);
        if !waits || !works || known {
            self.waits_since = None;
            self.chat.close_asks(|ask| ask.id == IN_TERMINAL);
        } else if self.chat.asks.is_empty() {
            let since = *self.waits_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= ASKED_BY_BOTH {
                self.waits_since = None;
                let ask = Ask::new(IN_TERMINAL, "", None, AskBody::Terminal);
                self.chat.ask(ask);
            }
        }
    }

    /// Tells the agent, the session and the viewers what follows from the last step.
    fn tell(&mut self) {
        self.stop_if_current();
        self.ask_in_terminal();
        if let (Some(link), Some(agent)) = (&mut self.link, &mut self.agent)
            && self.chat.linked
            && link.listens()
        {
            link.commands.extend(agent.commands(&mut self.chat));
            link.give();
        }
        if let Some(agent) = &self.agent {
            self.chat.does(agent.does());
        }
        let linked = self
            .linked_agent()
            .filter(|agent| agent.can_show_chat())
            .map(|agent| ChatAgent {
                face: if self.opens == Some(agent.kind()) {
                    SessionFace::Chat
                } else {
                    agent.works_in()
                },
                helpers: u8::try_from(self.chat.helpers().0.len()).unwrap_or(u8::MAX),
                runs: runs(agent, &self.chat),
                plan: agent.plan(),
                asks: matches!(agent.does(), Doing::Rests) && !self.chat.asks.is_empty(),
                compacts: matches!(agent.does(), Doing::Works(Some(ChatNow::Compacting))),
            });
        self.linked.send_if_modified(|current| {
            let changed = *current != linked;
            *current = linked;
            changed
        });
        let agent = self.agent.as_mut();
        if agent.is_some_and(|agent| agent.leaves_question(&self.chat)) {
            self.press(Key::Answered);
        }
        self.tell_answers();
        // The session has heard by now how the agent works.
        if self.changing.is_some()
            && let Some(change) = self.agent.as_mut().and_then(|agent| agent.changed())
            && let Some(changing) = self.changing.take()
        {
            drop(changing.send(change));
        }
        let next = self.told + TEXT_PACE;
        if self.link.as_ref().is_some_and(|link| link.past) {
            // The viewers get it in one piece, without the steps that leave again at once.
            self.chat.trim();
        } else if self.chat.only_grew() && !self.viewers.is_empty() && Instant::now() < next {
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

async fn changed<T>(watched: Option<&mut watch::Receiver<T>>) -> bool {
    match watched {
        Some(watched) => watched.changed().await.is_ok(),
        None => std::future::pending().await,
    }
}

fn runs(adapter: &dyn Adapter, chat: &Chat) -> Option<AgentRuns> {
    let agent = adapter.kind();
    let settings = agent.running(adapter.runs(chat.facts()))?;
    Some(AgentRuns { agent, settings })
}

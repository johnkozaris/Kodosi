//! How the session, the people who look at it and the link of an agent reach the chat.

use std::{
    collections::{HashMap, VecDeque},
    future::ready,
    path::PathBuf,
    sync::Arc,
};

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_util::sync::DropGuard;

use super::{Key, Press, Room, STEPS};
use crate::{
    Error,
    agents::{Agent, AgentSettings, PlanReading},
    chat::{
        Change, ChatAgent,
        frames::ChatRequest,
        host::{agents::Adapter, mention::Peers, pictures::Cache, senders::Senders, state::Chat},
        items::ChatPerson,
    },
    files::Attached,
    pipe::PipeEnds,
    text::Text,
};

/// What the room does with its own state. Only a message waits in it, until its files are kept, so
/// that the messages after it stay behind it.
pub(super) type Step = Box<dyn for<'a> FnOnce(&'a mut Room) -> BoxFuture<'a, ()> + Send>;

#[derive(Clone)]
pub(crate) struct ChatHandle {
    steps: mpsc::Sender<Step>,
    linked: watch::Receiver<Option<ChatAgent>>,
    plan: watch::Receiver<Option<PlanReading>>,
}

/// Reaches the chat as long as its session keeps it.
#[derive(Clone)]
pub(in crate::chat::host) struct WeakChat {
    steps: mpsc::WeakSender<Step>,
    linked: watch::Receiver<Option<ChatAgent>>,
    plan: watch::Receiver<Option<PlanReading>>,
}

impl WeakChat {
    pub(in crate::chat::host) fn upgrade(&self) -> Option<ChatHandle> {
        Some(ChatHandle {
            steps: self.steps.upgrade()?,
            linked: self.linked.clone(),
            plan: self.plan.clone(),
        })
    }

    pub(in crate::chat::host) async fn ended(&self) {
        drop(self.linked.clone().wait_for(|_| false).await);
    }
}

pub(super) fn now(work: impl FnOnce(&mut Room) + Send + 'static) -> Step {
    Box::new(|room| {
        work(room);
        Box::pin(ready(()))
    })
}

/// For the session and the runtime.
impl ChatHandle {
    pub(in crate::chat::host) fn spawn(
        id: String,
        peers: Option<watch::Receiver<Peers>>,
        files: Option<PathBuf>,
        pictures: Option<Arc<Cache>>,
        senders: Arc<Senders>,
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
        let home = home.and_then(|home| home.into_os_string().into_string().ok());
        let mut room = Room {
            id,
            peers,
            pictures,
            handle: handle.downgrade(),
            linked,
            plan,
            chat: Chat::at_home(home, files, senders),
            agent: None,
            link: None,
            retired: VecDeque::new(),
            process_session: None,
            keys: None,
            waits: None,
            waits_since: None,
            opens: None,
            shown: None,
            told: Instant::now(),
            text_due: None,
            stop: None,
            changing: None,
            viewers: HashMap::new(),
            made: 0,
            taken: VecDeque::new(),
            awaited: Vec::new(),
            resume: None,
        };
        room.know_peers();
        tokio::spawn(room.run(waiting));
        handle
    }

    pub(in crate::chat::host) fn downgrade(&self) -> WeakChat {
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

    /// What somebody chose in the agent itself.
    pub(crate) async fn typed(&self) -> AgentSettings {
        let typed = self.ask(|room| room.linked_agent().map(Adapter::typed));
        typed.await.flatten().unwrap_or_default()
    }

    /// Whether an agent is there to which nobody has said anything.
    pub(crate) async fn is_silent(&self) -> bool {
        self.ask(|room| room.linked_agent().is_some() && room.chat.is_silent())
            .await
            == Some(true)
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
    pub(crate) async fn prompt(&self, agent: Agent, text: String) -> crate::Result<()> {
        let (reply, sent) = oneshot::channel();
        let step: Step = Box::new(move |room| {
            Box::pin(async move {
                let nothing = Attached::default();
                let only = Some(agent);
                drop(reply.send(room.message(None, &text, nothing, true, only).await));
            })
        });
        drop(self.steps.send(step).await);
        let sent = sent.await.map_err(|_| Error::Stopped)?;
        sent.map(drop).map_err(Error::Text)
    }

    /// The terminal of the agent: the session of its processes, if the system has such, how to ask
    /// for a key, and whether the program in front waits for a person.
    pub(crate) async fn runs_in(
        &self,
        process_session: Option<u32>,
        keys: mpsc::Sender<Press>,
        waits: watch::Receiver<bool>,
    ) {
        self.step(move |room| {
            room.process_session = process_session;
            room.keys = Some(keys);
            room.waits = Some(waits);
        })
        .await;
    }

    pub(crate) async fn opens_in(&self, agent: Option<Agent>) {
        self.step(move |room| room.opens = agent).await;
    }

    /// Has the agent take a line that changes how it works, and waits for the outcome. Nothing when only
    /// its terminal takes the line.
    pub(crate) async fn change(&self, line: String) -> Option<Change> {
        let outcome = self.ask(move |room| room.change(&line)).await??;
        Some(outcome.await.unwrap_or(Change::Refused))
    }

    /// Shows the chat to a visitor, or to the owner of the session.
    pub(crate) async fn attach(&self, visitor: Option<ChatPerson>) -> Result<PipeEnds, Text> {
        self.ask(move |room| room.attach(visitor))
            .await
            .ok_or_else(|| text!("The session of this chat closed."))
    }
}

/// For the people who look at it.
impl ChatHandle {
    pub(in crate::chat::host) async fn request(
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

    pub(in crate::chat::host) async fn leave(&self, viewer: u64) {
        self.step(move |room| drop(room.viewers.remove(&viewer)))
            .await;
    }
}

/// For the link of an agent. A link names itself, because the chat follows one at a time.
impl ChatHandle {
    /// Takes a batch of events. `false` when the chat does not follow this link.
    pub(in crate::chat::host) async fn hear(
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
    pub(in crate::chat::host) async fn next(&self, link: String) -> oneshot::Receiver<Vec<Value>> {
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
    pub(in crate::chat::host) async fn decision(
        &self,
        link: String,
        ask: String,
    ) -> oneshot::Receiver<Value> {
        let (waits, decision) = oneshot::channel();
        self.step(move |room| {
            if room.heard_from(&link).is_some() {
                room.chat.asks.wait(&ask, waits);
            }
        })
        .await;
        decision
    }

    /// Has the terminal send off what this link put into the composer of its agent. `false` when
    /// it may not now.
    pub(in crate::chat::host) async fn enter(&self, link: String) -> bool {
        let asked = self.ask(move |room| {
            room.heard_from(&link)?;
            room.press(Key::Enter)
        });
        match asked.await.flatten() {
            Some(hears) => hears.await.unwrap_or_default(),
            None => false,
        }
    }

    pub(in crate::chat::host) async fn gone(&self, link: String) {
        self.step(move |room| {
            if let Some(link) = room.link.as_mut().filter(|known| known.id == link) {
                link.gone = Some(Instant::now());
            }
        })
        .await;
    }

    /// The conversation and the plan that the agent's own app shows in the terminal.
    pub(in crate::chat::host) async fn shows(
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

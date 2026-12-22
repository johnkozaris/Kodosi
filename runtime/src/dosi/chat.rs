use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    DosiAsk, DosiBody, DosiComputer, DosiConversation, DosiEntry, DosiItem, DosiLive, DosiLog,
    DosiPage, DosiRecord, DosiRemote, DosiSnapshot, DosiState, DosiVoice, PerFile, SharedText,
    conversation::{self, Conversation, Delivery},
    live,
    outbox::Failed,
    shared::Shared,
    store::{Book, Marks, Store},
};
#[cfg(feature = "host")]
use super::{DosiFile, WorkspaceEdit, WorkspaceResult, WorkspaceWrite};
use crate::{Error, Result, network};

mod asks;
mod replay;
mod sync;

const REMOTE_LIFE: i64 = 10 * 60 * 1000;
const REMOTE_STOP: Duration = Duration::from_secs(8);
const MESSAGES: usize = 256;
const MAX_ASKS: usize = 64;
pub(super) const MAX_WAITING: usize = 8;

pub(crate) struct Failure {
    pub retry: bool,
    pub message: crate::text::Text,
}

pub(crate) enum Message {
    Written {
        generation: u64,
        result: std::result::Result<u64, Failure>,
    },
    Synced {
        generation: u64,
        result: network::Result<DosiLog>,
    },
    Retry {
        generation: u64,
    },
    Gone {
        generation: u64,
        turn: String,
    },
    #[cfg(feature = "host")]
    Saved {
        generation: u64,
        edit: WorkspaceEdit,
        result: std::result::Result<WorkspaceResult, Failure>,
    },
    #[cfg(feature = "host")]
    Run(super::engine::Run),
}

#[derive(Default)]
pub(crate) struct Output {
    pub events: Vec<Value>,
    #[cfg(feature = "talk")]
    pub items: Vec<DosiItem>,
    pub snapshot: bool,
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
    #[cfg(feature = "host")]
    pub typing: Vec<super::engine::Typing>,
    #[cfg(feature = "host")]
    pub saves: Vec<WorkspaceWrite>,
}

impl Output {
    pub(super) fn item(&mut self, item: &DosiItem) {
        self.events
            .push(json!({"type":"dosi.item","item":item.clone().shown()}));
        #[cfg(feature = "talk")]
        self.items.push(item.clone());
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Account {
    pub user: Uuid,
    pub device: String,
    pub computer: String,
}

#[cfg_attr(
    not(feature = "host"),
    expect(dead_code, reason = "only a computer acts on what the server tells")
)]
pub(super) struct Synced {
    pub heard: Vec<Heard>,
    pub files: PerFile<Option<SharedText>>,
}

pub(super) enum Heard {
    RecordsLost,
    #[cfg(feature = "host")]
    Missing(DosiFile),
    ConversationReplaced,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer runs turns")
    )]
    Stopped(String),
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer asks")
    )]
    Answered(DosiItem),
}

enum Log {
    Local { next: u64 },
    Shared(Shared),
}

pub(super) struct Remote {
    turn: String,
    computer: String,
    device: Option<String>,
    last: i64,
    stopping: Option<Instant>,
    unfinished: Vec<DosiItem>,
}

impl Remote {
    fn live(&self) -> bool {
        conversation::now() - self.last < REMOTE_LIFE
            && self
                .stopping
                .is_none_or(|stopping| stopping.elapsed() < REMOTE_STOP)
    }

    pub(super) const fn stopping(&self) -> bool {
        self.stopping.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    Waiting,
    Withdrawing,
    Failed,
    Taken,
    Withdrawn,
}

pub(super) struct Ask {
    pub turn: String,
    pub item: String,
    pub computer: DosiComputer,
    from: String,
    pub text: String,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer answers")
    )]
    pub attachments: Vec<super::DosiAttachment>,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a computer answers")
    )]
    pub context: Option<String>,
    pub voice: Option<DosiVoice>,
    state: Asked,
}

#[derive(Clone, Copy)]
struct Seen {
    sequence: u64,
    mine: bool,
    restoring: bool,
}

pub(crate) struct Chat {
    pub(super) store: Store,
    messages: mpsc::Sender<Message>,
    log: Log,
    generation: u64,
    device: String,
    conversation: Option<Conversation>,
    remote: Option<Remote>,
    asks: Vec<Ask>,
    /// What this device asked in an earlier chat and nobody took, until the next chat shows it.
    unread: Vec<DosiItem>,
    last: Option<DosiComputer>,
    marks: Marks,
    marks_unsaved: bool,
    holding: bool,
    devices: Option<BTreeSet<String>>,
}

impl DosiItem {
    fn canvas_origin(&mut self, device: Option<&str>) {
        if let DosiBody::Tool {
            action: super::DosiAction::Show,
            target: Some(target),
            ..
        } = &mut self.body
            && let Some(canvas) = &mut target.canvas
        {
            canvas.device = device.map(str::to_owned);
        }
    }

    pub(super) fn failure(turn: &str, reason: &crate::text::Text) -> Self {
        Self {
            id: Uuid::now_v7().to_string(),
            turn: turn.to_owned(),
            at: conversation::now(),
            body: DosiBody::Notice {
                tone: super::DosiTone::Unsent,
                text: Some(conversation::clip(&reason.to_string(), 2000)),
            },
            computer: None,
        }
    }
}

impl Chat {
    pub(crate) fn load(data_root: &Path) -> (Self, mpsc::Receiver<Message>) {
        let (messages, receiver) = mpsc::channel(MESSAGES);
        let mut chat = Self {
            store: Store::open(data_root),
            messages,
            log: Log::Local { next: 1 },
            generation: 0,
            device: String::new(),
            conversation: None,
            remote: None,
            asks: Vec::new(),
            unread: Vec::new(),
            last: None,
            marks: Marks::default(),
            marks_unsaved: false,
            holding: false,
            devices: None,
        };
        chat.open(None);
        (chat, receiver)
    }

    pub(crate) fn sender(&self) -> mpsc::Sender<Message> {
        self.messages.clone()
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn deliver(&self, reply: impl Future<Output = Message> + Send + 'static) {
        let messages = self.sender();
        tokio::spawn(async move { drop(messages.send(reply.await).await) });
    }

    pub(super) fn later(&self, delay: Duration, message: Message) {
        self.deliver(async move {
            tokio::time::sleep(delay).await;
            message
        });
    }

    pub(super) fn differs(&self, account: Option<&Account>) -> bool {
        match (&self.log, account) {
            (Log::Local { .. }, None) => false,
            (Log::Shared(shared), Some(account)) => {
                shared.user != account.user || self.device != account.device
            }
            _ => true,
        }
    }

    pub(super) fn switch_account(&mut self, account: Option<Account>, out: &mut Output) {
        self.generation += 1;
        self.open(account);
        self.request_sync(out);
        out.snapshot = true;
    }

    fn open(&mut self, account: Option<Account>) {
        let book = account
            .as_ref()
            .map_or(Book::Local, |account| Book::Shared(account.user));
        let log = self.store.log(book);
        self.marks = account
            .as_ref()
            .map_or_else(Marks::default, |account| self.store.marks(account.user));
        self.marks_unsaved = false;
        self.devices = None;
        self.device = account
            .as_ref()
            .map_or_default(|account| account.device.clone());
        self.log = match account {
            Some(account) => Log::Shared(Shared::new(
                account.user,
                account.computer,
                (log.sequence > 0).then_some(log.sequence),
                &self.store,
                &self.device,
            )),
            None => Log::Local {
                next: log.sequence + 1,
            },
        };
        self.conversation = None;
        self.remote = None;
        self.asks.clear();
        self.unread.clear();
        self.last = None;
        let mut out = Output::default();
        self.hold(|chat| {
            chat.replay(log.entries, true, &mut out, &mut Vec::new());
            chat.restore_requests(&mut out);
        });
        if log.reset
            && let Log::Shared(shared) = &mut self.log
        {
            shared.reset();
            self.remote = None;
        }
    }

    fn hold<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.holding = true;
        let result = work(self);
        self.holding = false;
        self.keep_marks();
        result
    }

    fn marked(&mut self) {
        self.marks_unsaved = true;
        if !self.holding {
            self.keep_marks();
        }
    }

    fn keep_marks(&mut self) {
        if !std::mem::take(&mut self.marks_unsaved) {
            return;
        }
        let waiting = self
            .asks
            .iter()
            .filter(|ask| {
                ask.state == Asked::Waiting
                    && !self.device.is_empty()
                    && ask.computer.device == self.device
            })
            .map(|ask| ask.turn.clone())
            .min();
        self.marks.trim(waiting.as_deref());
        if let Log::Shared(shared) = &self.log {
            self.store.set_marks(shared.user, &self.marks);
        }
    }

    fn settle_turn(&mut self, turn: &str) {
        if self.marks.settle(turn) {
            self.marked();
        }
    }

    fn leave(&mut self) {
        if let Some(left) = self.conversation.take() {
            let mine = self.asks.iter().filter(|ask| {
                ask.state == Asked::Waiting && ask.voice.is_none() && ask.from == self.device
            });
            self.unread
                .extend(mine.filter_map(|ask| left.item(&ask.item).cloned()));
        }
        self.asks.clear();
        self.remote = None;
    }

    fn current_device(&self, device: &str) -> bool {
        self.devices
            .as_ref()
            .is_some_and(|devices| devices.contains(device))
    }

    fn fresh_id(&self) -> String {
        let id = Uuid::now_v7().to_string();
        let Some(floor) = self.marks.floor().filter(|floor| *floor >= id.as_str()) else {
            return id;
        };
        let after = conversation::time_of(floor).unwrap_or_else(conversation::now) + 1;
        let after = u64::try_from(after).unwrap_or_default();
        Uuid::new_v7(uuid::Timestamp::from_unix(
            uuid::NoContext,
            after / 1000,
            u32::try_from(after % 1000).unwrap_or_default() * 1_000_000,
        ))
        .to_string()
    }

    pub(super) const fn ready(&self) -> bool {
        match &self.log {
            Log::Local { .. } => true,
            Log::Shared(shared) => shared.synced().is_some(),
        }
    }

    pub(super) fn sync_problem(&self) -> Option<crate::text::Text> {
        match &self.log {
            Log::Local { .. } => None,
            Log::Shared(shared) => shared.sync_problem.clone().or_else(|| {
                shared
                    .outbox
                    .sending_answer()
                    .then(|| text!("Waiting for your answer to sync…"))
            }),
        }
    }

    pub(crate) const fn book_user(&self) -> Option<Uuid> {
        match &self.log {
            Log::Local { .. } => None,
            Log::Shared(shared) => Some(shared.user),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn book(&self) -> Book {
        self.book_user().map_or(Book::Local, Book::Shared)
    }

    #[cfg(feature = "host")]
    pub(super) fn computer(&self) -> String {
        match &self.log {
            Log::Local { .. } => String::new(),
            Log::Shared(shared) => shared.computer.clone(),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn device(&self) -> &str {
        &self.device
    }

    pub(super) const fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    #[cfg(feature = "host")]
    pub(super) const fn conversation_mut(&mut self) -> Option<&mut Conversation> {
        self.conversation.as_mut()
    }

    #[cfg(feature = "host")]
    pub(super) fn current(&mut self, out: &mut Output) -> &mut Conversation {
        match self.conversation {
            Some(ref mut current) => current,
            None => self.begin(out),
        }
    }

    pub(crate) fn renew(&mut self, out: &mut Output) -> Result<()> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        self.begin(out);
        Ok(())
    }

    fn begin(&mut self, out: &mut Output) -> &mut Conversation {
        self.leave();
        let mut current = Conversation::begun(self.fresh_id());
        self.arrive(&mut current, true, out);
        self.append(
            DosiRecord::Begin {
                conversation: current.id.clone(),
            },
            out,
        );
        out.snapshot = true;
        self.conversation.insert(current)
    }

    pub(super) fn remote(&self) -> Option<&Remote> {
        self.remote.as_ref().filter(|remote| remote.live())
    }

    #[cfg(feature = "talk")]
    pub(crate) fn works_on(&self, turn: &str) -> bool {
        self.remote().is_some_and(|remote| remote.turn == turn)
    }

    #[cfg(feature = "talk")]
    pub(crate) fn awaits(&self, turn: &str) -> bool {
        self.works_on(turn)
            || self
                .asks
                .iter()
                .any(|ask| ask.turn == turn && ask.state == Asked::Waiting)
    }

    pub(crate) fn watched(&self) -> Option<(String, String)> {
        let remote = self.remote()?;
        let device = remote
            .device
            .as_ref()
            .filter(|device| **device != self.device)?;
        Some((device.clone(), remote.turn.clone()))
    }

    pub(crate) fn live(&mut self, mut live: DosiLive, out: &mut Output) -> bool {
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.live() && remote.turn == live.turn)
        else {
            return true;
        };
        let records = self.conversation.as_ref();
        live.items
            .retain(|entry| records.is_none_or(|records| records.item(&entry.item.id).is_none()));
        for entry in &mut live.items {
            entry.item.computer = Some(remote.computer.clone());
            entry
                .item
                .canvas_origin(Some(remote.device.as_deref().unwrap_or_default()));
        }
        let Some(changed) = live::take(&mut remote.unfinished, live) else {
            return false;
        };
        for item in changed {
            out.item(item);
        }
        true
    }

    pub(super) fn details(&self) -> DosiSnapshot {
        let state = match self.remote() {
            Some(remote) if remote.stopping() => DosiState::Stopping,
            Some(_) => DosiState::Working,
            None if !self.ready() => DosiState::Connecting,
            None => DosiState::Idle,
        };
        let (conversation, items, earlier) = self.conversation_snapshot();
        DosiSnapshot {
            state,
            working_here: false,
            setup: crate::agents::AgentChoice::default(),
            agents: Vec::new(),
            instructions_edited: false,
            memory_edited: false,
            instructions_problem: None,
            memory_problem: None,
            folder: String::new(),
            shared: self.book_user().is_some(),
            sync_problem: self.sync_problem(),
            remote: self.remote().map(|remote| DosiRemote {
                computer: remote.computer.clone(),
            }),
            conversation,
            items,
            earlier,
            queued: Vec::new(),
            asks: self
                .waiting()
                .map(|ask| DosiAsk {
                    item: ask.item.clone(),
                    computer: ask.computer.clone(),
                    cancellation: (ask.state == Asked::Withdrawing)
                        .then(|| text!("Cancellation pending")),
                })
                .collect(),
            last: self.last.clone(),
        }
    }

    pub(crate) fn conversation_id(&self) -> Option<&str> {
        self.conversation()
            .map(|conversation| conversation.id.as_str())
    }

    pub(super) fn conversation_snapshot(&self) -> (Option<DosiConversation>, Vec<DosiItem>, bool) {
        let Some(conversation) = &self.conversation else {
            return (None, Vec::new(), false);
        };
        let (mut items, earlier) = conversation.window();
        if let Some(remote) = self.remote() {
            let unfinished = remote
                .unfinished
                .iter()
                .filter(|item| conversation.item(&item.id).is_none());
            items.extend(unfinished.cloned().map(DosiItem::shown));
        }
        let started = DosiConversation {
            id: conversation.id.clone(),
            started_at: conversation.started_at,
        };
        (Some(started), items, earlier)
    }

    pub(crate) fn page(&self, before: &str) -> DosiPage {
        self.conversation.as_ref().map_or_else(
            || DosiPage {
                items: Vec::new(),
                earlier: false,
            },
            |conversation| conversation.page(before),
        )
    }
}

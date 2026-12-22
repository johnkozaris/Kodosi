//! The conversation with Dosi as every device of the person has it. Inputs change it, `tick` does
//! what time brings, and `take` says what to tell the apps and what to write to the log or read
//! of it now.

use std::{collections::BTreeSet, path::Path, time::Duration};

use tokio::time::Instant;
use uuid::Uuid;

use super::{
    DosiAsk, DosiBody, DosiComputer, DosiConversation, DosiEntry, DosiItem, DosiLive, DosiLog,
    DosiPage, DosiRecord, DosiRemote, DosiSnapshot, DosiState, DosiVoice,
    conversation::{self, Conversation, Delivery},
    live,
    outbox::Failed,
    shared::Shared,
    store::{Book, Marks, Store},
};
use crate::{Error, Result, network};

mod asks;
mod replay;
mod sync;

const REMOTE_LIFE: Duration = Duration::from_mins(10);
const REMOTE_STOP: Duration = Duration::from_secs(8);
const MAX_ASKS: usize = 64;
pub(super) const MAX_WAITING: usize = 8;

#[derive(Default)]
pub(crate) struct Output {
    /// Items that are new or changed.
    pub items: Vec<DosiItem>,
    /// The apps get the whole conversation again.
    pub snapshot: bool,
    pub write: Option<DosiRecord>,
    /// The last record that is known here. The log is read from the next one on.
    pub read: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Account {
    pub user: Uuid,
    pub device: String,
    pub computer: String,
}

/// What another device wrote for a turn of this computer.
#[cfg_attr(
    feature = "phone",
    expect(dead_code, reason = "only a computer runs turns")
)]
pub(crate) enum Heard {
    Stopped(String),
    Answered(DosiItem),
}

/// A turn that runs on another computer.
pub(super) struct Remote {
    turn: String,
    computer: String,
    device: Option<String>,
    last: i64,
    stopping: Option<Instant>,
    unfinished: Vec<DosiItem>,
}

impl Remote {
    /// How long the turn still counts as running if nobody hears of it again.
    fn left(&self) -> Option<Duration> {
        let silent = u64::try_from(conversation::now() - self.last).unwrap_or_default();
        let left = REMOTE_LIFE.checked_sub(Duration::from_millis(silent))?;
        let left = match self.stopping {
            Some(stopping) => left.min(REMOTE_STOP.checked_sub(stopping.elapsed())?),
            None => left,
        };
        (!left.is_zero()).then_some(left)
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
        feature = "phone",
        expect(dead_code, reason = "only a computer answers")
    )]
    pub attachments: Vec<super::DosiAttachment>,
    #[cfg_attr(
        feature = "phone",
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
    /// What `take` tells beside what follows from the rest.
    pub(super) out: Output,
    shared: Option<Shared>,
    /// The next record of the log of a device without an account.
    next: u64,
    generation: u64,
    device: String,
    conversation: Option<Conversation>,
    remote: Option<Remote>,
    asks: Vec<Ask>,
    /// What this device asked in an earlier chat and nobody took, until the next chat shows it.
    unread: Vec<DosiItem>,
    last: Option<DosiComputer>,
    marks: Marks,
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
    pub(crate) fn load(data_root: &Path) -> Self {
        let mut chat = Self {
            store: Store::open(data_root),
            out: Output::default(),
            shared: None,
            next: 1,
            generation: 0,
            device: String::new(),
            conversation: None,
            remote: None,
            asks: Vec::new(),
            unread: Vec::new(),
            last: None,
            marks: Marks::default(),
            devices: None,
        };
        chat.open(None);
        chat
    }

    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the chat belongs to another account or device than this one.
    pub(crate) fn differs(&self, account: Option<&Account>) -> bool {
        let same = |shared: &Shared, account: &Account| {
            shared.account.user == account.user && shared.account.device == account.device
        };
        match (&self.shared, account) {
            (None, None) => false,
            (Some(shared), Some(account)) => !same(shared, account),
            _ => true,
        }
    }

    pub(crate) fn switch_account(&mut self, account: Option<Account>) {
        self.generation += 1;
        self.open(account);
    }

    fn open(&mut self, account: Option<Account>) {
        let book = account
            .as_ref()
            .map_or(Book::Local, |account| Book::Shared(account.user));
        let log = self.store.log(book);
        self.marks = account
            .as_ref()
            .map_or_else(Marks::default, |account| self.store.marks(account.user));
        self.devices = None;
        self.device = account
            .as_ref()
            .map_or_default(|account| account.device.clone());
        self.next = log.sequence + 1;
        self.shared = account.map(|account| {
            let synced = (log.sequence > 0).then_some(log.sequence);
            Shared::new(account, synced, &self.store)
        });
        self.conversation = None;
        self.remote = None;
        self.asks.clear();
        self.unread.clear();
        self.last = None;
        self.replay(log.entries, true);
        self.restore_requests();
        if log.reset
            && let Some(shared) = &mut self.shared
        {
            shared.reset();
            self.remote = None;
        }
        self.out = Output {
            snapshot: true,
            ..Output::default()
        };
    }

    /// Does what time brings.
    fn forget_silent_turn(&mut self) {
        if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.left().is_none())
        {
            self.remote = None;
            self.out.snapshot = true;
        }
    }

    /// When time alone changes something here, or allows it.
    pub(crate) fn due(&self) -> Option<Instant> {
        let rests = self.shared.as_ref().and_then(Shared::due);
        let silent = self.remote.as_ref().and_then(Remote::left);
        let silent = silent.map(|left| Instant::now() + left);
        rests.into_iter().chain(silent).min()
    }

    /// Something beside the chat changed that its snapshot tells.
    pub(crate) const fn show_again(&mut self) {
        self.out.snapshot = true;
    }

    /// What to do now. The chat counts on it that it is done.
    pub(crate) fn take(&mut self) -> Output {
        self.forget_silent_turn();
        self.keep_marks();
        let (write, read) = (self.next_write(), self.next_read());
        Output {
            write,
            read,
            ..std::mem::take(&mut self.out)
        }
    }

    /// Saves which requests and answers are settled. Nothing may act on them before.
    pub(super) fn keep_marks(&mut self) {
        let changed = self.marks.take_change();
        let Some(shared) = self.shared.as_ref().filter(|_| changed) else {
            return;
        };
        let waiting = self
            .asks
            .iter()
            .filter(|ask| ask.state == Asked::Waiting && ask.computer.device == self.device)
            .map(|ask| ask.turn.as_str())
            .min();
        self.marks.trim(waiting);
        self.store.set_marks(shared.account.user, &self.marks);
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

    pub(super) fn ready(&self) -> bool {
        self.shared
            .as_ref()
            .is_none_or(|shared| shared.synced().is_some())
    }

    pub(super) fn sync_problem(&self) -> Option<crate::text::Text> {
        let shared = self.shared.as_ref()?;
        shared.problem.clone().or_else(|| {
            shared
                .outbox
                .sending_answer()
                .then(|| text!("Waiting for your answer to sync…"))
        })
    }

    pub(crate) fn book_user(&self) -> Option<Uuid> {
        self.shared.as_ref().map(|shared| shared.account.user)
    }

    pub(super) fn book(&self) -> Book {
        self.book_user().map_or(Book::Local, Book::Shared)
    }

    #[cfg(feature = "host")]
    pub(super) fn computer(&self) -> String {
        self.shared
            .as_ref()
            .map_or_default(|shared| shared.account.computer.clone())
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
    pub(super) fn current(&mut self) -> &mut Conversation {
        match self.conversation {
            Some(ref mut current) => current,
            None => self.begin(),
        }
    }

    pub(crate) fn renew(&mut self) -> Result<()> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        self.retry_now();
        self.begin();
        Ok(())
    }

    fn begin(&mut self) -> &mut Conversation {
        self.leave();
        let mut current = Conversation::begun(self.fresh_id());
        self.arrive(&mut current, true);
        self.append(DosiRecord::Begin {
            conversation: current.id.clone(),
        });
        self.out.snapshot = true;
        self.conversation.insert(current)
    }

    pub(super) fn remote(&self) -> Option<&Remote> {
        self.remote
            .as_ref()
            .filter(|remote| remote.left().is_some())
    }

    #[cfg(feature = "phone")]
    pub(crate) fn works_on(&self, turn: &str) -> bool {
        self.remote().is_some_and(|remote| remote.turn == turn)
    }

    #[cfg(feature = "phone")]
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

    /// Takes the words that another computer writes now. Says whether they follow what is shown.
    pub(crate) fn live(&mut self, mut live: DosiLive) -> bool {
        let running = self.remote().is_some_and(|remote| remote.turn == live.turn);
        let Some(remote) = self.remote.as_mut().filter(|_| running) else {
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
        self.out.items.extend(changed.cloned());
        true
    }

    pub(crate) fn snapshot(&self) -> DosiSnapshot {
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
            shared: self.shared.is_some(),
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

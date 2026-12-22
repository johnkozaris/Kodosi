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
    DosiPage, DosiRecord, DosiRemote, DosiSnapshot, DosiState, DosiVoice, SharedText,
    conversation::{self, Conversation, Delivery},
    live,
    outbox::Failed,
    shared::Shared,
    store::{Book, Marks, Store},
};
#[cfg(feature = "host")]
use super::{WorkspaceEdit, WorkspaceResult, WorkspaceWrite};
use crate::{Error, Result, network};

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
        self.events.push(json!({"type":"dosi.item","item":item}));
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
    pub instructions: Option<SharedText>,
    pub memory: Option<SharedText>,
}

pub(super) enum Heard {
    RecordsLost,
    #[cfg(feature = "host")]
    Uninstructed,
    #[cfg(feature = "host")]
    Unremembered,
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
    store: Store,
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

    pub(super) fn later(&self, delay: Duration, message: Message) {
        let messages = self.messages.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            drop(messages.send(message).await);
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

    fn restore_requests(&mut self, out: &mut Output) {
        let Log::Shared(shared) = &self.log else {
            return;
        };
        for failed in shared.outbox.failures() {
            if self.marks.below(&failed.conversation) {
                continue;
            }
            let current = self.conversation.get_or_insert_with(|| {
                Conversation::new(failed.conversation.clone(), failed.item.at)
            });
            if current.id == failed.conversation && current.item(&failed.notice.id).is_none() {
                if let Some(ask) = self
                    .asks
                    .iter_mut()
                    .find(|ask| ask.turn == failed.item.turn)
                {
                    ask.state = Asked::Failed;
                }
                current.show_failure(failed.item.clone(), failed.notice.clone());
            }
        }
        let requests = shared.outbox.requests().cloned().collect::<Vec<_>>();
        for record in requests {
            let DosiRecord::Ask {
                conversation,
                computer,
                context,
                voice,
                item,
            } = record
            else {
                continue;
            };
            if self.marks.below(&conversation)
                || self.marks.settled(&item.turn)
                || self.marks.withdrawn(&item.turn)
                || self
                    .conversation
                    .as_ref()
                    .is_some_and(|current| current.id > conversation)
            {
                self.retract(&item.turn);
                continue;
            }
            if self
                .conversation
                .as_ref()
                .is_none_or(|current| current.id != conversation)
            {
                self.leave();
                self.conversation = Some(Conversation::new(conversation, item.at));
            }
            self.record_ask(
                (computer, self.device.clone()),
                (context, voice),
                item,
                None,
                out,
            );
        }
    }

    fn retract(&mut self, turn: &str) {
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.retract(turn);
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

    /// `current` is the chat from now on, and nothing goes to an earlier one. What nobody took there comes back to
    /// the person, who decides what to send again. A new chat that they start here clears what came back before.
    fn arrive(&mut self, current: &mut Conversation, cleared: bool, out: &mut Output) {
        let mut unread = std::mem::take(&mut self.unread);
        unread.retain(|item| {
            !self.marks.settled(&item.turn)
                && !self.marks.withdrawn(&item.turn)
                && !self.asks.iter().any(|ask| ask.turn == item.turn)
        });
        let raised = self.marks.raise(&current.id);
        let mut failures = Vec::new();
        let mut attempted = None;
        if raised && let Log::Shared(shared) = &mut self.log {
            let (earlier, typed) = shared.outbox.retire(&current.id);
            for failed in earlier.into_iter().filter(|_| !cleared) {
                let notice = DosiItem {
                    id: Uuid::now_v7().to_string(),
                    at: conversation::now(),
                    ..failed.notice
                };
                failures.push(Self::give_back(current, failed.item, notice, out));
            }
            for (item, sent) in typed {
                if sent {
                    attempted = Some(item.turn.clone());
                }
                if !unread.iter().any(|known| known.turn == item.turn) {
                    unread.push(item);
                }
            }
        }
        for item in unread {
            // The same chat can also come back without a message, after the server lost its records.
            let reason = if !raised || attempted.as_ref() == Some(&item.turn) {
                text!("Dosi could not confirm delivery. Check before sending again.")
            } else {
                text!("This message was not sent to the new conversation.")
            };
            let notice = DosiItem::failure(&item.turn, &reason);
            failures.push(Self::give_back(current, item, notice, out));
        }
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(&[], failures);
        }
        if raised {
            self.marked();
        }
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
            remote: self.remote_snapshot(),
            conversation,
            items,
            earlier,
            queued: Vec::new(),
            asks: self.waiting(),
            last: self.last(),
        }
    }

    pub(crate) fn conversation_id(&self) -> Option<&str> {
        self.conversation()
            .map(|conversation| conversation.id.as_str())
    }

    fn remote_snapshot(&self) -> Option<DosiRemote> {
        self.remote().map(|remote| DosiRemote {
            computer: remote.computer.clone(),
        })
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
            items.extend(unfinished.cloned());
        }
        let started = DosiConversation {
            id: conversation.id.clone(),
            started_at: conversation.started_at,
        };
        (Some(started), items, earlier)
    }

    pub(super) fn waiting(&self) -> Vec<DosiAsk> {
        self.asks
            .iter()
            .filter(|ask| matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
            .map(|ask| DosiAsk {
                item: ask.item.clone(),
                computer: ask.computer.clone(),
                cancellation: (ask.state == Asked::Withdrawing)
                    .then(|| text!("Cancellation pending")),
            })
            .collect()
    }

    pub(super) fn last(&self) -> Option<DosiComputer> {
        self.last.clone()
    }

    #[cfg(feature = "host")]
    pub(super) fn asked_here(&self) -> Option<&Ask> {
        self.asks.iter().find(|ask| {
            ask.state == Asked::Waiting
                && !self.device.is_empty()
                && ask.computer.device == self.device
                && self.current_device(&ask.from)
        })
    }

    pub(super) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        self.settle_turn(turn);
        if let Some(conversation) = &mut self.conversation {
            conversation.opened(turn, sequence);
        }
        let Some(ask) = self.asks.iter_mut().find(|ask| ask.turn == turn) else {
            return;
        };
        if ask.state == Asked::Withdrawn
            && let Some(conversation) = self.conversation.as_mut()
        {
            conversation.reveal(turn);
        }
        ask.state = Asked::Taken;
    }

    pub(super) fn ask(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: DosiComputer,
        voice: Option<DosiVoice>,
        out: &mut Output,
    ) -> Result<()> {
        if self.book_user().is_none() {
            return Err(Error::Refused(text!(
                "Sign in on this device to talk with Dosi on your computers."
            )));
        }
        if computer.device.is_empty() || computer.device == self.device {
            return Err(Error::Refused(text!(
                "Choose one of your computers for Dosi."
            )));
        }
        if !self.ready() || self.waiting().len() >= MAX_WAITING {
            return Err(Error::Busy);
        }
        let id = self
            .conversation
            .as_ref()
            .map_or_else(|| self.fresh_id(), |current| current.id.clone());
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: Uuid::now_v7().to_string(),
            at: conversation::now(),
            body: DosiBody::Person {
                text: text.to_owned(),
                attachments,
            },
            computer: None,
        };
        let request = DosiRecord::Ask {
            conversation: id.clone(),
            computer: computer.clone(),
            context: context.clone(),
            voice,
            item: item.clone(),
        };
        let Log::Shared(shared) = &mut self.log else {
            return Err(Error::Stale);
        };
        let write = if self.conversation.is_none() {
            let write = shared.begin_with(id.clone(), request)?;
            let mut current = Conversation::begun(id);
            self.arrive(&mut current, false, out);
            self.conversation = Some(current);
            write
        } else {
            shared.push(request)?
        };
        if write.is_some() {
            out.write = write;
        }
        self.record_ask(
            (computer, self.device.clone()),
            (context, voice),
            item,
            None,
            out,
        );
        Ok(())
    }

    pub(super) fn take_back(&mut self, item: &str, out: &mut Output) -> Result<()> {
        let Some(turn) = self
            .asks
            .iter()
            .find(|ask| ask.item == item && ask.state == Asked::Waiting)
            .map(|ask| ask.turn.clone())
        else {
            return Ok(());
        };
        self.take_back_turn(&turn, out)?;
        Ok(())
    }

    pub(crate) fn take_back_turn(
        &mut self,
        turn: &str,
        out: &mut Output,
    ) -> Result<Option<String>> {
        let Some(ask) = self
            .asks
            .iter_mut()
            .find(|ask| ask.turn == turn && ask.state == Asked::Waiting)
        else {
            return Ok(None);
        };
        let text = ask.text.clone();
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.cancel(turn)?
        {
            ask.state = Asked::Withdrawing;
            out.snapshot = true;
            let write = shared.outbox.next();
            self.send_or_retry(write, out);
        } else {
            self.hold(|chat| {
                chat.withdrawn(turn, out);
                chat.settle_turn(turn);
            });
        }
        Ok(Some(text))
    }

    pub(super) fn submit_answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<Option<DosiItem>> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        let conversation = self
            .conversation
            .as_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        if conversation.mine(item) {
            let answered = conversation.answer(item, choices).map_err(Error::Text)?;
            out.item(&answered);
            self.write(answered.clone(), out);
            return Ok(Some(answered));
        }
        let Log::Shared(shared) = &mut self.log else {
            return Err(Error::Stale);
        };
        let text = choices.join("\n");
        let mut answer = conversation.propose(item, choices).map_err(Error::Text)?;
        answer.computer = None;
        let review = Failed {
            conversation: conversation.id.clone(),
            item: DosiItem {
                id: Uuid::now_v7().to_string(),
                turn: item.to_owned(),
                at: conversation::now(),
                body: DosiBody::Person {
                    text,
                    attachments: Vec::new(),
                },
                computer: None,
            },
            notice: DosiItem::failure(
                item,
                &text!("Dosi could not confirm delivery. Check before sending again."),
            ),
        };
        let write = shared.outbox.answer(answer, review)?;
        conversation.clear_failure(item);
        out.snapshot = true;
        self.send_or_retry(write, out);
        Ok(None)
    }

    #[cfg(feature = "host")]
    pub(super) fn close_own_questions(&mut self, out: &mut Output) {
        if !self.ready() {
            return;
        }
        let Some(conversation) = self.conversation.as_mut() else {
            return;
        };
        for item in conversation.close_questions(true) {
            out.item(&item);
            self.write(item, out);
        }
    }

    pub(super) fn stop_remote(&mut self, out: &mut Output) -> bool {
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.live() && remote.stopping.is_none())
        else {
            return false;
        };
        remote.stopping = Some(Instant::now());
        let turn = remote.turn.clone();
        self.append(DosiRecord::Stop { turn: turn.clone() }, out);
        self.later(
            REMOTE_STOP,
            Message::Gone {
                generation: self.generation,
                turn,
            },
        );
        out.snapshot = true;
        true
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

    pub(super) fn write(&mut self, item: DosiItem, out: &mut Output) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        let record = DosiRecord::Item {
            conversation: conversation.id.clone(),
            item: DosiItem {
                computer: None,
                ..item
            },
        };
        self.append(record, out);
    }

    pub(super) fn append(&mut self, record: DosiRecord, out: &mut Output) {
        match &mut self.log {
            Log::Local { next } => {
                let entry = DosiEntry {
                    sequence: *next,
                    mine: true,
                    device: String::new(),
                    record,
                };
                *next += 1;
                self.store.append(Book::Local, std::slice::from_ref(&entry));
                self.settle(entry);
            }
            Log::Shared(shared) => match shared.push(record) {
                Ok(Some(record)) => out.write = Some(record),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "Dosi could not queue a conversation update"),
            },
        }
    }

    fn settle(&mut self, entry: DosiEntry) {
        let delivery = match entry.record {
            DosiRecord::Ask { .. } => Delivery::Waiting,
            _ => Delivery::Sent,
        };
        match entry.record {
            DosiRecord::Item { conversation, item }
            | DosiRecord::Ask {
                conversation, item, ..
            } => {
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.upsert(item, entry.sequence, true, false, delivery);
                }
            }
            DosiRecord::Turn {
                open: true,
                computer,
                ..
            } => {
                if !self.device.is_empty() {
                    self.last = Some(DosiComputer {
                        device: self.device.clone(),
                        name: computer,
                    });
                }
            }
            DosiRecord::Begin { .. } | DosiRecord::Turn { .. } | DosiRecord::Stop { .. } => {}
        }
    }

    pub(super) fn request_sync(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            let after = shared.sync();
            self.read(after, out);
        }
    }

    pub(crate) fn nudge(&mut self, sequence: Option<u64>, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            let after = shared.hear(sequence);
            self.read(after, out);
        }
    }

    fn read(&mut self, after: Option<u64>, out: &mut Output) {
        let Some(after) = after else {
            return;
        };
        if let Log::Shared(shared) = &self.log
            && shared.replacing
            && let Err(error) = self.store.archive(shared.user)
        {
            self.storage_failed(&error, out);
            return;
        }
        out.sync = Some(after);
    }

    fn storage_failed(&mut self, error: &std::io::Error, out: &mut Output) {
        tracing::warn!(%error, "Dosi could not replace its saved conversation");
        if let Log::Shared(shared) = &mut self.log {
            out.snapshot |=
                shared.sync_failed(text!("Can't save this chat on this device. Trying again…"));
            self.retry_later();
        }
    }

    fn retry_later(&mut self) {
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let delay = shared.backoff();
        self.later(
            delay,
            Message::Retry {
                generation: self.generation,
            },
        );
    }

    fn send_or_retry(&mut self, record: Option<DosiRecord>, out: &mut Output) {
        if let Some(record) = record {
            out.write = Some(record);
        } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.retrying()) {
            self.retry_later();
        }
    }

    pub(crate) fn retry_now(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            shared.hurry();
        }
        self.retry(self.generation, out);
    }

    pub(super) fn retry(&mut self, generation: u64, out: &mut Output) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let again = shared.retry();
        self.send_or_retry(again.write, out);
        self.read(again.sync, out);
        #[cfg(feature = "host")]
        out.saves.extend(again.saves.into_iter().flatten());
    }

    pub(super) fn written(
        &mut self,
        generation: u64,
        result: std::result::Result<u64, Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        match result {
            Ok(sequence) => {
                let written = shared.written(sequence);
                let book = Book::Shared(shared.user);
                self.send_or_retry(written.write, out);
                self.read(written.sync, out);
                if let Some(DosiRecord::Stop { turn }) = &written.record {
                    self.settle_turn(turn);
                    self.withdrawn(turn, out);
                }
                if let Some(DosiRecord::Item { conversation, item }) = &written.record {
                    self.confirm_answer(conversation, item, out);
                }
                if let Some(record) = written.record.filter(|_| written.follows) {
                    let entry = DosiEntry {
                        sequence,
                        mine: true,
                        device: self.device.clone(),
                        record,
                    };
                    self.store.append(book, std::slice::from_ref(&entry));
                    self.settle(entry);
                }
            }
            Err(failure) => {
                match shared.outbox.rejected(failure.retry) {
                    Some(DosiRecord::Ask { item, .. }) => {
                        self.fail_requests(&[item.turn], failure.message, out);
                    }
                    Some(ref record) if let Some(id) = record.answer_id() => {
                        if let Some(failed) = shared.outbox.failures().find(|f| f.item.turn == id)
                            && let Some(current) = self
                                .conversation
                                .as_mut()
                                .filter(|chat| chat.id == failed.conversation)
                        {
                            current.show_failure(failed.item.clone(), failed.notice.clone());
                        }
                        out.snapshot = true;
                    }
                    Some(DosiRecord::Item { conversation, item })
                        if matches!(item.body, DosiBody::Text { .. })
                            && let Some(current) = self
                                .conversation
                                .as_mut()
                                .filter(|current| current.id == conversation) =>
                    {
                        let notice = DosiItem::failure(&item.turn, &failure.message);
                        current.place(notice.clone());
                        out.item(&notice);
                        self.write(notice, out);
                    }
                    Some(DosiRecord::Stop { turn }) => {
                        if let Some(ask) = self
                            .asks
                            .iter_mut()
                            .find(|ask| ask.turn == turn && ask.state == Asked::Withdrawing)
                        {
                            ask.state = Asked::Waiting;
                            out.snapshot = true;
                        }
                    }
                    _ => {}
                }
                if let Log::Shared(shared) = &mut self.log {
                    let write = (!shared.outbox.retrying())
                        .then(|| shared.outbox.next())
                        .flatten();
                    self.send_or_retry(write, out);
                }
            }
        }
    }

    fn give_back(
        conversation: &mut Conversation,
        item: DosiItem,
        notice: DosiItem,
        out: &mut Output,
    ) -> Failed {
        conversation.show_failure(item.clone(), notice.clone());
        out.item(&notice);
        out.snapshot = true;
        Failed {
            conversation: conversation.id.clone(),
            item,
            notice,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn fail_queued(
        &mut self,
        queued: impl Iterator<Item = super::DosiQueued>,
        reason: &crate::text::Text,
        out: &mut Output,
    ) {
        let failures = queued
            .filter_map(|message| {
                let voice = message.voice;
                let item = DosiItem {
                    at: conversation::time_of(&message.id).unwrap_or_else(conversation::now),
                    id: message.id.clone(),
                    turn: message.id,
                    body: DosiBody::Person {
                        text: message.text,
                        attachments: message.attachments,
                    },
                    computer: None,
                };
                let notice = DosiItem::failure(&item.turn, reason);
                let failed = Self::give_back(self.current(out), item, notice, out);
                voice.is_none().then_some(failed)
            })
            .collect();
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(&[], failures);
        }
    }

    fn fail_requests(&mut self, turns: &[String], reason: crate::text::Text, out: &mut Output) {
        let mut failures = Vec::new();
        for turn in turns {
            let Some(ask) = self
                .asks
                .iter_mut()
                .find(|ask| ask.turn == *turn && ask.state == Asked::Waiting)
            else {
                continue;
            };
            ask.state = Asked::Failed;
            let Some(conversation) = self.conversation.as_mut() else {
                continue;
            };
            let notice = DosiItem::failure(turn, &reason);
            if let Some(item) = conversation.item(&ask.item).cloned() {
                let failed = Self::give_back(conversation, item, notice, out);
                failures.extend(ask.voice.is_none().then_some(failed));
            } else {
                conversation.place(notice.clone());
                out.item(&notice);
                out.snapshot = true;
            }
        }
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(turns, failures);
        }
    }

    pub(super) fn synced(
        &mut self,
        generation: u64,
        result: network::Result<DosiLog>,
        out: &mut Output,
    ) -> Option<Synced> {
        if generation != self.generation {
            return None;
        }
        let Log::Shared(shared) = &mut self.log else {
            return None;
        };
        let mut log = match result {
            Ok(log) => log,
            Err(error) => {
                tracing::debug!(%error, "Dosi's conversation waits for the server");
                let problem = if self
                    .conversation
                    .as_ref()
                    .is_some_and(|chat| chat.items().next().is_some())
                {
                    text!("Can't load new messages. Trying again…")
                } else {
                    text!("Can't load this chat. Trying again…")
                };
                out.snapshot |= shared.sync_failed(error.dosi_text(problem));
                self.retry_later();
                return None;
            }
        };
        if log.reset {
            self.generation += 1;
            shared.reset();
            self.devices = None;
            self.remote = None;
            out.snapshot = true;
            self.request_sync(out);
            return Some(Synced {
                heard: vec![Heard::RecordsLost],
                instructions: None,
                memory: None,
            });
        }
        let restoring = shared.synced().is_none();
        let previous = self.conversation.as_ref().map(|current| current.id.clone());
        let known = shared.synced().unwrap_or_default();
        let replacing = shared.replacing;
        let devices = std::mem::take(&mut log.devices);
        let devices = Some(devices).filter(|devices| devices.contains(&self.device));
        log.entries.retain(|entry| {
            entry.sequence > known
                && (entry.mine
                    || devices
                        .as_ref()
                        .is_some_and(|set| set.contains(&entry.device))
                    || !matches!(
                        entry.record,
                        DosiRecord::Ask { .. } | DosiRecord::Item { .. }
                    ))
        });
        if replacing {
            if let Err(error) = self.store.replace(shared.user, &log.entries) {
                self.storage_failed(&error, out);
                return None;
            }
            self.leave();
            self.last = None;
        } else {
            self.store.append(Book::Shared(shared.user), &log.entries);
        }
        let Log::Shared(shared) = &mut self.log else {
            return None;
        };
        #[cfg(feature = "host")]
        let (uninstructed, unremembered) = shared.workspace(&mut log);
        let again = shared.synced_to(log.sequence);
        #[cfg(feature = "host")]
        if replacing {
            self.resume_workspace(out);
        }
        #[cfg(feature = "host")]
        let (instructions, memory) = (log.instructions, log.memory);
        #[cfg(not(feature = "host"))]
        let (instructions, memory) = (None, None);
        self.devices = devices;
        if self
            .last
            .as_ref()
            .is_some_and(|last| !self.current_device(&last.device))
        {
            self.last = None;
        }
        let heard = self.hold(|chat| {
            let mut heard = Vec::new();
            if replacing {
                chat.restore_requests(out);
            }
            #[cfg(feature = "host")]
            if uninstructed {
                heard.push(Heard::Uninstructed);
            }
            #[cfg(feature = "host")]
            if unremembered {
                heard.push(Heard::Unremembered);
            }
            chat.replay(log.entries, restoring, out, &mut heard);
            // A first sync can replay several earlier conversations. Only a
            // switch away from one already on screen retires local work.
            if previous.is_some_and(|id| {
                chat.conversation
                    .as_ref()
                    .is_none_or(|current| current.id != id)
            }) {
                heard.retain(|event| !matches!(event, Heard::Answered(_) | Heard::Stopped(_)));
                heard.push(Heard::ConversationReplaced);
            }
            heard
        });
        self.drop_strangers(out);
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.recovering()
        {
            let begin = self
                .conversation
                .as_ref()
                .filter(|current| !current.confirmed)
                .map(|current| current.id.clone());
            if let Some(turn) = shared.outbox.recovered(begin) {
                self.fail_requests(
                    &[turn],
                    text!("Dosi could not confirm delivery. Check before sending again."),
                    out,
                );
            }
            if let Log::Shared(shared) = &mut self.log {
                let write = shared.outbox.next();
                self.send_or_retry(write, out);
            }
        }
        if again {
            self.request_sync(out);
        }
        out.snapshot = true;
        Some(Synced {
            heard,
            instructions,
            memory,
        })
    }

    #[cfg(feature = "host")]
    pub(super) fn resume_workspace(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            out.saves
                .extend(shared.workspace_saves().into_iter().flatten());
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn workspace_problem(&self, memory: bool) -> Option<crate::text::Text> {
        match &self.log {
            Log::Shared(shared) => shared.problem(memory),
            Log::Local { .. } => None,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save(
        &mut self,
        edit: WorkspaceEdit,
        from_settings: bool,
        out: &mut Output,
    ) -> std::io::Result<()> {
        if let Log::Shared(shared) = &mut self.log {
            let problem = shared
                .problem(matches!(edit, WorkspaceEdit::Memory(_)))
                .is_some();
            out.saves.extend(shared.save(edit, from_settings)?);
            out.snapshot |= problem;
        }
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(
        &mut self,
        generation: u64,
        edit: WorkspaceEdit,
        result: std::result::Result<WorkspaceResult, Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let retry = result.as_ref().is_err_and(|failure| failure.retry);
        if let Err(failure) = &result
            && !retry
        {
            tracing::warn!(message = %failure.message, file = edit.file(), "Dosi's file was not shared");
        }
        let memory = matches!(edit, WorkspaceEdit::Memory(_));
        out.saves.extend(shared.saved(edit, result));
        out.snapshot |= shared.problem(memory).is_some();
        if retry {
            self.retry_later();
        }
    }

    pub(super) fn gone(&mut self, generation: u64, turn: &str, out: &mut Output) -> bool {
        if generation != self.generation
            || !self
                .remote
                .as_ref()
                .is_some_and(|remote| remote.turn == turn && !remote.live())
        {
            return false;
        }
        self.remote = None;
        out.snapshot = true;
        true
    }

    fn drop_strangers(&mut self, out: &mut Output) {
        let Some(devices) = &self.devices else {
            return;
        };
        // A server receipt retires the outbox entry before the chosen
        // computer opens the turn. The ask still owns that waiting period.
        let removed = self
            .asks
            .iter()
            .filter(|ask| ask.state == Asked::Waiting && !devices.contains(&ask.computer.device))
            .map(|ask| ask.turn.clone())
            .collect::<Vec<_>>();
        let strangers = self
            .asks
            .iter()
            .filter(|ask| {
                ask.state == Asked::Waiting
                    && ask.computer.device == self.device
                    && !devices.contains(&ask.from)
            })
            .map(|ask| ask.turn.clone())
            .collect::<Vec<_>>();
        if !removed.is_empty() {
            self.fail_requests(
                &removed,
                text!("Choose one of your computers for Dosi."),
                out,
            );
        }
        for turn in strangers {
            self.withdrawn(&turn, out);
            self.settle_turn(&turn);
            self.append(DosiRecord::Stop { turn }, out);
        }
    }

    fn replay(
        &mut self,
        entries: Vec<DosiEntry>,
        restoring: bool,
        out: &mut Output,
        heard: &mut Vec<Heard>,
    ) {
        for entry in entries {
            self.record(entry, restoring, out, heard);
        }
        // Retire outgoing requests only against the final conversation in this batch.
        if let Some(mut current) = self.conversation.take() {
            self.arrive(&mut current, false, out);
            self.conversation = Some(current);
        }
    }

    fn record(
        &mut self,
        entry: DosiEntry,
        restoring: bool,
        out: &mut Output,
        heard: &mut Vec<Heard>,
    ) {
        let seen = Seen {
            sequence: entry.sequence,
            mine: entry.mine,
            restoring,
        };
        match entry.record {
            DosiRecord::Begin { conversation } => {
                let newer = self
                    .conversation
                    .as_ref()
                    .is_none_or(|current| current.id < conversation);
                if newer && !self.marks.below(&conversation) {
                    self.adopt(conversation.clone(), out);
                }
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.confirmed = true;
                }
            }
            DosiRecord::Turn {
                conversation,
                turn,
                open,
                computer,
                at,
            } => {
                if self.belongs(&conversation, out) {
                    let writer = DosiComputer {
                        device: entry.device,
                        name: computer,
                    };
                    self.record_turn(turn, open, writer, at, seen, out);
                }
            }
            DosiRecord::Stop { turn } => {
                if let Log::Shared(shared) = &mut self.log {
                    shared.outbox.stopped(&turn);
                }
                self.settle_turn(&turn);
                if !self.withdrawn(&turn, out) && !seen.mine {
                    heard.push(Heard::Stopped(turn));
                }
            }
            DosiRecord::Item { conversation, item } => {
                if seen.mine {
                    self.confirm_answer(&conversation, &item, out);
                }
                if self.belongs(&conversation, out)
                    && let Some(answered) = self.record_item(item, seen, &entry.device, out)
                {
                    heard.push(Heard::Answered(answered));
                }
            }
            DosiRecord::Ask {
                conversation,
                computer,
                context,
                voice,
                item,
            } => {
                if !self.belongs(&conversation, out) {
                    return;
                }
                if seen.mine && self.devices.is_none() {
                    // A replay of our cached receipt cannot resolve a later failure.
                    self.retract(&item.turn);
                } else if seen.mine
                    && let Log::Shared(shared) = &mut self.log
                    && shared.outbox.confirmed(&item.turn)
                {
                    self.asks
                        .retain(|ask| ask.turn != item.turn || ask.state != Asked::Failed);
                    if let Some(current) = &mut self.conversation {
                        current.clear_failure(&item.turn);
                    }
                }
                self.record_ask(
                    (computer, entry.device),
                    (context, voice),
                    item,
                    Some(seen),
                    out,
                );
            }
        }
    }

    fn record_turn(
        &mut self,
        turn: String,
        open: bool,
        writer: DosiComputer,
        at: i64,
        seen: Seen,
        out: &mut Output,
    ) {
        if open {
            self.opened(&turn, (!seen.mine).then_some(seen.sequence));
            if !writer.device.is_empty()
                && (self.devices.is_none() || self.current_device(&writer.device))
            {
                self.last = Some(writer.clone());
            }
        }
        if seen.mine {
            return;
        }
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.taken_on(&turn, &writer.name);
        }
        if open {
            let device = Some(writer.device).filter(|device| self.current_device(device));
            self.remote_turn(turn, writer.name, device, at, out);
        } else if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.turn == turn)
        {
            self.remote = None;
            out.snapshot = true;
        }
    }

    fn withdrawn(&mut self, turn: &str, out: &mut Output) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|ask| {
            ask.turn == turn && matches!(ask.state, Asked::Waiting | Asked::Withdrawing)
        }) else {
            return false;
        };
        ask.state = Asked::Withdrawn;
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.withdraw(turn);
        }
        if self.marks.withdraw(turn) {
            self.marked();
        }
        out.snapshot = true;
        true
    }

    fn confirm_answer(&mut self, conversation: &str, item: &DosiItem, out: &mut Output) {
        let DosiBody::Question {
            answer: Some(choices),
            ..
        } = &item.body
        else {
            return;
        };
        if choices.is_empty() {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let recovered = shared.outbox.confirm_answer(conversation, &item.id);
        let Some(current) = self
            .conversation
            .as_mut()
            .filter(|chat| chat.id == conversation)
        else {
            return;
        };
        if recovered {
            current.clear_failure(&item.id);
            out.snapshot = true;
        }
        // A write can be acknowledged across a sequence gap. After restart the
        // receipt is still authoritative even though the outbox is already empty.
        if !current.mine(&item.id)
            && let Ok(confirmed) = current.answer(&item.id, choices.clone())
        {
            out.item(&confirmed);
        }
    }

    fn record_item(
        &mut self,
        mut item: DosiItem,
        seen: Seen,
        writer: &str,
        out: &mut Output,
    ) -> Option<DosiItem> {
        if let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.turn == item.turn)
        {
            remote.last = remote.last.max(item.at);
        }
        if let Some(remote) = self.remote.as_mut() {
            remote.unfinished.retain(|known| known.id != item.id);
        }
        let trusted = self.current_device(writer) && !self.marks.answered(&item.id);
        let current = self.conversation.as_mut()?;
        if current.answered(&item.id) {
            return None;
        }
        if !seen.restoring && !seen.mine && current.mine(&item.id) {
            let DosiBody::Question {
                answer: Some(choices),
                ..
            } = item.body
            else {
                return None;
            };
            if !trusted {
                return None;
            }
            if choices.is_empty() {
                if let Some(closed) = current.close(&item.id) {
                    out.item(&closed);
                }
                return None;
            }
            let answered = current.answer(&item.id, choices).ok()?;
            out.item(&answered);
            if self.marks.answer(&answered.id) {
                self.marked();
            }
            return Some(answered);
        }
        item.canvas_origin((!seen.mine).then_some(writer));
        self.upsert(item, seen, Delivery::Sent, out);
        None
    }

    fn record_ask(
        &mut self,
        (computer, from): (DosiComputer, String),
        (context, voice): (Option<String>, Option<DosiVoice>),
        item: DosiItem,
        seen: Option<Seen>,
        out: &mut Output,
    ) {
        let DosiBody::Person { text, attachments } = &item.body else {
            return;
        };
        if !self.asks.iter().any(|ask| ask.turn == item.turn) {
            let state = if self.marks.withdrawn(&item.turn) {
                if let Some(conversation) = self.conversation.as_mut() {
                    conversation.withdraw(&item.turn);
                }
                Asked::Withdrawn
            } else if self.marks.settled(&item.turn) {
                Asked::Taken
            } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.stopping(&item.turn))
            {
                Asked::Withdrawing
            } else {
                Asked::Waiting
            };
            self.asks.push(Ask {
                turn: item.turn.clone(),
                item: item.id.clone(),
                computer,
                from,
                text: text.clone(),
                attachments: attachments.clone(),
                context,
                voice,
                state,
            });
            self.bound_asks();
            out.snapshot = true;
        }
        if let Some(seen) = seen {
            self.upsert(item, seen, Delivery::Waiting, out);
        } else if let Some(current) = self.conversation.as_mut() {
            current.insert_local(item.clone(), Delivery::Waiting);
            out.item(&item);
        }
    }

    fn upsert(&mut self, item: DosiItem, seen: Seen, delivery: Delivery, out: &mut Output) {
        let Some(current) = self.conversation.as_mut() else {
            return;
        };
        let id = (!seen.restoring).then(|| item.id.clone());
        if current.upsert(item, seen.sequence, seen.mine, seen.restoring, delivery)
            && let Some(item) = id.and_then(|id| current.item(&id))
        {
            out.item(item);
        }
    }

    fn belongs(&mut self, conversation: &str, out: &mut Output) -> bool {
        match &self.conversation {
            Some(current) if current.id == conversation => true,
            Some(current) if current.confirmed || current.id.as_str() > conversation => false,
            _ if self.marks.below(conversation) => false,
            _ => {
                self.adopt(conversation.to_owned(), out);
                true
            }
        }
    }

    fn adopt(&mut self, id: String, out: &mut Output) {
        self.leave();
        let started = conversation::time_of(&id).unwrap_or_else(conversation::now);
        self.conversation = Some(Conversation::new(id, started));
        out.snapshot = true;
    }

    fn remote_turn(
        &mut self,
        turn: String,
        computer: String,
        device: Option<String>,
        at: i64,
        out: &mut Output,
    ) {
        match self.remote.as_mut().filter(|remote| remote.turn == turn) {
            Some(remote) => remote.last = remote.last.max(at),
            None => {
                self.remote = Some(Remote {
                    turn: turn.clone(),
                    computer,
                    device,
                    last: at,
                    stopping: None,
                    unfinished: Vec::new(),
                });
            }
        }
        let left = self
            .remote
            .as_ref()
            .filter(|remote| remote.live())
            .map(|remote| REMOTE_LIFE - (conversation::now() - remote.last));
        match left {
            Some(left) => {
                let wait = Duration::from_millis(u64::try_from(left).unwrap_or_default())
                    + Duration::from_secs(1);
                self.later(
                    wait,
                    Message::Gone {
                        generation: self.generation,
                        turn,
                    },
                );
            }
            None => self.remote = None,
        }
        out.snapshot = true;
    }

    fn bound_asks(&mut self) {
        while self.asks.len() > MAX_ASKS {
            let done = self
                .asks
                .iter()
                .position(|ask| !matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
                .unwrap_or(0);
            self.asks.remove(done);
        }
    }
}

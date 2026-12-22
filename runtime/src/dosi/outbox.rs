use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::PathBuf,
};

use serde::{Deserialize, Serialize};

use super::{DosiBody, DosiItem, DosiRecord, chat::MAX_WAITING};
use crate::{Error, Result};

const MAX_PENDING: usize = 512;
const EXTRA_REPLY_BYTES: usize = 4 * 1024 * 1024;
const MAX_BYTES: usize = 1024 * 1024;

// Spoken turns belong to a live talk. Replaying them after a restart could run an
// interrupted command, and saving them would put a disk flush before the first reply.
// An answer in `answers` goes to another computer and is saved there as words for review.
// Any other answers a question of this computer, which acts on it as soon as it is saved.
fn durable(record: &DosiRecord, answers: &BTreeMap<String, Failed>) -> bool {
    typed_turn(record).is_some()
        || matches!(record, DosiRecord::Stop { .. })
        || record
            .answer_id()
            .is_some_and(|id| !answers.contains_key(id))
}

fn typed_turn(record: &DosiRecord) -> Option<&str> {
    match record {
        DosiRecord::Ask {
            item, voice: None, ..
        } => Some(&item.turn),
        _ => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Failed {
    pub conversation: String,
    pub item: DosiItem,
    pub notice: DosiItem,
}

pub(super) struct Retired {
    /// What came back before.
    pub earlier: VecDeque<Failed>,
    /// Answers without a receipt.
    pub answers: BTreeMap<String, Failed>,
    /// Typed messages, with whether they may have arrived.
    pub typed: Vec<(DosiItem, bool)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved<Failures = VecDeque<Failed>, Requests = VecDeque<DosiRecord>> {
    failed: Failures,
    attempted: Option<String>,
    requests: Requests,
}

enum Change<'a> {
    Dispatch,
    Withdraw(&'a str),
    Checkpoint,
}

#[derive(Default, PartialEq, Eq)]
enum Head {
    #[default]
    Ready,
    Writing,
    Retry,
    Retired,
}

pub(super) struct Outbox {
    path: PathBuf,
    failed: VecDeque<Failed>,
    answers: BTreeMap<String, Failed>,
    pending: VecDeque<DosiRecord>,
    head: Head,
    recovering: bool,
    attempted: Option<String>,
    checkpoint_due: bool,
}

impl Outbox {
    pub(super) fn open(path: PathBuf) -> Self {
        let saved = std::fs::metadata(&path)
            .ok()
            .filter(|info| info.len() <= MAX_BYTES as u64)
            .and_then(|_| kodosi_os::fs::read_private(&path).ok().flatten())
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        let answers = BTreeMap::new();
        let pending = saved
            .requests
            .into_iter()
            .filter(|record| durable(record, &answers))
            .take(MAX_PENDING)
            .collect::<VecDeque<_>>();
        Self {
            path,
            recovering: !pending.is_empty() || !saved.failed.is_empty(),
            failed: saved.failed,
            answers,
            pending,
            attempted: saved.attempted,
            checkpoint_due: false,
            head: Head::Ready,
        }
    }

    pub(super) fn failures(&self) -> impl Iterator<Item = &Failed> {
        self.failed.iter()
    }

    pub(super) fn fail(&mut self, turns: &[String], failures: Vec<Failed>) {
        let mut save = !failures.is_empty() || self.checkpoint_due;
        for turn in turns {
            save |= self.forget(turn);
        }
        if save {
            self.failed
                .retain(|old| !failures.iter().any(|new| new.item.turn == old.item.turn));
            self.failed.extend(failures);
            self.failed.retain_back(MAX_WAITING);
            self.checkpoint();
        }
    }

    pub(super) fn requests(&self) -> impl Iterator<Item = &DosiRecord> {
        self.pending
            .iter()
            .skip(usize::from(self.head == Head::Retired))
            .filter(|record| durable(record, &self.answers))
    }

    pub(super) fn retrying(&self) -> bool {
        self.head == Head::Retry
    }

    pub(super) fn recovering(&self) -> bool {
        self.recovering
    }

    pub(super) fn reset(&mut self) {
        if self.head == Head::Retired {
            self.pending.pop_front();
        }
        self.pending.retain(|record| durable(record, &self.answers));
        self.failed
            .extend(std::mem::take(&mut self.answers).into_values());
        self.head = Head::Ready;
        // Even an empty outbox can receive a withdrawal while the old chat is on screen.
        self.recovering = true;
    }

    pub(super) fn writing(&self) -> bool {
        matches!(self.head, Head::Writing | Head::Retired)
    }

    fn room(&self, count: usize) -> bool {
        self.pending.len() + count <= MAX_PENDING
    }

    pub(super) fn begin_with(
        &mut self,
        conversation: String,
        request: DosiRecord,
    ) -> Result<Option<DosiRecord>> {
        if !self.room(2) {
            return Err(Error::Busy);
        }
        self.pending.push_back(DosiRecord::Begin { conversation });
        let result = self.push(request);
        if result.is_err() {
            self.pending.pop_back();
        }
        result
    }

    // Only the words go to disk. A recovered answer may represent terminal input
    // and must never be dispatched again without the person's explicit choice.
    pub(super) fn answer(&mut self, item: DosiItem, review: Failed) -> Result<Option<DosiRecord>> {
        if !self.room(1) || self.answers.contains_key(&item.id) || self.answers.len() >= MAX_WAITING
        {
            return Err(Error::Busy);
        }
        let conversation = review.conversation.clone();
        let prior = self
            .failed
            .iter()
            .position(|f| f.item.turn == item.id)
            .and_then(|i| self.failed.remove(i));
        self.answers.insert(item.id.clone(), review);
        if let Err(error) = self.save(Change::Checkpoint) {
            self.answers.remove(&item.id);
            self.failed.extend(prior);
            return Err(error.into());
        }
        self.pending
            .push_back(DosiRecord::Item { conversation, item });
        Ok(self.next())
    }

    pub(super) fn sending_answer(&self) -> bool {
        !self.answers.is_empty()
    }

    pub(super) fn push(&mut self, mut record: DosiRecord) -> Result<Option<DosiRecord>> {
        if !self.room(1) {
            return Err(Error::Busy);
        }
        let extra = record.extra_reply_bytes();
        if extra > 0 {
            let queued: usize = self.pending.iter().map(DosiRecord::extra_reply_bytes).sum();
            if queued + extra > EXTRA_REPLY_BYTES {
                record.shorten_reply();
            }
        }
        let save = durable(&record, &self.answers);
        self.pending.push_back(record);
        if save && let Err(error) = self.save(Change::Dispatch) {
            self.pending.pop_back();
            return Err(error.into());
        }
        Ok(self.next())
    }

    fn save(&mut self, change: Change<'_>) -> io::Result<()> {
        let requests = self
            .requests()
            .filter(|record| !matches!(change, Change::Withdraw(turn) if typed_turn(record) == Some(turn)))
            .collect::<Vec<_>>();
        if requests.is_empty()
            && self.failed.is_empty()
            && self.answers.is_empty()
            && !matches!(change, Change::Withdraw(_))
        {
            match std::fs::remove_file(&self.path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => result?,
            }
            self.attempted = None;
            self.checkpoint_due = false;
            return Ok(());
        }
        let attempted = match change {
            Change::Dispatch if !self.recovering && !self.writing() => {
                self.pending.front().and_then(typed_turn)
            }
            _ => self.attempted.as_deref().filter(|turn| {
                requests.first().and_then(|record| typed_turn(record)) == Some(*turn)
            }),
        };
        let saved = Saved {
            failed: self
                .failed
                .iter()
                .chain(self.answers.values())
                .collect::<Vec<_>>(),
            attempted: attempted.map(str::to_owned),
            requests,
        };
        let bytes = serde_json::to_vec(&saved)?;
        if bytes.len() > MAX_BYTES {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        kodosi_os::fs::write_private_queue(&self.path, &bytes)?;
        self.attempted = saved.attempted;
        self.checkpoint_due = false;
        Ok(())
    }

    fn checkpoint(&mut self) {
        if let Err(error) = self.save(Change::Checkpoint) {
            self.checkpoint_due = true;
            tracing::warn!(%error, "Dosi could not update its outgoing messages");
        }
    }

    pub(super) fn next(&mut self) -> Option<DosiRecord> {
        if self.writing() || self.recovering {
            return None;
        }
        let unmarked = self
            .pending
            .front()
            .and_then(typed_turn)
            .is_some_and(|turn| self.attempted.as_deref() != Some(turn));
        if (unmarked || self.checkpoint_due)
            && let Err(error) = self.save(Change::Dispatch)
        {
            tracing::warn!(%error, "Dosi could not mark an outgoing message for delivery");
            self.head = Head::Retry;
            return None;
        }
        let Some(record) = self.pending.front().cloned() else {
            self.head = Head::Ready;
            return None;
        };
        self.head = Head::Writing;
        Some(record)
    }

    pub(super) fn rejected(&mut self, retry: bool) -> Option<DosiRecord> {
        if self.head == Head::Writing {
            // The asking computer takes an answer only once, so a second try cannot type its keys again.
            if retry {
                self.head = Head::Retry;
                return None;
            }
            if let Some(review) = self
                .pending
                .front()
                .and_then(DosiRecord::answer_id)
                .and_then(|id| self.answers.remove(id))
            {
                self.failed.push_back(review);
                if self.failed.len() > MAX_WAITING {
                    self.failed.retain_back(MAX_WAITING);
                    self.checkpoint();
                }
            }
            if matches!(self.pending.front(), Some(DosiRecord::Ask { .. })) {
                self.head = Head::Ready;
                return self.pending.front().cloned();
            }
        }
        self.complete()
    }

    pub(super) fn complete(&mut self) -> Option<DosiRecord> {
        let head = std::mem::take(&mut self.head);
        let record = self.pending.pop_front()?;
        if durable(&record, &self.answers) && self.pending.front().and_then(typed_turn).is_none() {
            self.checkpoint();
        }
        (head != Head::Retired).then_some(record)
    }

    pub(super) fn confirmed(&mut self, turn: &str) -> bool {
        let count = self.failed.len();
        self.failed.retain(|failed| failed.item.turn != turn);
        let restored = self.failed.len() != count;
        if self.forget(turn) || restored {
            self.checkpoint();
        }
        restored
    }

    pub(super) fn confirm_answer(&mut self, conversation: &str, question: &str) -> bool {
        let matches = |f: &Failed| f.conversation == conversation && f.item.turn == question;
        if self.answers.get(question).is_some_and(matches) {
            self.answers.remove(question);
            // A sync can carry the receipt before the original write returns.
            if let Some(i) = self
                .pending
                .iter()
                .position(|r| r.answer_id() == Some(question))
            {
                self.remove(i);
            }
        } else if let Some(i) = self.failed.iter().position(matches) {
            self.failed.remove(i);
        } else {
            return false;
        }
        self.checkpoint();
        true
    }

    fn index(&self, turn: &str) -> Option<usize> {
        self.pending
            .iter()
            .position(|record| matches!(record, DosiRecord::Ask { item, .. } if item.turn == turn))
    }

    pub(super) fn stopping(&self, turn: &str) -> bool {
        self.requests()
            .any(|record| matches!(record, DosiRecord::Stop { turn: id } if id == turn))
    }

    pub(super) fn stopped(&mut self, turn: &str) {
        if let Some(index) = self
            .pending
            .iter()
            .position(|record| matches!(record, DosiRecord::Stop { turn: id } if id == turn))
        {
            self.remove(index);
            self.checkpoint();
        }
    }

    // A dispatched request and its withdrawal must never both be absent on disk.
    pub(super) fn cancel(&mut self, turn: &str) -> Result<bool> {
        let index = self.index(turn);
        let is_typed = index.is_some_and(|index| typed_turn(&self.pending[index]).is_some());
        let sent = match index {
            None => true,
            Some(_) if is_typed => self.attempted.as_deref() == Some(turn),
            Some(index) => index == 0 && self.head != Head::Ready,
        };
        let slot = usize::from(self.writing());
        if sent {
            if !self.room(1) {
                return Err(Error::Busy);
            }
            self.pending.insert(
                slot,
                DosiRecord::Stop {
                    turn: turn.to_owned(),
                },
            );
        }
        if (sent || is_typed)
            && let Err(error) = self.save(Change::Withdraw(turn))
        {
            if sent {
                self.pending.remove(slot);
            }
            return Err(error.into());
        }
        self.forget(turn);
        Ok(sent)
    }

    pub(super) fn retract(&mut self, turn: &str) {
        if self.forget(turn) {
            self.checkpoint();
        }
    }

    fn forget(&mut self, turn: &str) -> bool {
        let Some(index) = self.index(turn) else {
            return false;
        };
        let save = typed_turn(&self.pending[index]).is_some();
        self.remove(index);
        save
    }

    fn remove(&mut self, index: usize) {
        if index == 0 && self.writing() {
            self.head = Head::Retired;
        } else {
            self.pending.remove(index);
            if index == 0 {
                self.head = Head::Ready;
            }
        }
    }

    /// Nothing goes to a chat before `id` any more. The caller saves what it keeps of the rest with `fail`.
    pub(super) fn retire(&mut self, id: &str) -> Retired {
        let mut typed = Vec::new();
        let skip = usize::from(self.head == Head::Retired);
        for i in (skip..self.pending.len()).rev() {
            let record = &self.pending[i];
            match record {
                DosiRecord::Ask {
                    conversation, item, ..
                } if conversation.as_str() < id => {
                    if typed_turn(record).is_some() {
                        typed.push((item.clone(), self.attempted.as_ref() == Some(&item.turn)));
                    }
                }
                DosiRecord::Item { conversation, item }
                    if conversation.as_str() < id && self.answers.contains_key(&item.id) => {}
                _ => continue,
            }
            self.remove(i);
        }
        typed.reverse();
        let retired = Retired {
            earlier: std::mem::take(&mut self.failed),
            answers: std::mem::take(&mut self.answers),
            typed,
        };
        self.checkpoint_due |=
            !retired.earlier.is_empty() || !retired.answers.is_empty() || !retired.typed.is_empty();
        retired
    }

    pub(super) fn recovered(&mut self, begin: Option<String>) -> Option<String> {
        if !std::mem::take(&mut self.recovering) {
            return None;
        }
        let uncertain = self.attempted.clone().filter(|turn| {
            matches!(self.pending.front(), Some(DosiRecord::Ask { item, .. }) if item.turn == *turn)
        });
        // Without it, the other devices drop everything that is written to this chat.
        if let Some(conversation) = begin {
            self.pending.push_front(DosiRecord::Begin { conversation });
        }
        uncertain
    }
}

impl DosiRecord {
    pub(super) fn answer_id(&self) -> Option<&str> {
        if let Self::Item { item, .. } = self
            && let DosiBody::Question {
                answer: Some(choices),
                ..
            } = &item.body
            && !choices.is_empty()
        {
            return Some(&item.id);
        }
        None
    }
}

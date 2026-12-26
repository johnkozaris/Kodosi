//! The conversation log that the devices of an account share through the server: how far this
//! device has read it, and what it still writes to it.

use tokio::time::Instant;

use super::{
    DosiBody, DosiRecord, MAX_MESSAGE_BYTES,
    chat::Account,
    conversation::{MAX_TEXT_BYTES, clip},
    outbox::Outbox,
    store::Store,
};
use crate::{Result, network::Backoff, text::Text};

const REASONING_BYTES: usize = 8 * 1024;
const TOOL_BYTES: usize = 4 * 1024;

pub(super) struct Shared {
    pub account: Account,
    pub outbox: Outbox,
    /// How far the log is known here, once it was read.
    synced: Option<u64>,
    /// The newest record that the server told of.
    heard: u64,
    reading: bool,
    /// There may be more than the read that runs brings.
    behind: bool,
    pub problem: Option<Text>,
    /// The server has another log than the one that is saved here, which stays until that is read.
    pub replacing: bool,
    backoff: Backoff,
    /// The server gets a rest after something failed.
    rests_until: Option<Instant>,
}

impl Shared {
    pub(super) fn new(account: Account, synced: Option<u64>, store: &Store) -> Self {
        Self {
            outbox: store.outbox(account.user, &account.device),
            account,
            synced,
            heard: 0,
            reading: false,
            behind: true,
            problem: None,
            replacing: false,
            backoff: Backoff::new(),
            rests_until: None,
        }
    }

    pub(super) const fn synced(&self) -> Option<u64> {
        self.synced
    }

    /// Something worked, or may work again.
    pub(super) const fn resume(&mut self) {
        self.backoff.worked();
        self.rests_until = None;
    }

    pub(super) fn pause(&mut self) {
        self.rests_until = Some(Instant::now() + self.backoff.wait());
    }

    pub(super) const fn due(&self) -> Option<Instant> {
        self.rests_until
    }

    pub(super) fn rests(&mut self) -> bool {
        self.rests_until.take_if(|until| *until <= Instant::now());
        self.rests_until.is_some()
    }

    pub(super) fn push(&mut self, record: DosiRecord) -> Result<()> {
        self.outbox.push(fit(record))
    }

    pub(super) fn begin_with(&mut self, conversation: String, request: DosiRecord) -> Result<()> {
        self.outbox.begin_with(conversation, fit(request))
    }

    /// The server has a record from here. Says whether it is the next one of the log.
    pub(super) fn written(&mut self, sequence: u64) -> bool {
        self.resume();
        let next = self.synced.is_some_and(|synced| synced + 1 == sequence);
        if next {
            self.synced = Some(sequence);
        }
        self.hear(Some(sequence));
        next
    }

    /// The server is there and says that the log changed, up to `sequence` if it knows.
    pub(super) fn hear(&mut self, sequence: Option<u64>) {
        self.rests_until = None;
        match sequence {
            Some(sequence) => {
                self.heard = self.heard.max(sequence);
                self.behind |= self.reading && Some(sequence) > self.synced;
            }
            None => self.behind = true,
        }
    }

    /// The next record of the log can be the one that is on its way from here. That needs no read.
    pub(super) fn wants_read(&self) -> bool {
        let missing = |synced: u64| !self.outbox.writing() && self.heard > synced;
        !self.reading && (self.behind || self.synced.is_none_or(missing))
    }

    /// Whether the log is known here to its end.
    pub(super) fn is_read(&self) -> bool {
        !self.reading && !self.wants_read()
    }

    /// Starts a read, and says after which record.
    pub(super) fn read(&mut self) -> u64 {
        self.reading = true;
        self.behind = false;
        self.synced.unwrap_or_default()
    }

    pub(super) fn read_to(&mut self, sequence: u64) {
        self.resume();
        self.reading = false;
        self.problem = None;
        self.replacing = false;
        self.heard = self.synced.unwrap_or_default().max(sequence);
        self.synced = Some(self.heard);
    }

    /// Says whether the person does not know the problem yet.
    pub(super) fn read_failed(&mut self, problem: Text) -> bool {
        self.pause();
        self.reading = false;
        self.behind = true;
        let news = self.problem.as_ref() != Some(&problem);
        self.problem = Some(problem);
        news
    }

    pub(super) fn reset(&mut self) {
        self.synced = None;
        self.heard = 0;
        self.replacing = true;
        self.reading = false;
        self.behind = true;
        self.outbox.reset();
    }
}

fn shorten(text: &mut String, limit: usize) {
    if text.len() > limit {
        *text = clip(text, limit);
    }
}

fn fit(mut record: DosiRecord) -> DosiRecord {
    let item = match &mut record {
        DosiRecord::Ask { context, item, .. } => {
            if let Some(context) = context {
                shorten(context, TOOL_BYTES);
            }
            item
        }
        DosiRecord::Item { item, .. } => item,
        _ => return record,
    };
    match &mut item.body {
        DosiBody::Person { text, .. } => shorten(text, MAX_MESSAGE_BYTES),
        DosiBody::Text { text, .. } => shorten(text, MAX_TEXT_BYTES),
        DosiBody::Reasoning { text, .. } => shorten(text, REASONING_BYTES),
        DosiBody::Tool { text, output, .. } => {
            for value in [text, output].into_iter().flatten() {
                shorten(value, TOOL_BYTES);
            }
        }
        _ => {}
    }
    record
}

impl DosiRecord {
    pub(super) fn extra_reply_bytes(&self) -> usize {
        if let Self::Item { item, .. } = self
            && let DosiBody::Text { text, .. } = &item.body
        {
            text.len().saturating_sub(MAX_MESSAGE_BYTES)
        } else {
            0
        }
    }

    pub(crate) fn shorten_reply(&mut self) -> bool {
        let Self::Item { item, .. } = self else {
            return false;
        };
        let DosiBody::Text { text, .. } = &mut item.body else {
            return false;
        };
        let before = text.len();
        shorten(text, MAX_MESSAGE_BYTES);
        text.len() < before
    }
}

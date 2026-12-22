use std::collections::{HashSet, VecDeque};

use uuid::Uuid;

use super::{DosiBody, DosiItem, DosiPage};

#[cfg(feature = "host")]
mod reading;
#[cfg(feature = "host")]
mod turn;

#[cfg(feature = "host")]
pub(crate) use reading::SEARCH_LIMIT;

pub(super) const MAX_ITEMS: usize = 1000;
pub(super) const MAX_TEXT_BYTES: usize = 256 * 1024;
const WINDOW_ITEMS: usize = 60;
const WINDOW_BYTES: usize = 256 * 1024;
const PAGE_ITEMS: usize = 40;

struct Entry {
    item: DosiItem,
    sequence: Option<u64>,
    mine: bool,
    delivery: Delivery,
}

// The person sees queued and failed messages, but the agent can read only delivered ones.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Delivery {
    Waiting,
    Failed,
    Sent,
}

fn blank_reply(item: &DosiItem) -> bool {
    matches!(&item.body, DosiBody::Text { text, live: true, .. } if text.trim().is_empty())
}

pub(super) struct Conversation {
    pub id: String,
    pub started_at: i64,
    pub confirmed: bool,
    entries: VecDeque<Entry>,
    withdrawn: HashSet<String>,
    writers: VecDeque<(String, String)>,
    #[cfg(feature = "host")]
    running: turn::Running,
}

pub(super) fn now() -> i64 {
    i64::try_from(crate::identity::now_ms()).unwrap_or(i64::MAX)
}

pub(super) fn time_of(id: &str) -> Option<i64> {
    let (seconds, nanos) = Uuid::parse_str(id).ok()?.get_timestamp()?.to_unix();
    i64::try_from(seconds)
        .ok()?
        .checked_mul(1000)?
        .checked_add(i64::from(nanos / 1_000_000))
}

pub(super) fn clip(text: &str, bytes: usize) -> String {
    let mut result = String::with_capacity(text.len().min(bytes));
    append_clipped(&mut result, text, bytes);
    result
}

pub(super) fn append_clipped(current: &mut String, text: &str, bytes: usize) -> bool {
    if current.len() + text.len() <= bytes {
        current.push_str(text);
        return false;
    }
    let mark = if bytes >= '…'.len_utf8() { "…" } else { "" };
    let end = bytes - mark.len();
    if current.len() > end {
        current.truncate(current.floor_char_boundary(end));
    } else {
        current.push_str(&text[..text.floor_char_boundary(end - current.len())]);
    }
    current.push_str(mark);
    true
}

impl Conversation {
    pub(super) fn begun(id: String) -> Self {
        let started_at = time_of(&id).unwrap_or_else(now);
        Self {
            confirmed: true,
            ..Self::new(id, started_at)
        }
    }

    pub(super) fn new(id: String, started_at: i64) -> Self {
        Self {
            id,
            started_at,
            confirmed: false,
            entries: VecDeque::new(),
            withdrawn: HashSet::new(),
            writers: VecDeque::new(),
            #[cfg(feature = "host")]
            running: turn::Running::default(),
        }
    }

    fn shown(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(|entry| !self.withdrawn.contains(&entry.item.turn) && !blank_reply(&entry.item))
    }

    pub(super) fn items(&self) -> impl DoubleEndedIterator<Item = &DosiItem> {
        self.shown()
            .filter(|entry| entry.delivery == Delivery::Sent)
            .map(|entry| &entry.item)
    }

    pub(super) fn item(&self, id: &str) -> Option<&DosiItem> {
        self.entries
            .iter()
            .map(|entry| &entry.item)
            .find(|item| item.id == id)
    }

    pub(super) fn mine(&self, id: &str) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.item.id == id && entry.mine)
    }

    pub(super) fn answered(&self, id: &str) -> bool {
        self.entries.iter().any(|entry| {
            entry.item.id == id
                && matches!(
                    entry.item.body,
                    DosiBody::Question {
                        answer: Some(_),
                        ..
                    }
                )
        })
    }

    pub(super) fn withdraw(&mut self, turn: &str) {
        self.withdrawn.insert(turn.to_owned());
    }

    pub(super) fn reveal(&mut self, turn: &str) {
        self.withdrawn.remove(turn);
    }

    pub(super) fn clear_failure(&mut self, turn: &str) {
        self.entries
            .retain(|entry| entry.delivery != Delivery::Failed || entry.item.turn != turn);
    }

    pub(super) fn show_failure(&mut self, item: DosiItem, notice: DosiItem) {
        self.entries.retain(|entry| entry.item.id != item.id);
        // A message from an earlier chat stands where it came back.
        let after = if item.id < self.id {
            &notice.id
        } else {
            &item.id
        };
        let at = self
            .entries
            .iter()
            .position(|entry| entry.item.id > *after)
            .unwrap_or(self.entries.len());
        for (index, item) in [item, notice].into_iter().enumerate() {
            self.entries.insert(
                at + index,
                Entry {
                    item,
                    sequence: None,
                    mine: true,
                    delivery: Delivery::Failed,
                },
            );
        }
        self.bound();
    }

    pub(super) fn place(&mut self, item: DosiItem) {
        self.insert_local(item, Delivery::Sent);
    }

    pub(super) fn insert_local(&mut self, item: DosiItem, delivery: Delivery) {
        self.entries.push_back(Entry {
            item,
            sequence: None,
            mine: true,
            delivery,
        });
        self.bound();
    }

    pub(super) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.item.turn == turn && e.delivery == Delivery::Waiting)
        {
            entry.delivery = Delivery::Sent;
            // Another computer can start this turn after a provider has caught up
            // past the original request. Include it once at the opening sequence.
            entry.mine = sequence.is_none();
            entry.sequence = sequence.or(entry.sequence);
        }
    }

    pub(super) fn taken_on(&mut self, turn: &str, computer: &str) {
        if !self.writers.iter().any(|(known, _)| known == turn) {
            self.writers
                .push_back((turn.to_owned(), computer.to_owned()));
            self.writers.retain_back(MAX_ITEMS);
        }
        for entry in self
            .entries
            .iter_mut()
            .filter(|entry| entry.item.turn == turn)
        {
            entry.item.computer = Some(computer.to_owned());
        }
    }

    pub(super) fn upsert(
        &mut self,
        mut item: DosiItem,
        sequence: u64,
        mine: bool,
        restoring: bool,
        delivery: Delivery,
    ) -> bool {
        item.computer = self
            .writers
            .iter()
            .rev()
            .find(|(turn, _)| *turn == item.turn)
            .map(|(_, computer)| computer.clone());
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.item.id == item.id)
        {
            entry.sequence = Some(entry.sequence.map_or(sequence, |known| known.max(sequence)));
            if (mine && !restoring) || entry.item == item {
                return false;
            }
            entry.item = item;
            entry.mine &= mine;
            return true;
        }
        let position = self
            .entries
            .iter()
            .position(|entry| entry.sequence.is_none_or(|known| known > sequence))
            .unwrap_or(self.entries.len());
        self.entries.insert(
            position,
            Entry {
                item,
                sequence: Some(sequence),
                mine,
                delivery,
            },
        );
        self.bound();
        true
    }

    fn bound(&mut self) {
        self.entries.retain_back(MAX_ITEMS);
    }

    fn find(&mut self, id: &str) -> Option<&mut DosiItem> {
        self.entries
            .iter_mut()
            .rev()
            .map(|entry| &mut entry.item)
            .find(|item| item.id == id)
    }

    pub(super) fn answer(
        &mut self,
        id: &str,
        choices: Vec<String>,
    ) -> Result<DosiItem, crate::text::Text> {
        let item = self
            .find(id)
            .ok_or_else(|| text!("This question is closed."))?;
        Self::set_answer(item, choices)?;
        Ok(item.clone())
    }

    pub(super) fn propose(
        &self,
        id: &str,
        choices: Vec<String>,
    ) -> Result<DosiItem, crate::text::Text> {
        let mut item = self
            .item(id)
            .ok_or_else(|| text!("This question is closed."))?
            .clone();
        Self::set_answer(&mut item, choices)?;
        Ok(item)
    }

    fn set_answer(item: &mut DosiItem, choices: Vec<String>) -> Result<(), crate::text::Text> {
        let closed = || text!("This question is closed.");
        let DosiBody::Question {
            answer,
            options,
            multiple,
            ..
        } = &mut item.body
        else {
            return Err(closed());
        };
        if answer.is_some() {
            return Err(closed());
        }
        let own = choices
            .iter()
            .filter(|choice| !options.contains(choice))
            .count();
        let distinct = choices.iter().collect::<HashSet<_>>().len() == choices.len();
        if choices.is_empty() || own > 1 || !distinct || (!*multiple && choices.len() > 1) {
            return Err(text!(
                "Choose from the answers, and add at most one of your own."
            ));
        }
        *answer = Some(choices);
        Ok(())
    }

    pub(super) fn close(&mut self, id: &str) -> Option<DosiItem> {
        let item = self.find(id)?;
        let DosiBody::Question { answer, .. } = &mut item.body else {
            return None;
        };
        if answer.is_some() {
            return None;
        }
        *answer = Some(Vec::new());
        Some(item.clone())
    }

    pub(super) fn window(&self) -> (Vec<DosiItem>, bool) {
        let page = history(self.shown().rev(), WINDOW_ITEMS);
        (page.items, page.earlier)
    }

    pub(super) fn page(&self, before: &str) -> DosiPage {
        let older = self
            .shown()
            .rev()
            .skip_while(|entry| entry.item.id != before)
            .skip(1);
        history(older, PAGE_ITEMS)
    }
}

fn history<'a>(newest_first: impl Iterator<Item = &'a Entry>, limit: usize) -> DosiPage {
    let mut items = Vec::new();
    let mut bytes = 0;
    let mut earlier = false;
    for entry in newest_first {
        let size = size(&entry.item);
        if items.len() == limit || (!items.is_empty() && bytes + size > WINDOW_BYTES) {
            earlier = true;
            break;
        }
        bytes += size;
        items.push(entry.item.clone().shown());
    }
    items.reverse();
    DosiPage { items, earlier }
}

fn size(item: &DosiItem) -> usize {
    match &item.body {
        DosiBody::Person { text, attachments } => {
            text.len()
                + attachments
                    .iter()
                    .map(|file| file.name.len() + file.sha256.len())
                    .sum::<usize>()
        }
        DosiBody::Text { text, .. } | DosiBody::Reasoning { text, .. } => text.len(),
        DosiBody::Tool { text, output, .. } => {
            text.as_ref().map_or(0, String::len) + output.as_ref().map_or(0, String::len)
        }
        DosiBody::Question {
            question,
            options,
            keys,
            answer,
            ..
        } => std::iter::once(question)
            .chain(options)
            .chain(keys)
            .chain(answer.iter().flatten())
            .map(String::len)
            .sum(),
        DosiBody::Notice { text, .. } => text.as_ref().map_or(0, String::len),
    }
    .saturating_add(128)
}

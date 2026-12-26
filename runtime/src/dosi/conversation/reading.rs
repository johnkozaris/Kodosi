//! What Dosi's agent reads of the conversation: earlier words, and those from other computers.

use std::borrow::Cow;

use super::{Conversation, Delivery, clip};
use crate::dosi::{DosiAttachment, DosiBody, DosiFound, DosiItem};

pub(crate) const SEARCH_LIMIT: usize = 8;
const FOUND_BYTES: usize = 600;
const NEIGHBORS: usize = 2;
const READ_MESSAGE_BYTES: usize = 3 * 1024;

impl Conversation {
    pub(in crate::dosi) fn latest(&self) -> u64 {
        self.entries
            .iter()
            .filter_map(|entry| entry.sequence)
            .max()
            .unwrap_or_default()
    }

    pub(in crate::dosi) fn foreign_since(&self, seen: u64) -> Vec<&DosiItem> {
        self.shown()
            .filter(|entry| {
                matches!(entry.delivery, Delivery::Sent)
                    && !entry.mine
                    && entry.sequence.is_some_and(|sequence| sequence > seen)
            })
            .map(|entry| &entry.item)
            .collect()
    }

    fn messages(&self) -> impl DoubleEndedIterator<Item = (&DosiItem, bool, Cow<'_, str>)> {
        self.items().filter_map(|item| {
            let (person, text) = match &item.body {
                DosiBody::Person {
                    text, attachments, ..
                } => (true, DosiAttachment::words(text, attachments)),
                DosiBody::Text {
                    text, live: false, ..
                } => (false, Cow::Borrowed(text.as_str())),
                DosiBody::Question {
                    question,
                    answer: Some(answer),
                    ..
                } => (
                    false,
                    Cow::Owned(format!("{question} ({})", answer.join(", "))),
                ),
                _ => return None,
            };
            Some((item, person, text))
        })
    }

    pub(in crate::dosi) fn search(&self, words: &str) -> Vec<DosiFound> {
        let words = words
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        self.messages()
            .rev()
            .filter_map(|(item, person, text)| {
                let lower = text.to_lowercase();
                let first = words.iter().map(|word| lower.find(word)).min()??;
                Some(DosiFound {
                    id: item.id.clone(),
                    at: item.at,
                    person,
                    text: around(&text, original_byte(&text, first)),
                })
            })
            .take(SEARCH_LIMIT)
            .collect()
    }

    pub(in crate::dosi) fn read(&self, id: &str) -> Option<Vec<DosiFound>> {
        let at = self.messages().position(|(item, _, _)| item.id == id)?;
        Some(
            self.messages()
                .skip(at.saturating_sub(NEIGHBORS))
                .take(at.min(NEIGHBORS) + 1 + NEIGHBORS)
                .map(|(item, person, text)| DosiFound {
                    id: item.id.clone(),
                    at: item.at,
                    person,
                    text: clip(&text, READ_MESSAGE_BYTES),
                })
                .collect(),
        )
    }
}

fn around(text: &str, at: usize) -> String {
    let start = text.floor_char_boundary(at.saturating_sub(FOUND_BYTES / 3));
    let end = text.floor_char_boundary((start + FOUND_BYTES).min(text.len()));
    let part = text[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{}{part}{}",
        if start > 0 { "…" } else { "" },
        if end < text.len() { "…" } else { "" }
    )
}

fn original_byte(text: &str, lowercase_byte: usize) -> usize {
    let mut end = 0;
    for (at, ch) in text.char_indices() {
        end += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
        if end > lowercase_byte {
            return at;
        }
    }
    text.len()
}

//! What an agent said to one message, and what it showed for it.

use super::{Chat, MOST_SHOWS};
use crate::{
    agents::{Said, Spoken, last_words, no_answer},
    chat::items::{ChatBody, ChatItem, ChatNote, TurnEnd},
    text::Text,
};

impl Chat {
    /// Notes that a file is on the canvas. It has one row in the chat, also when it is shown again.
    pub(in crate::chat::host) fn showed(&mut self, key: String, name: String) {
        let mut rows = self.items.iter().map(|item| &item.body);
        if !rows
            .any(|body| matches!(body, ChatBody::CanvasFile { key: shown, .. } if *shown == key))
        {
            let key = key.clone();
            self.push(crate::clock::now_ms(), ChatBody::CanvasFile { key, name });
        }
        if let Some(last) = self.items.last() {
            self.shows.push_back((last.id.clone(), key));
        }
        if self.shows.len() > MOST_SHOWS {
            self.shows.pop_front();
        }
    }

    /// Its answer to this message, once it is there, or why there is none. With it come the keys of the
    /// files that it showed for that.
    pub(in crate::chat::host) fn said_to(&self, message: &str) -> Option<(Spoken, Vec<String>)> {
        let Some(read) = self.items.iter().rposition(|item| item.id == message) else {
            let refusal = self.queue.refusal_of(message)?;
            return Some((Err(refusal), Vec::new()));
        };
        let after = &self.items[read + 1..];
        let over = after
            .iter()
            .enumerate()
            .find_map(|(at, item)| match &item.body {
                ChatBody::Turn { end, .. } => Some((at, *end)),
                // It reads the next message in the same turn. What it said until then was for this one.
                ChatBody::Person { .. } if ends_with_words(&after[..at]) => {
                    Some((at, TurnEnd::Done))
                }
                _ => None,
            });
        // An agent that is gone says no more.
        let gone = || (!self.linked).then_some((after.len(), TurnEnd::Stopped));
        let (over, end) = over.or_else(gone)?;
        let shown = self.shown_from(&self.items[read..=read + over]);
        let part = after[..over].iter().map(|item| &item.body);
        let said = part.clone().map(|body| match body {
            ChatBody::Text { text, .. } => Said::Words(text),
            ChatBody::Tool { .. } => Said::Step,
            _ => Said::Nothing,
        });
        // Its last words can be about something else when it was at work before, or read more meanwhile.
        let mixed = self.worked_at(read)
            || part
                .clone()
                .any(|body| matches!(body, ChatBody::Person { .. }));
        let text = if mixed {
            all_words(said)
        } else {
            last_words(said)
        };
        if !text.is_empty() || end == TurnEnd::Done {
            return Some((Ok(text), shown));
        }
        let failure = part.rev().find_map(|body| match body {
            ChatBody::Note {
                note: ChatNote::Failed { error, .. },
            } => Some(Text::plain(error.clone())),
            _ => None,
        });
        Some((Err(failure.unwrap_or_else(no_answer)), shown))
    }

    fn shown_from(&self, part: &[ChatItem]) -> Vec<String> {
        let shows = self.shows.iter();
        let shows = shows.filter(|(last, _)| part.iter().any(|item| item.id == *last));
        shows.map(|(_, key)| key.clone()).collect()
    }

    /// Whether the agent was at work when it read this item.
    fn worked_at(&self, read: usize) -> bool {
        let before = self.items[..read].iter().rev().map(|item| &item.body);
        let mut turn = before.take_while(|body| !matches!(body, ChatBody::Turn { .. }));
        turn.any(|body| {
            matches!(
                body,
                ChatBody::Text { .. } | ChatBody::Reasoning { .. } | ChatBody::Tool { .. }
            )
        })
    }
}

/// All that it says, whatever it does between.
fn all_words<'a>(turn: impl Iterator<Item = Said<'a>>) -> String {
    let words = turn.filter_map(|said| match said {
        Said::Words(text) => Some(text.trim()),
        Said::Step | Said::Nothing => None,
    });
    let words = words.filter(|text| !text.is_empty()).collect::<Vec<_>>();
    words.join("\n\n")
}

/// Whether the agent came to the end of what it had to say. After a step it still owes its words.
fn ends_with_words(items: &[ChatItem]) -> bool {
    let last = items.iter().rev().find_map(|item| match &item.body {
        ChatBody::Text { text, live } if !text.trim().is_empty() => Some(!live),
        ChatBody::Tool { .. } => Some(false),
        _ => None,
    });
    last == Some(true)
}

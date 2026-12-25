//! What an agent said to one message.

use super::Chat;
use crate::{
    agents::{Said, Spoken, last_words, no_answer},
    chat::items::{ChatBody, ChatItem, ChatNote, TurnEnd},
    text::Text,
};

impl Chat {
    /// Its answer to this message, once it is there, or why there is none.
    pub(in crate::chat::host) fn said_to(&self, message: &str) -> Option<Spoken> {
        let Some(read) = self.items.iter().rposition(|item| item.id == message) else {
            return self.queue.refusal_of(message).map(Err);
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
        let part = after[..over].iter().map(|item| &item.body);
        let said = part.clone().map(|body| match body {
            ChatBody::Text { text, .. } => Said::Words(text),
            ChatBody::Tool { .. } => Said::Step,
            _ => Said::Nothing,
        });
        let text = if self.worked_at(read) {
            all_words(said)
        } else {
            last_words(said)
        };
        if !text.is_empty() || end == TurnEnd::Done {
            return Some(Ok(text));
        }
        let failure = part.rev().find_map(|body| match body {
            ChatBody::Note {
                note: ChatNote::Failed { error, .. },
            } => Some(Text::plain(error.clone())),
            _ => None,
        });
        Some(Err(failure.unwrap_or_else(no_answer)))
    }

    /// Whether the agent was at work when it read this item. It can answer at once then and go on with its
    /// work, so its last words can be about something else.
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

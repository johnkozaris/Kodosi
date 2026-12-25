//! What an agent said to one message.

use super::Chat;
use crate::{
    agents::{Said, Spoken, last_words, no_answer},
    chat::items::{ChatBody, ChatNote, TurnEnd},
    text::Text,
};

impl Chat {
    /// Its answer to this message, once the turn that read it is over, or why there is none.
    pub(in crate::chat::host) fn said_to(&self, message: &str) -> Option<Spoken> {
        let Some(read) = self.items.iter().rposition(|item| item.id == message) else {
            return self.queue.refusal_of(message).map(Err);
        };
        let after = &self.items[read + 1..];
        let ended = |item: &ChatBody| match item {
            ChatBody::Turn { end, .. } => Some(*end),
            _ => None,
        };
        let (over, end) = after
            .iter()
            .enumerate()
            .find_map(|(at, item)| Some((at, ended(&item.body)?)))?;
        let turn = after[..over].iter().map(|item| &item.body);
        let text = last_words(turn.clone().map(|body| match body {
            ChatBody::Text { text, .. } => Said::Words(text),
            ChatBody::Tool { .. } => Said::Step,
            _ => Said::Nothing,
        }));
        if !text.is_empty() || end == TurnEnd::Done {
            return Some(Ok(text));
        }
        let failure = turn.rev().find_map(|body| match body {
            ChatBody::Note {
                note: ChatNote::Failed { error, .. },
            } => Some(Text::plain(error.clone())),
            _ => None,
        });
        Some(Err(failure.unwrap_or_else(no_answer)))
    }
}

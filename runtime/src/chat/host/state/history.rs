//! What the agent's own history knows, brought together with what the chat already shows.

use super::{Chat, ChatBody, ChatItem, News};

/// The rows of the history, and where they go among those of the live chat.
pub(in crate::chat::host) struct History<'a> {
    pub(in crate::chat::host) chat: Chat,
    live: &'a [ChatItem],
}

impl History<'_> {
    pub(in crate::chat::host) fn before(&mut self, id: &str) {
        if let Some(index) = self.live.iter().position(|item| item.id == id) {
            self.chat.gaps.push((0, index));
        }
    }

    pub(in crate::chat::host) fn after(&mut self, id: &str) -> Option<&ChatBody> {
        self.advance(|item| item.id == id)
    }

    pub(in crate::chat::host) fn after_turn(&mut self) {
        self.advance(|item| matches!(item.body, ChatBody::Turn { .. }));
    }

    fn advance(&mut self, matches: impl Fn(&ChatItem) -> bool) -> Option<&ChatBody> {
        let last = self.chat.gaps.last().map_or(0, |(_, index)| *index);
        let found = last + self.live[last..].iter().position(matches)?;
        let next = self.live.get(found + 1);
        let sources = next.is_some_and(|item| matches!(item.body, ChatBody::Sources { .. }));
        let index = found + 1 + usize::from(sources);
        self.chat.gaps.push((self.chat.items.len(), index));
        Some(&self.live[found].body)
    }
}

impl Chat {
    /// Reads the history apart from the live chat, so that it cannot answer a question, change
    /// what waits, or end a turn that still runs.
    pub(in crate::chat::host) fn restore_history(&mut self, load: impl FnOnce(&mut History<'_>)) {
        let mut history = History {
            chat: Self {
                made: self.made,
                home: self.home.clone(),
                facts: self.facts.clone(),
                senders: self.senders.clone(),
                ..Self::default()
            },
            live: &self.items,
        };
        load(&mut history);
        let Self {
            made, items, gaps, ..
        } = history.chat;
        self.made = made;
        let mut rows = Vec::with_capacity(items.len());
        for ChatItem { id, at, body } in items {
            let body = self.sized(body);
            self.news.insert(id.clone(), News::New);
            rows.push(ChatItem { id, at, body });
        }
        for (start, index) in gaps.into_iter().rev().chain([(0, 0)]) {
            self.items.splice(index..index, rows.drain(start..));
        }
        self.trim();
    }
}

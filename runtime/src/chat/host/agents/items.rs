//! What an agent has names for, and where the chat shows it.

use std::collections::{HashMap, HashSet};

use crate::chat::{
    host::{MOST_CALLS, MOST_TARGET, state::Chat},
    items::ChatBody,
};

/// The items that show what an agent has a name for, such as a message, a thought or a call.
#[derive(Default)]
pub(super) struct Items(HashMap<String, String>);

impl Items {
    pub(super) fn get(&self, name: &str) -> Option<&String> {
        self.0.get(name)
    }

    pub(super) fn knows(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }

    pub(super) fn name_of(&self, item: &str) -> Option<&String> {
        let mut names = self.iter();
        names
            .find(|(_, shown)| *shown == item)
            .map(|(name, _)| name)
    }

    pub(super) fn remember(&mut self, chat: &Chat, name: &str, item: String) {
        if !is_name(name) {
            return;
        }
        if self.0.len() >= MOST_CALLS {
            let shown = chat.items().iter().map(|item| item.id.as_str());
            let shown = shown.collect::<HashSet<_>>();
            self.0.retain(|_, item| shown.contains(item.as_str()));
        }
        self.0.insert(name.to_owned(), item);
    }

    pub(super) fn adopt(&mut self, chat: &Chat, earlier: Self) {
        for (name, item) in earlier.0 {
            self.remember(chat, &name, item);
        }
    }

    pub(super) fn show(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        body: impl Into<ChatBody>,
    ) -> String {
        let item = chat.push(at, body);
        self.remember(chat, name, item.clone());
        item
    }

    /// Shows more words of a text. `false` when it is over.
    pub(super) fn grow(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        more: &str,
        body: fn(&str, bool) -> ChatBody,
    ) -> bool {
        let Some(item) = self.get(name) else {
            let new = is_name(name);
            if new {
                self.show(chat, name, at, body(more, true));
            }
            return new;
        };
        let grows = matches!(
            chat.body(item),
            Some(ChatBody::Text { live: true, .. } | ChatBody::Reasoning { live: true, .. })
        );
        if grows {
            chat.grow(item, more);
        }
        grows
    }

    /// Ends a text. The agent can say it once more as a whole.
    pub(super) fn finish(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        whole: &str,
        body: fn(&str, bool) -> ChatBody,
    ) {
        match self.get(name) {
            Some(item) if whole.is_empty() => chat.finish_text(item),
            Some(item) => chat.put(item, body(whole, false)),
            None if whole.is_empty() => {}
            None => {
                self.show(chat, name, at, body(whole, false));
            }
        }
    }

    /// Takes a text back, also when it comes later.
    pub(super) fn retract(&mut self, chat: &mut Chat, name: &str) {
        let Some(item) = self.get(name) else {
            return self.remember(chat, name, String::new());
        };
        if matches!(
            chat.body(item),
            Some(ChatBody::Text { .. } | ChatBody::Reasoning { .. })
        ) {
            chat.remove(item);
        }
    }
}

pub(super) fn is_name(name: &str) -> bool {
    (1..=MOST_TARGET).contains(&name.len())
}

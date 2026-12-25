//! One page of the list of saved conversations.

use super::storage;
use crate::{
    Error, Result,
    check::{self, invalid},
    provider::{ConversationListPage, ConversationRef, Provider},
};

const MOST_CURSOR_BYTES: usize = 128;

/// The conversation that the last page ended with is not in the list any more.
pub(super) fn changed() -> Error {
    Error::Text(text!(
        "The saved conversations changed. Open the list again."
    ))
}

pub(super) fn too_many() -> Error {
    Error::Text(text!(
        "There are too many saved conversations to look through. Choose a folder."
    ))
}

pub(super) struct Page {
    items: Vec<ConversationRef>,
    bytes: usize,
    budget: usize,
}

impl Page {
    pub(super) const fn new(budget: usize) -> Self {
        Self {
            items: Vec::new(),
            bytes: 0,
            budget,
        }
    }

    pub(super) const fn len(&self) -> usize {
        self.items.len()
    }

    pub(super) fn add(&mut self, mut item: ConversationRef) -> Result<bool> {
        let names = |title: &String| check::name(title.trim(), "title").is_ok();
        item.title_names = item.title.as_ref().is_some_and(names);
        let size = serde_json::to_vec(&item)?.len();
        if self.bytes.saturating_add(size) > self.budget {
            return if self.items.is_empty() {
                invalid("Conversation metadata exceeds maxBytes")
            } else {
                Ok(false)
            };
        }
        self.bytes += size;
        self.items.push(item);
        Ok(true)
    }

    pub(super) fn more(self, provider: Provider) -> ConversationListPage {
        let last = self
            .items
            .last()
            .map(|item| item.native_conversation_id.clone());
        self.end(provider, last.as_deref())
    }

    pub(super) fn end(self, provider: Provider, last: Option<&str>) -> ConversationListPage {
        ConversationListPage {
            items: self.items,
            next_cursor: last.map(|id| format!("{}:{id}", provider.executable())),
        }
    }
}

pub(super) fn after(cursor: Option<&str>, provider: Provider) -> Result<Option<&str>> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    if cursor.len() > MOST_CURSOR_BYTES {
        return invalid("Conversation cursor exceeds its limit");
    }
    let id = cursor.strip_prefix(provider.executable());
    let Some(id) = id.and_then(|rest| rest.strip_prefix(':')) else {
        return invalid("Cursor belongs to a different provider");
    };
    storage::conversation_id(id)?;
    Ok(Some(id))
}

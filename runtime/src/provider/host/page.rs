//! One page of the list of saved conversations.

use super::storage;
use crate::{
    Error, Result,
    check::{self, invalid},
    provider::{ConversationListPage, ConversationRef, Provider},
};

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

/// The first words of a text, as a title.
pub(super) fn label(text: &str) -> Option<String> {
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then(|| title.chars().take(160).collect())
}

#[derive(Default)]
pub(super) struct Page {
    pub(super) items: Vec<ConversationRef>,
}

impl Page {
    pub(super) fn add(&mut self, mut item: ConversationRef) {
        let names = |title: &String| check::name(title.trim(), "title").is_ok();
        item.title_names = item.title.as_ref().is_some_and(names);
        self.items.push(item);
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
            next_cursor: last.map(|id| format!("{}:{id}", provider.agent().program())),
        }
    }
}

pub(super) fn after(cursor: Option<&str>, provider: Provider) -> Result<Option<&str>> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    let id = cursor.strip_prefix(provider.agent().program());
    let Some(id) = id.and_then(|rest| rest.strip_prefix(':')) else {
        return invalid("Cursor belongs to a different provider");
    };
    storage::conversation_id(id)?;
    Ok(Some(id))
}

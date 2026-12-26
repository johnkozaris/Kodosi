//! Which visitor wrote a message in the chats of this computer. No agent keeps that in its record of a conversation, so
//! it stands here, under the name that the agent has for the message.

use std::{
    collections::VecDeque,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::{chat::items::ChatPerson, saver::Saver};

const MOST: usize = 4096;

type Known = VecDeque<(String, ChatPerson)>;

#[derive(Default)]
pub(super) struct Senders {
    known: Mutex<Known>,
    file: Option<Saver>,
}

impl Senders {
    pub(super) fn load(root: &Path) -> Self {
        let file = root.join("chat-senders.json");
        let (known, file) = Saver::load::<Known>(file, "who wrote in the chats");
        Self {
            known: Mutex::new(known),
            file: Some(file),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The owner needs no entry, and what has no name does not come back under one.
    pub(super) fn note(&self, id: &str, by: Option<&ChatPerson>) {
        let Some(by) = by.filter(|_| !id.is_empty()) else {
            return;
        };
        let mut known = self.known();
        known.push_back((id.to_owned(), by.clone()));
        known.retain_back(MOST);
        if let Some(file) = &self.file {
            file.save_json(&*known);
        }
    }

    /// Nothing for the owner.
    pub(super) fn who(&self, id: &str) -> Option<ChatPerson> {
        let known = self.known();
        let found = known.iter().find(|(known, _)| known == id);
        found.map(|(_, by)| by.clone())
    }

    pub(super) async fn saved(&self) {
        if let Some(file) = &self.file {
            file.saved().await;
        }
    }
}

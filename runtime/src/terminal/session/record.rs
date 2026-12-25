//! The one record of what a terminal says about itself, for its host and its viewers.

use std::path::{Path, PathBuf};

use tokio::sync::{mpsc, watch};
use uuid::Uuid;

use crate::{
    Error, Result,
    chat::AgentRuns,
    terminal::{ProgramState, Said, SessionChange, TerminalMetadata},
    text::Text,
};

pub(super) fn folder_of(repository: Option<PathBuf>) -> Option<String> {
    repository
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|folder| crate::paths::is_folder(folder))
}

/// The one record of a session, and who has heard of its changes.
pub(super) struct Record {
    id: Uuid,
    now: watch::Sender<TerminalMetadata>,
    /// Sees what the viewers do not have yet.
    published: watch::Receiver<TerminalMetadata>,
    /// Whether the program in front waits for a person.
    waits: watch::Sender<bool>,
    prompt: watch::Sender<bool>,
    host: mpsc::Sender<SessionChange>,
    /// The host has not heard of the last change.
    unheard: bool,
}

impl Record {
    pub(super) fn new(
        id: Uuid,
        now: watch::Sender<TerminalMetadata>,
        waits: watch::Sender<bool>,
        prompt: watch::Sender<bool>,
        host: mpsc::Sender<SessionChange>,
    ) -> Self {
        Self {
            id,
            published: now.subscribe(),
            now,
            waits,
            prompt,
            host,
            unheard: false,
        }
    }

    pub(super) fn read(&self) -> watch::Ref<'_, TerminalMetadata> {
        self.now.borrow()
    }

    pub(super) fn is_at_prompt(&self) -> bool {
        *self.prompt.borrow()
    }

    /// Changes the record. The host hears of it after this turn, the viewers at the next upkeep.
    fn change(&mut self, change: impl FnOnce(&mut TerminalMetadata) -> bool) {
        if !self.now.send_if_modified(change) {
            return;
        }
        self.unheard = true;
        let status = self.read().status.as_ref().map(|status| status.state);
        let waits = status == Some(ProgramState::Blocked);
        self.waits
            .send_if_modified(|held| std::mem::replace(held, waits) != waits);
    }

    pub(super) fn tell<T: PartialEq>(
        &mut self,
        fact: impl FnOnce(&mut TerminalMetadata) -> &mut T,
        now: T,
    ) {
        self.change(|record| {
            let fact = fact(record);
            let new = *fact != now;
            if new {
                *fact = now;
            }
            new
        });
    }

    /// Another program is in front. Returns the one before it.
    pub(super) fn runs(&mut self, program: Option<String>) -> Option<String> {
        let mut before = None;
        self.change(|record| {
            let new = record.program != program;
            if new {
                before = std::mem::replace(&mut record.program, program);
                record.account = None;
                record.settings = None;
                record.pending = None;
            }
            new
        });
        before
    }

    /// The agent in front ran with these settings last, if it is the one that the record names.
    pub(super) fn ran(&mut self, runs: &AgentRuns) {
        self.change(|record| {
            let same = record.program.as_deref() == Some(runs.agent.name());
            if same {
                let settings = record.settings.get_or_insert_default();
                **settings = settings.ran(&runs.settings);
            }
            same
        });
    }

    /// Whether the session offers to let its stopped agent go on.
    pub(super) fn set_stopped(&mut self, stopped: bool) {
        self.tell(|record| &mut record.stopped, stopped);
    }

    pub(super) fn set_prompt(&mut self, prompt: bool) {
        self.unheard |= self
            .prompt
            .send_if_modified(|held| std::mem::replace(held, prompt) != prompt);
    }

    pub(super) fn moved_to(&mut self, path: &Path) -> bool {
        let directory = path.to_string_lossy().into_owned();
        if self.read().directory.as_deref() == Some(&directory) {
            return false;
        }
        let repository = folder_of(crate::worktree::main_repository(path));
        self.change(|record| {
            record.directory = Some(directory);
            record.repository_dir = repository;
            true
        });
        true
    }

    /// Waits for a change that waits to be published. The host adds to the record too.
    pub(super) async fn changed(&mut self) {
        if !self.has_news() && self.published.changed().await.is_ok() {
            self.published.mark_changed();
        } else {
            std::future::pending().await
        }
    }

    /// Whether the viewers do not have the record as it is now.
    pub(super) fn has_news(&self) -> bool {
        self.published.has_changed().unwrap_or(false)
    }

    /// The record as it is now, for the viewers. After this they have it.
    pub(super) fn take_news(&mut self) -> TerminalMetadata {
        self.published.borrow_and_update().clone()
    }

    pub(super) const fn is_unheard(&self) -> bool {
        self.unheard
    }

    /// Tells the host that the record has news. A full queue hears it after a later turn.
    pub(super) fn ring(&mut self) {
        if self.unheard {
            self.unheard = self.host.try_send(self.words(Said::News)).is_err();
        }
    }

    const fn words(&self, said: Said) -> SessionChange {
        SessionChange::Here { id: self.id, said }
    }

    /// Tells the host something after the news that came before it.
    pub(super) fn send(&mut self, said: Said) -> Result<()> {
        self.ring();
        if self.unheard {
            return Err(Error::Busy);
        }
        self.host
            .try_send(self.words(said))
            .map_err(|_| Error::Busy)
    }

    /// Tells the host something that nobody misses when it has no room.
    pub(super) fn say(&mut self, said: Said) {
        drop(self.send(said));
    }

    /// Tells the host the last word of the session.
    pub(super) async fn end(self, reason: Text) {
        drop(self.host.send(self.words(Said::Ended(reason))).await);
    }
}

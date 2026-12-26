//! The notebook and the account that it belongs to.

pub(in crate::runtime) mod asks;
mod gallery;
pub(in crate::runtime) mod targets;

use notes::{Answer, Outside, Reach};
use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    EventBody,
    network::{Over, SavedSignIn},
};

impl Runtime {
    pub(in crate::runtime) fn notes_account(&mut self) {
        let before = self.notes.state();
        let (account, reach) = self.notes_signed();
        self.notes.follow(account, reach, &self.network);
        if self.notes.state() != before {
            self.notebook_changed();
        }
    }

    fn notebook_changed(&mut self) {
        self.asks = asks::Asks::load(self.notes.asks_file());
        self.emit(self.notes_state());
    }

    /// The notes of an account that is deleted stay on this device.
    pub(in crate::runtime) fn notes_orphan(&mut self) {
        let Some(ended) = self.network.ended() else {
            return;
        };
        let user = ended.user.and_then(|user| Uuid::parse_str(&user).ok());
        if ended.over == Over::Deleted && self.notes.orphan(user) {
            self.notebook_changed();
        }
    }

    fn notes_signed(&self) -> (Option<Uuid>, Reach) {
        let signed = self.network.identity().and_then(|identity| {
            Some((Uuid::parse_str(&identity.user_id).ok()?, identity.enrolled))
        });
        let reach = match signed {
            _ if self.network.needs_update() => Reach::Update,
            Some((_, false)) => Reach::Approval,
            Some(_) if self.online => Reach::Synced,
            Some(_) => Reach::Offline,
            None => match self.network.saved_sign_in() {
                SavedSignIn::Settled => Reach::SignIn,
                SavedSignIn::Waits(None) => Reach::Synced,
                SavedSignIn::Waits(Some(_)) => Reach::Offline,
            },
        };
        (signed.map(|(user, _)| user), reach)
    }

    pub(in crate::runtime) fn notes_state(&self) -> EventBody {
        EventBody::NotesState {
            notebook: self.notes.state(),
        }
    }

    pub(in crate::runtime) fn notes_send(&self, notebook: u64, frame: &str) {
        self.notes.frame(notebook, frame);
    }

    pub(in crate::runtime) fn notes_answer(&mut self, answer: Answer) {
        for frame in answer.frames {
            self.emit(EventBody::NotesFrame { frame });
        }
        match answer.outside {
            Some(Outside::Opened) => {
                self.tell_targets();
                self.tell_asks();
            }
            Some(Outside::Artwork(request)) => self.artwork(request),
            Some(Outside::Ask(question)) => self.ask_from_note(question),
            Some(Outside::AskAgain { id, target }) => self.ask_again(&id, &target),
            Some(Outside::AskDone(id)) => self.ask_done(&id),
            None => {}
        }
    }
}

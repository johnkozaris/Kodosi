//! Who waits for what the agent says to a message, such as a note with a question.

use super::{Room, viewer::encoded};
use crate::{agents::no_answer, chat::frames::ChatFrame};

pub(super) struct Awaited {
    viewer: u64,
    /// What its sender calls the message, and what the chat calls it.
    id: String,
    name: Option<String>,
}

impl Room {
    pub(super) fn await_answer(&mut self, viewer: u64, id: String) {
        if let Some(viewer) = self.viewers.get_mut(&viewer) {
            viewer.looks = false;
        }
        let name = self.name_of(&id).map(str::to_owned);
        self.awaited.push(Awaited { viewer, id, name });
    }

    /// Tells everybody who waits what the agent said. Who hears that the agent did not take the message asks
    /// again, so it does not wait here for the next turn.
    pub(super) fn tell_answers(&mut self) {
        let (chat, viewers) = (&self.chat, &mut self.viewers);
        let agent = self.agent.as_ref();
        let says = agent.is_none_or(|agent| agent.says_when_it_reads());
        let mut returned = Vec::new();
        self.awaited.retain(|awaited| {
            let Some(viewer) = viewers.get(&awaited.viewer) else {
                return false;
            };
            let said = match &awaited.name {
                Some(name) => chat.said_to(name, says),
                None => Some((Err(no_answer()), Vec::new())),
            };
            let Some((said, shown)) = said else {
                return true;
            };
            let (text, failure) = match said {
                Ok(text) => (text, None),
                Err(why) => (String::new(), Some(why)),
            };
            if failure.is_some() {
                returned.extend(awaited.name.clone());
            }
            let id = awaited.id.clone();
            let answered = ChatFrame::Answered {
                id,
                text,
                shown,
                failure,
            };
            if !viewer.show(encoded(&answered)) {
                viewers.remove(&awaited.viewer);
            }
            false
        });
        for name in returned {
            self.chat.queue.remove(&name);
        }
    }
}

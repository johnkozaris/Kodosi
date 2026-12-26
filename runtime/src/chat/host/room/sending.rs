//! The messages for the agent, from people and from the runtime.

use super::{
    MOST_TAKEN, Room, Stop,
    message::{Kept, has_files},
    viewer::encoded,
};
use crate::{
    chat::{
        frames::{ChatFrame, ChatRequest},
        host::{MOST_QUEUED, agents::Route, mention::Message},
        items::ChatPerson,
    },
    files::Attached,
    text::Text,
};

/// A message that was taken, for when its sender asks again.
pub(super) struct Taken {
    id: String,
    /// What the chat calls it, unless there was nothing in it or its sender took it back.
    name: Option<String>,
    /// The destination and the conversation that it came to. One that was taken back before it came has none.
    place: Option<(String, u64)>,
}

fn full() -> Text {
    text!(
        "There are {most} messages waiting. Remove one or wait for the agent to read one.",
        most = MOST_QUEUED,
    )
}

fn no_files() -> Text {
    text!("This command doesn't take attachments. Send them in a separate message.")
}

fn other_conversation() -> Text {
    text!("This message was not sent to the new conversation.")
}

impl Room {
    /// Takes a message, and tells its sender whether it did. An app that lost its pipe sends it
    /// again, and then only hears so.
    pub(super) async fn send(
        &mut self,
        viewer: u64,
        request: ChatRequest,
        attached: Result<Attached, Text>,
    ) {
        let ChatRequest::Send {
            destination,
            id,
            text,
            prompt_for,
            waits,
            literal,
            ..
        } = request
        else {
            return;
        };
        let Some(source) = self.viewers.get(&viewer) else {
            return;
        };
        let by = source.visitor.clone();
        let Ok(receipt) = source.frames.clone().try_reserve_owned() else {
            self.viewers.remove(&viewer);
            return;
        };
        let current = destination == self.chat.destination();
        let known = self.taken.iter().find(|taken| taken.id == id).map(|taken| {
            taken.place.as_ref().is_none_or(|(to, conversation)| {
                *to == destination || current && *conversation == self.chat.conversation
            })
        });
        let taken = match (known, attached, prompt_for) {
            (Some(true), ..) => Ok(None),
            (None, attached, None) if !current => {
                let attached = attached.unwrap_or_default();
                self.keep_unsent(by, &text, attached, literal).await;
                Err(other_conversation())
            }
            (known, ..) if known.is_some() || !current => Err(other_conversation()),
            (_, Err(refusal), _) => Err(refusal),
            (_, Ok(attached), only) => {
                let literal = literal || only.is_some();
                let taken = self.message(by, &text, attached, literal, only).await;
                if let (true, Ok(Some(name))) = (waits, &taken) {
                    self.chat.queue.goes_alone(name);
                }
                taken
            }
        };
        if let Ok(name) = &taken
            && known.is_none()
        {
            self.remember(Taken {
                id: id.clone(),
                name: name.clone(),
                place: Some((destination, self.chat.conversation)),
            });
        }
        drop(receipt.send(encoded(&ChatFrame::Sent {
            id,
            refusal: taken.err(),
        })));
    }

    fn remember(&mut self, taken: Taken) {
        if self.taken.len() == MOST_TAKEN {
            self.taken.pop_front();
        }
        self.taken.push_back(taken);
    }

    /// Nobody waits for the answer to this message any more.
    pub(super) fn let_go(&mut self, viewer: u64, id: String) {
        if let Some(taken) = self.taken.iter_mut().find(|taken| taken.id == id) {
            if let Some(name) = taken.name.take()
                && (self.chat.queue.is_out(&name) || self.chat.queue.remove(&name).is_none())
            {
                self.stop = Some(Stop::About(name));
            }
        } else {
            self.remember(Taken {
                id: id.clone(),
                name: None,
                place: None,
            });
        }
        self.await_answer(viewer, id);
    }

    /// What the chat calls a message that its sender calls so.
    pub(super) fn name_of(&self, id: &str) -> Option<&str> {
        let taken = self.taken.iter().find(|taken| taken.id == id)?;
        taken.name.as_deref()
    }

    /// How the agent takes this text, unless it takes none now.
    fn route(
        &self,
        text: &str,
        literal: bool,
        only: Option<crate::agents::Agent>,
    ) -> Result<Route, Text> {
        let agent = self
            .linked_agent()
            .filter(|agent| only.is_none_or(|only| only.name() == agent.name()))
            .ok_or_else(|| {
                text!("The agent takes no messages now. Send it again once it is back.")
            })?;
        if self.chat.queue.is_full() {
            return Err(full());
        }
        agent.route(text, literal)
    }

    /// Takes words for the agent, and for no other one if they are for `only` this one. Gives what the
    /// chat calls them, unless there was nothing in them.
    pub(super) async fn message(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        attached: Attached,
        literal: bool,
        only: Option<crate::agents::Agent>,
    ) -> Result<Option<String>, Text> {
        let route = self.route(text, literal, only)?;
        if route != Route::Message && has_files(&attached) {
            return Err(no_files());
        }
        let name = self.enqueue(by, text, attached, literal).await?;
        if let Some(name) = &name {
            if route == Route::Terminal {
                self.chat.queue.in_terminal(name);
            }
            self.resume = None;
        }
        Ok(name)
    }

    /// The app has already moved on to the new conversation, so the chat shows the message with
    /// the others that were waiting when the old one ended.
    async fn keep_unsent(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        attached: Attached,
        literal: bool,
    ) {
        if self.chat.queue.is_full() {
            return;
        }
        let mut kept = self.enqueue(by.clone(), text, attached, literal).await;
        if kept.is_err() {
            // The words still count when their files cannot be kept.
            let nothing = Attached::default();
            kept = self.enqueue(by, text, nothing, literal).await;
        }
        if let Ok(Some(id)) = kept {
            self.chat.queue.give_back(&id, other_conversation());
        }
    }

    async fn enqueue(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        attached: Attached,
        literal: bool,
    ) -> Result<Option<String>, Text> {
        let kept = Kept::new(self.files.clone(), text, attached).await?;
        if kept.is_empty() {
            return Ok(None);
        }
        for (name, size) in kept.sizes {
            self.chat.know_size(name, size);
        }
        let message = if literal {
            Message::from(kept.text)
        } else {
            Message::naming(kept.text, &self.peers())
        };
        self.chat
            .enqueue(message.with_files(&kept.files), by, kept.pictures, literal)
            .map(Some)
            .ok_or_else(full)
    }

    pub(super) fn hand_off(&mut self, by: Option<ChatPerson>, terminal: &str) {
        self.resume = None;
        let mut peers = self.peers().into_iter();
        if let Some(peer) = peers.find(|peer| peer.shown.terminal == terminal)
            && self.chat.linked
        {
            let message = Message::handing(&peer);
            self.chat.enqueue(message, by, Vec::new(), false);
        }
    }
}

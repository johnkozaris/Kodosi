//! The messages for the agent, from people and from the runtime.

use super::{MOST_TAKEN, Room};
use crate::{
    chat::{
        MOST_MESSAGE,
        frames::{ChatFrame, ChatRequest},
        host::{
            MOST_QUEUED,
            agent::Route,
            mention::Message,
            message::{Kept, has_files},
            viewer::encoded,
        },
        items::ChatPerson,
    },
    terminal::Attached,
    text::Text,
};

/// A message that was taken, for when its sender asks again.
pub(super) struct Taken {
    id: String,
    destination: String,
    conversation: u64,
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
            literal,
            ..
        } = request
        else {
            return;
        };
        let Some(source) = self.viewers.get(&viewer) else {
            return;
        };
        let by = source.person.clone();
        let Ok(receipt) = source.frames.clone().try_reserve_owned() else {
            self.viewers.remove(&viewer);
            return;
        };
        let current = destination == self.chat.destination();
        let known = self.taken.iter().find(|taken| taken.id == id).map(|taken| {
            taken.destination == destination
                || current && taken.conversation == self.chat.conversation
        });
        let taken = match (known, attached, prompt_for) {
            (Some(true), ..) => Ok(()),
            (None, attached, None) if !current => {
                let attached = attached.unwrap_or_default();
                self.keep_unsent(by, &text, attached, literal).await;
                Err(other_conversation())
            }
            (known, ..) if known.is_some() || !current => Err(other_conversation()),
            (_, Err(refusal), _) => Err(refusal),
            (_, Ok(attached), Some(_)) if has_files(&attached) => Err(no_files()),
            (_, Ok(_), Some(agent)) => self.prompt(Some(by), &text, agent),
            (_, Ok(attached), None) => self.message(by, &text, attached, literal).await,
        };
        if taken.is_ok() && known.is_none() {
            if self.taken.len() == MOST_TAKEN {
                self.taken.pop_front();
            }
            self.taken.push_back(Taken {
                id: id.clone(),
                destination,
                conversation: self.chat.conversation,
            });
        }
        drop(receipt.send(encoded(&ChatFrame::Sent {
            id,
            refusal: taken.err(),
        })));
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

    pub(super) fn prompt(
        &mut self,
        by: Option<ChatPerson>,
        text: &str,
        agent: crate::agents::Agent,
    ) -> Result<(), Text> {
        self.route(text, true, Some(agent))?;
        if text.trim().is_empty() || text.len() > MOST_MESSAGE {
            return Err(text!("The text is empty or too long."));
        }
        let text = text.to_owned().into();
        let queued = self.chat.enqueue(text, by, Vec::new(), true);
        self.resume = None;
        queued.map(|_| ()).ok_or_else(full)
    }

    pub(super) async fn message(
        &mut self,
        by: ChatPerson,
        text: &str,
        attached: Attached,
        literal: bool,
    ) -> Result<(), Text> {
        let route = self.route(text, literal, None)?;
        if route != Route::Message && has_files(&attached) {
            return Err(no_files());
        }
        if let Some(id) = self.enqueue(by, text, attached, literal).await? {
            if route == Route::Terminal {
                self.chat.queue.in_terminal(&id);
            }
            self.resume = None;
        }
        Ok(())
    }

    /// The app has already moved on to the new conversation, so the chat shows the message with
    /// the others that were waiting when the old one ended.
    async fn keep_unsent(&mut self, by: ChatPerson, text: &str, attached: Attached, literal: bool) {
        if self.chat.queue.is_full() {
            return;
        }
        let mut kept = self.enqueue(by.clone(), text, attached, literal).await;
        if kept.is_err() {
            // The words still count when their files cannot be kept.
            kept = self.enqueue(by, text, Attached::default(), literal).await;
        }
        if let Ok(Some(id)) = kept {
            let reason = other_conversation().to_string();
            self.chat.queue.give_back(&id, reason);
        }
    }

    async fn enqueue(
        &mut self,
        by: ChatPerson,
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
            .enqueue(
                message.with_files(&kept.files),
                Some(by),
                kept.pictures,
                literal,
            )
            .map(Some)
            .ok_or_else(full)
    }

    pub(super) fn hand_off(&mut self, by: ChatPerson, terminal: &str) {
        self.resume = None;
        let mut peers = self.peers().into_iter();
        if let Some(peer) = peers.find(|peer| peer.shown.terminal == terminal)
            && self.chat.linked
        {
            let message = Message::handing(&peer);
            self.chat.enqueue(message, Some(by), Vec::new(), false);
        }
    }
}

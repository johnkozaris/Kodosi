//! The messages that wait for the agent.

use super::{MOST_QUEUED, command, mention::Message};
use crate::{
    chat::items::{ChatGiven, ChatPerson, ChatQueued},
    text::Text,
};

#[derive(Clone)]
pub(super) struct Waiting {
    pub(super) shown: ChatQueued,
    /// What the agent reads: the words, and a line for each file and each session that they name.
    pub(super) said: String,
    pub(super) literal: bool,
    pub(super) pictured: Vec<String>,
    /// The agent has it, and nobody knows yet whether it read it.
    pub(super) out: bool,
    /// Somebody waits for the answer, so it goes into no turn that runs.
    alone: bool,
}

impl Waiting {
    pub(super) fn new(message: Message, by: Option<ChatPerson>, literal: bool) -> Self {
        Self {
            shown: ChatQueued {
                id: String::new(),
                text: message.words,
                mentions: message.mentions,
                handoff: message.handoff,
                pictures: Vec::new(),
                files: message.files,
                by,
                refused: None,
                terminal: false,
                given: None,
                starting: false,
            },
            said: message.said,
            literal,
            pictured: Vec::new(),
            out: false,
            alone: false,
        }
    }

    pub(super) fn is_command(&self) -> bool {
        !self.literal && command::is_command(&self.said)
    }

    fn back(&mut self) {
        self.out = false;
        self.shown.given = None;
        self.shown.starting = false;
    }

    fn refuse(&mut self, reason: String) {
        self.back();
        self.shown.refused = Some(reason);
    }
}

#[derive(Default)]
pub(super) struct Queue {
    messages: Vec<Waiting>,
    /// So many at the front came back to their senders for good.
    returned: usize,
    /// Nothing goes out until a person writes or the agent works again.
    pub(super) rests: bool,
    made: u64,
}

impl Queue {
    pub(super) fn is_full(&self) -> bool {
        self.messages.len() >= MOST_QUEUED
    }

    pub(super) fn shown(&self) -> Vec<ChatQueued> {
        let messages = self.messages.iter();
        messages.map(|message| message.shown.clone()).collect()
    }

    /// The messages that did not come back.
    pub(super) fn active(&self) -> &[Waiting] {
        &self.messages[self.returned..]
    }

    /// The message that goes out next, into the turn that runs or into a new one. Into one that runs, what a
    /// person writes overtakes a message that goes alone.
    pub(super) fn next(&self, into_turn: bool) -> Option<&Waiting> {
        let mut active = self.active().iter();
        let next = active.find(|message| {
            !message.shown.terminal && !message.out && !(into_turn && message.alone)
        });
        next.filter(|_| !self.rests)
    }

    pub(super) fn knows(&self, id: &str) -> bool {
        self.messages.iter().any(|message| message.shown.id == id)
    }

    pub(super) fn is_out(&self, id: &str) -> bool {
        let mut messages = self.messages.iter();
        messages.any(|message| message.out && message.shown.id == id)
    }

    pub(super) fn any_out(&self) -> bool {
        self.messages.iter().any(|message| message.out)
    }

    pub(super) fn has_returned(&self, id: &str) -> bool {
        let mut returned = self.messages[..self.returned].iter();
        returned.any(|message| message.shown.id == id)
    }

    /// Why the agent will not read it any more, unless it waits for its turn.
    pub(super) fn refusal_of(&self, id: &str) -> Option<Text> {
        let mut messages = self.messages.iter();
        match messages.find(|message| message.shown.id == id) {
            Some(message) => message.shown.refused.clone().map(Text::plain),
            None => Some(crate::agents::no_answer()),
        }
    }

    pub(super) fn starts_a_turn(&self) -> bool {
        self.messages.iter().any(|message| message.shown.starting)
    }

    /// Adds a message, unless too many wait.
    pub(super) fn add(&mut self, message: Waiting) -> Option<String> {
        (!self.is_full()).then(|| self.insert(self.messages.len(), message))
    }

    /// Adds a message that goes out before those that wait already.
    pub(super) fn add_first(&mut self, message: Waiting) {
        let out = self.messages.iter().rposition(|message| message.out);
        self.insert(out.map_or(self.returned, |last| last + 1), message);
    }

    fn insert(&mut self, at: usize, mut message: Waiting) -> String {
        self.rests = false;
        self.made += 1;
        message.shown.id = format!("q{}", self.made);
        let id = message.shown.id.clone();
        self.messages.insert(at, message);
        id
    }

    pub(super) fn remove(&mut self, id: &str) -> Option<Waiting> {
        let mut messages = self.messages.iter();
        let at = messages.position(|message| message.shown.id == id)?;
        self.returned -= usize::from(at < self.returned);
        Some(self.messages.remove(at))
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut Waiting)) {
        let mut messages = self.messages.iter_mut();
        if let Some(message) = messages.find(|message| message.shown.id == id) {
            change(message);
        }
    }

    /// Somebody waits for the answer to this message.
    pub(super) fn goes_alone(&mut self, id: &str) {
        self.change(id, |message| message.alone = true);
    }

    pub(super) fn goes_out(&mut self, id: &str) {
        self.change(id, |message| message.out = true);
    }

    /// Shows when the agent reads it. `starts` says that nothing else runs.
    pub(super) fn give(&mut self, id: &str, given: ChatGiven, starts: bool) {
        let alone = self.active().split_first().is_some_and(|(first, rest)| {
            first.shown.id == id && rest.iter().all(|message| message.shown.given.is_none())
        });
        self.change(id, |message| {
            let shown = &mut message.shown;
            shown.given = Some(given);
            shown.starting = starts && alone && !shown.terminal && shown.refused.is_none();
        });
    }

    /// The person goes on with it in the terminal.
    pub(super) fn in_terminal(&mut self, id: &str) {
        self.change(id, |message| {
            message.shown.terminal = true;
            message.shown.starting = false;
        });
    }

    /// The agent gave it back unread, so it waits again.
    pub(super) fn take_back(&mut self, id: &str) {
        self.change(id, Waiting::back);
    }

    /// Nothing says any more when the agent reads what it has.
    pub(super) fn take_back_all(&mut self) {
        for message in &mut self.messages {
            message.shown.given = None;
            message.shown.starting = false;
        }
    }

    /// The agent did not take it. A message waits until the person writes again. A command does
    /// not go out a second time.
    pub(super) fn refuse(&mut self, id: &str, reason: String) {
        let mut active = self.active().iter();
        if active.any(|message| message.shown.id == id && message.is_command()) {
            self.give_back(id, reason);
        } else {
            self.change(id, |message| message.refuse(reason));
            self.rests = true;
        }
    }

    /// Gives it back to its sender for good.
    pub(super) fn give_back(&mut self, id: &str, reason: String) {
        let mut active = self.active().iter();
        if let Some(at) = active.position(|message| message.shown.id == id) {
            self.messages[self.returned..=self.returned + at].rotate_right(1);
            self.returned += 1;
        }
        self.change(id, |message| {
            message.shown.terminal = false;
            message.refuse(reason);
        });
    }

    /// Nobody will know whether the agent read it.
    pub(super) fn unconfirm(&mut self, id: &str) {
        let reason = text!("Delivery is unconfirmed. Check the conversation before sending again.");
        self.give_back(id, reason.to_string());
    }

    /// The agent is gone. The messages that it had are unconfirmed, and the others wait for it.
    pub(super) fn lose(&mut self) {
        let out = self.messages.iter().filter(|message| message.out);
        for id in out
            .map(|message| message.shown.id.clone())
            .collect::<Vec<_>>()
        {
            self.unconfirm(&id);
        }
        self.take_back_all();
    }

    /// Another conversation is there, and these messages are not for it. What a command opened in the
    /// terminal ended with the old one, or led here.
    pub(super) fn give_back_all(&mut self) {
        self.messages.retain(|message| !message.shown.terminal);
        let reason = text!("This message was not sent to the new conversation.").to_string();
        for message in &mut self.messages[self.returned..] {
            message.refuse(reason.clone());
        }
        self.returned = self.messages.len();
        self.rests = false;
    }
}

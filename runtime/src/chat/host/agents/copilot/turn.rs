//! A turn of Copilot: its words and thoughts, and how it ends.

use std::collections::HashMap;

use serde_json::Value;

use super::{Copilot, helpers::helper_call};
use crate::chat::{
    facts::ChatNow,
    host::{
        agents::bodies::{answer, failed_note, own_words, reasoning, sources, writing},
        json::{list, text, words},
        state::Chat,
    },
    items::{ChatBody, ChatNote, TurnEnd},
};

#[derive(Default)]
pub(super) struct Turn {
    /// The round of the agent that runs, by the name that Copilot gives it.
    pub(super) round: Option<String>,
    pub(super) searches: HashMap<u64, String>,
    pub(super) began: u64,
    pub(super) stopped: bool,
    pub(super) failed: bool,
    pub(super) refuses_messages: bool,
}

/// Whether a person asked for a compaction, also by choosing a model that takes less.
pub(super) fn is_asked_for(compaction: &Value) -> bool {
    matches!(text(compaction, "trigger"), "manual" | "model_switch")
}

impl Copilot {
    /// The turn that runs, also when its beginning was not told.
    pub(super) fn turn(&mut self, at: u64) -> &mut Turn {
        self.turn.get_or_insert_with(|| Turn {
            began: at,
            ..Turn::default()
        })
    }

    pub(super) fn round_starts(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let round = words(data, "turnId");
        let turn = self.turn(at);
        if round != turn.round {
            turn.round = round;
            self.end_searches(chat);
        }
        self.now.take_if(|now| *now == ChatNow::Retrying);
    }

    pub(super) fn round_ends(&mut self, chat: &mut Chat, data: &Value) {
        if self.is_round(data) {
            self.end_searches(chat);
            if let Some(turn) = &mut self.turn {
                turn.round = None;
            }
        }
    }

    fn is_round(&self, data: &Value) -> bool {
        self.turn.as_ref().and_then(|turn| turn.round.as_deref()) == Some(text(data, "turnId"))
    }

    pub(super) fn retrying(&mut self, chat: &mut Chat, data: &Value) {
        if !self.is_round(data) {
            return;
        }
        self.end_searches(chat);
        for id in list(data, "discardedMessageIds").filter_map(Value::as_str) {
            self.items.retract(chat, id);
        }
        for id in list(data, "discardedReasoningIds").filter_map(Value::as_str) {
            self.thoughts.retract(chat, id);
        }
        self.now = Some(ChatNow::Retrying);
    }

    /// Copilot makes room in its context by itself at a threshold, and nobody has to know of that.
    pub(super) fn compacts(&mut self, data: &Value) {
        let threshold = text(data, "trigger") == "threshold";
        if is_asked_for(data) || (self.turn.is_some() && !threshold) {
            self.compacting = Some(words(data, "compactionAttemptId").unwrap_or_default());
        }
    }

    pub(super) fn compacted(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        if self.compacting.as_deref() == Some(text(data, "compactionAttemptId")) {
            self.compacting = None;
            let note = if is_asked_for(data) && data["success"] == true {
                ChatNote::Compacted.into()
            } else if text(data, "trigger") == "manual" {
                failed_note(own_words(text(data, "error")), "/compact")
            } else {
                // The change of the model says why it failed.
                return;
            };
            chat.push(at, note);
        }
    }

    pub(super) fn message_begins(&mut self, data: &Value) {
        if !self.items.knows(text(data, "messageId")) {
            self.now = Some(ChatNow::Writing);
        }
    }

    pub(super) fn message_grows(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let (id, more) = (text(data, "messageId"), text(data, "deltaContent"));
        if !more.is_empty() && self.items.grow(chat, id, at, more, answer) {
            self.now = Some(ChatNow::Writing);
        }
    }

    pub(super) fn message(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let id = text(data, "messageId");
        let said = text(data, "content");
        let empty = said.trim().is_empty();
        if let Some(item) = self.items.get(id) {
            let Some(ChatBody::Text { text, .. }) = chat.body(item) else {
                return;
            };
            if !empty {
                chat.put(item, answer(said, false));
            } else if text.trim().is_empty() {
                chat.remove(item);
            } else {
                chat.finish_text(item);
            }
        } else if empty {
            self.items.retract(chat, id);
        } else {
            self.items.show(chat, id, at, answer(said, false));
        }
        if let Some(item) = self.items.get(id) {
            chat.set_sources(item, at, sources(list(data, "sources")));
        }
        if matches!(self.now, Some(ChatNow::Writing | ChatNow::Retrying)) {
            self.now = writing(chat).then_some(ChatNow::Writing);
        }
    }

    pub(super) fn thought(&mut self, chat: &mut Chat, data: &Value, at: u64, done: bool) {
        let id = text(data, "reasoningId");
        if done {
            let whole = text(data, "content");
            self.thoughts.finish(chat, id, at, whole, reasoning);
            self.now.take_if(|now| *now == ChatNow::Thinking);
            return;
        }
        let more = text(data, "deltaContent");
        if more.is_empty() {
            return;
        }
        if !self.thoughts.knows(id) {
            // The one before is over. Copilot says so only after the last one.
            chat.finish_thoughts();
        }
        if self.thoughts.grow(chat, id, at, more, reasoning) {
            self.now = Some(ChatNow::Thinking);
        }
    }

    pub(super) fn aborted(&mut self) {
        self.compacting = None;
        if let Some(turn) = &mut self.turn {
            turn.stopped = true;
        }
    }

    pub(super) fn failed(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        self.compacting = None;
        if let Some(turn) = &mut self.turn {
            turn.failed = true;
        }
        let note = failed_note(own_words(text(data, "errorType")), text(data, "message"));
        chat.push(at, note);
    }

    /// The agent is at rest, or with `of_session` also what it left in the background.
    pub(super) fn rests(&mut self, chat: &mut Chat, data: &Value, at: u64, of_session: bool) {
        if let Some(turn) = &mut self.turn {
            turn.stopped |= data["aborted"] == true;
        }
        self.end_turn(chat, at, !of_session);
    }

    pub(super) fn end_turn(&mut self, chat: &mut Chat, at: u64, assistant_idle: bool) {
        self.now = None;
        self.compacting = None;
        let Some(turn) = self.turn.take() else {
            chat.finish_open(false, |_, tool| !assistant_idle && tool.in_background());
            return;
        };
        self.helpers
            .retain(|_, helper| helper.background && !turn.stopped && !turn.failed);
        chat.finish_open(
            assistant_idle && !turn.stopped && !turn.failed,
            |id, tool| {
                (!assistant_idle || !tool.in_background())
                    && !self.helpers.values().any(|helper| helper.item == id)
            },
        );
        if (turn.stopped || turn.failed)
            && let Some(handed) = &mut self.handed
        {
            handed.uncertain = true;
        }
        if !self.stopping {
            self.retire_handed(chat);
        }
        let end = if turn.stopped {
            TurnEnd::Stopped
        } else if turn.failed {
            TurnEnd::Failed
        } else {
            TurnEnd::Done
        };
        let ms = at.saturating_sub(turn.began);
        chat.push(at, ChatBody::Turn { end, ms });
        self.requests.clear();
        chat.close_asks(|ask| helper_call(&self.helpers, &ask.call).is_none());
    }
}

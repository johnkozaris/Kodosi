//! The turn of Claude: what it writes and thinks in it, and how it ends.

use serde_json::Value;

use super::{Claude, NO_CONTENT};
use crate::chat::{
    facts::ChatNow,
    host::{
        agents::bodies::{answer, reasoning, sources},
        json::{list, number, text},
        state::Chat,
    },
    items::{ChatBody, ChatNote, TurnEnd},
    steps::ToolState,
};

/// The turn that runs.
pub(super) struct Turn {
    pub(super) stopped: bool,
}

/// Words that Claude writes now.
pub(super) struct Writing {
    pub(super) block: u64,
    pub(super) item: String,
    pub(super) thought: bool,
}

impl Claude {
    pub(super) fn write(&mut self, chat: &mut Chat, event: &Value, at: u64, thought: bool) {
        let block = number(event, "block");
        let more = text(event, "text");
        self.now = Some(if thought {
            ChatNow::Thinking
        } else {
            ChatNow::Writing
        });
        if more.is_empty() {
            return;
        }
        match self.writing.back() {
            Some(writing) if writing.block == block && writing.thought == thought => {
                chat.grow(&writing.item, more)
            }
            _ => {
                self.end_writing(chat);
                let item = chat.push(
                    at,
                    if thought {
                        reasoning(more, true)
                    } else {
                        answer(more, true)
                    },
                );
                self.writing.push_back(Writing {
                    block,
                    item,
                    thought,
                });
            }
        }
    }

    pub(super) fn written(&mut self, chat: &mut Chat, block: &Value, at: u64) {
        let thought = text(block, "type") == "thinking";
        let whole = text(block, "text");
        if thought && whole.is_empty() {
            return;
        }
        let known = self
            .writing
            .iter()
            .position(|writing| writing.thought == thought)
            .and_then(|index| self.writing.remove(index));
        if whole.is_empty() || whole == NO_CONTENT {
            if let Some(known) = known {
                chat.finish_text(&known.item);
            }
            return;
        }
        let body = if thought {
            reasoning(whole, false)
        } else {
            answer(whole, false)
        };
        let id = match known {
            Some(writing) => {
                chat.put(&writing.item, body);
                writing.item
            }
            None => chat.push(at, body),
        };
        if !thought {
            chat.set_sources(&id, at, sources(list(block, "sources")));
        }
    }

    pub(super) fn end_writing(&self, chat: &mut Chat) {
        if let Some(writing) = self.writing.back() {
            chat.finish_text(&writing.item);
        }
    }

    /// Claude makes its context smaller. The command for it is done with the start. It can end without
    /// that work: there was too little to do, it failed, or somebody stopped it.
    pub(super) fn compacts(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let phase = text(event, "phase");
        self.compacting = phase == "start";
        let compact = self.handed.iter().position(|handed| {
            handed.receipt.is_command() && handed.text.split_whitespace().next() == Some("/compact")
        });
        if self.compacting
            && let Some(handed) = compact.and_then(|index| self.handed.remove(index))
        {
            self.ran_command(chat, &handed.queued, at);
        }
        if phase == "end" {
            chat.push(at, ChatNote::Compacted);
        }
    }

    pub(super) fn end_turn(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
        self.compacting = false;
        let works = |item: &str| {
            let call = self.calls.name_of(item);
            call.is_some_and(|call| self.works(call))
        };
        let unwritten = chat.those(|item| match &item.body {
            ChatBody::Tool { tool } => {
                tool.state == ToolState::Preparing && tool.target.is_empty() && !works(&item.id)
            }
            _ => false,
        });
        for item in unwritten {
            chat.remove(&item);
        }
        chat.finish_open(false, |item, _| !works(item));
        let end = match text(event, "reason") {
            "aborted" => TurnEnd::Stopped,
            "error" => TurnEnd::Failed,
            "refusal" => TurnEnd::Refused,
            _ if stopped => TurnEnd::Stopped,
            _ => TurnEnd::Done,
        };
        let ms = number(event, "ms");
        chat.push(at, ChatBody::Turn { end, ms });
        chat.close_asks(|ask| {
            let helper = self.helpers.get(&ask.helper);
            helper.is_none_or(|helper| !helper.working)
        });
    }
}

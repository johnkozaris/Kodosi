//! What Claude says, and the rows of its transcript.

use serde_json::Value;

use super::{
    Claude, NO_CONTENT, Writing,
    tools::{described, fail, finish, is_hidden},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        MOST_DIALOGUE, MOST_OUTPUT,
        agent::{answer, list, number, person, reasoning, said_in, sources, text},
        cut::start_of,
        pictures,
        places::Places,
        state::Chat,
    },
    items::ChatNote,
    steps::ToolState,
};

impl Claude {
    pub(super) fn history(&mut self, chat: &mut Chat, event: &Value) {
        for row in list(event, "rows") {
            if !self.rows.is_new(text(row, "uuid")) {
                continue;
            }
            let words = text(row, "text");
            if text(row, "role") == "user" {
                if crate::provider::claude_prompt(words) {
                    chat.push(0, person(words, None));
                }
                continue;
            }
            if !words.is_empty() && words != NO_CONTENT {
                chat.push(0, answer(words, false));
            }
            for used in list(row, "toolUses") {
                let (name, input) = (text(used, "tool"), &used["input"]);
                if is_hidden(name, input) {
                    continue;
                }
                let mut tool = described(name, input, &Places::of(chat));
                let pending = text(used, "pending");
                if !pending.is_empty() {
                    self.calls.show(chat, pending, 0, tool);
                    continue;
                }
                if used["isError"] == true {
                    tool.state = if used["interrupted"] == true {
                        ToolState::Stopped
                    } else {
                        ToolState::Failed
                    };
                    fail(&mut tool, text(used, "text"));
                } else {
                    tool.state = ToolState::Done;
                    finish(&mut tool, text(used, "text"));
                }
                tool.pictures = pictures::all(list(used, "pictures"));
                let id = chat.push(0, tool);
                if name == "WebSearch" {
                    chat.set_sources(&id, 0, sources(list(used, "sources")));
                }
            }
        }
    }

    pub(super) fn row(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        if !self.rows.is_new(text(event, "uuid")) {
            return;
        }
        let helper = text(event, "agent");
        let door = text(event, "door");
        if matches!(door, "prompt" | "delivery") && helper.is_empty() {
            self.prompt(chat, event, at);
            return;
        }
        for block in list(event, "content") {
            match (door, text(block, "type")) {
                ("command", "text") if helper.is_empty() => {
                    self.command(chat, event, text(block, "text"), at);
                }
                ("response", "text" | "thinking") if helper.is_empty() => {
                    self.written(chat, block, at)
                }
                ("response", "text") => self.said(chat, helper, text(block, "text")),
                ("response", "tool_use") if helper.is_empty() => self.call(chat, block, at),
                ("response", "tool_use") => self.step(chat, helper, block),
                ("tool-result", "tool_result") => self.result(chat, block),
                _ => {}
            }
        }
    }

    pub(super) fn recap(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        if !self.rows.is_new(text(event, "uuid")) {
            return;
        }
        let words = said_in(event, "content");
        let text = start_of(words.trim(), MOST_OUTPUT).to_owned();
        if !text.is_empty() {
            chat.push(at, ChatNote::Recap { text });
        }
    }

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
                if self.writing.len() >= MOST_DIALOGUE {
                    self.writing.pop_front();
                }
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
}

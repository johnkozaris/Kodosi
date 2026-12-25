//! The rows of Claude's transcript, the new ones and those of its record.

use std::collections::{HashSet, VecDeque};

use serde_json::Value;

use super::{Claude, messages::context_table};
use crate::chat::{
    host::{
        MOST_OUTPUT,
        agents::Agent,
        cut::start_of,
        json::{list, said_in, text},
        state::Chat,
    },
    items::ChatNote,
};

const MOST_ROWS: usize = 4096;

/// The rows that the chat has.
#[derive(Default)]
pub(super) struct Rows {
    seen: HashSet<String>,
    order: VecDeque<String>,
}

impl Rows {
    pub(super) fn is_new(&mut self, uuid: &str) -> bool {
        if uuid.is_empty() {
            return true;
        }
        if !self.seen.insert(uuid.to_owned()) {
            return false;
        }
        self.order.push_back(uuid.to_owned());
        if self.order.len() > MOST_ROWS
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        true
    }
}

impl Claude {
    /// Each row that Claude has on record comes with the events that told it when it was new.
    pub(super) fn history(&mut self, chat: &mut Chat, event: &Value) {
        for row in list(event, "rows") {
            if self.rows.is_new(text(row, "uuid")) {
                for told in list(row, "events") {
                    self.apply(chat, told);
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
        if door == "prompt" && helper.is_empty() {
            self.prompt(chat, event, at);
            return;
        }
        for block in list(event, "content") {
            match (door, text(block, "type")) {
                ("command", "text") if helper.is_empty() => {
                    self.answered(chat, text(block, "text"), at);
                }
                ("context", "text") if helper.is_empty() => {
                    context_table(chat, text(block, "text"), at);
                }
                ("response", "text" | "thinking") if helper.is_empty() => {
                    self.written(chat, block, at)
                }
                ("response", "text") => self.said(chat, helper, text(block, "text")),
                ("response", "tool_use") if helper.is_empty() => self.call(chat, block, at),
                ("response", "tool_use") => self.step(chat, helper, block),
                ("tool-result", "tool_result") => self.result(chat, block, at),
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
}

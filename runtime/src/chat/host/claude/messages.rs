//! The messages of people to Claude, and what became of them.

use serde_json::Value;
use tokio::time::Instant;

use super::{Claude, Handed, NO_CONTENT, PROMPT_RECEIPT_LIMIT, Receipt, STOPPED};
use crate::{
    chat::{
        host::{
            MOST_TARGET, MOST_TEXT,
            agent::{answer, failed_note, parts, person, pictured, text},
            cut::{joined, start_of},
            pictures,
            state::Chat,
        },
        items::{ChatGiven, ChatPicture},
    },
    text::without_escapes,
};

pub(super) fn between<'a>(row: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let after = &row[row.find(start)? + start.len()..];
    Some(&after[..after.find(end)?])
}

impl Claude {
    pub(super) fn prompt(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let origin = &event["origin"];
        let from_chat = text(origin, "kind") == "plugin"
            && text(origin, "name") == crate::agents::PLUGIN_NAME
            && origin["asUser"] == true;
        if !from_chat && (text(event, "door") != "prompt" || text(origin, "kind") != "composer") {
            return;
        }
        let words = joined(
            parts(event, "content", "text").map(|block| text(block, "text")),
            "\n",
            MOST_TEXT,
        );
        let pictures = pictures::all(parts(event, "content", "image"));
        if !words.is_empty() || !pictures.is_empty() {
            let handed = if from_chat {
                self.take_prompt(&words)
            } else {
                None
            };
            self.person_said(chat, &words, handed, pictures, at);
        }
    }

    pub(super) fn command(&mut self, chat: &mut Chat, event: &Value, row: &str, at: u64) {
        if let Some(output) = between(row, "<local-command-stdout>", "</local-command-stdout>") {
            let output = without_escapes(output);
            let output = output.trim();
            if !output.is_empty() && output != NO_CONTENT {
                chat.push(at, answer(output, false));
            }
            return;
        }
        if let Some(error) = between(row, "<local-command-stderr>", "</local-command-stderr>") {
            chat.push(at, failed_note(without_escapes(error).trim(), ""));
            return;
        }
        let Some(name) = between(row, "<command-name>", "</command-name>") else {
            return;
        };
        let arguments = between(row, "<command-args>", "</command-args>").unwrap_or_default();
        let words = format!("{} {}", name.trim(), arguments.trim());
        let words = words.trim_end();
        if self.ran.take_if(|ran| ran == words).is_some() {
            return;
        }
        let origin = &event["origin"];
        let from_chat = (text(origin, "kind") == "plugin"
            && text(origin, "name") == crate::agents::PLUGIN_NAME)
            || (text(origin, "kind") == "engine"
                && self.handed.iter().any(|handed| handed.text == words));
        if !from_chat && text(origin, "kind") != "composer" {
            return;
        }
        if from_chat
            && self
                .changes
                .pop_front_if(|change| change == words)
                .is_some()
        {
            return;
        }
        let handed = if from_chat {
            self.handed
                .iter()
                .position(|item| item.receipt == Receipt::Command && item.text == words)
                .and_then(|index| self.handed.remove(index))
        } else {
            None
        };
        self.person_said(chat, words, handed, Vec::new(), at);
    }

    fn take_prompt(&mut self, words: &str) -> Option<Handed> {
        // A hook can rewrite a prompt. A late echo, however, can only claim its exact words.
        let index = self
            .handed
            .iter()
            .position(|item| item.receipt != Receipt::Command && item.text == words)
            .or_else(|| {
                self.handed
                    .iter()
                    .position(|item| matches!(item.receipt, Receipt::Prompt | Receipt::Accepted(_)))
            })?;
        self.handed.remove(index)
    }

    fn person_said(
        &mut self,
        chat: &mut Chat,
        words: &str,
        handed: Option<Handed>,
        pictures: Vec<ChatPicture>,
        at: u64,
    ) {
        self.end_writing(chat);
        if let Some(handed) = handed {
            chat.read(&handed.queued, at, |by| pictured(words, by, pictures));
        } else {
            chat.queue.rests = false;
            chat.push(at, pictured(words, None, pictures));
        }
    }

    pub(super) fn waits(&mut self, chat: &mut Chat, event: &Value) {
        let n = event["n"].as_u64();
        if self.turn.is_some() || self.compacting {
            return;
        }
        if let Some(handed) = self.handed.iter().find(|handed| Some(handed.n) == n) {
            chat.queue.in_terminal(&handed.queued);
            chat.give(&handed.queued, ChatGiven::Turn);
            if event["picker"] == true {
                self.picker = n;
            }
        }
    }

    /// Claude says what became of a message.
    pub(super) fn did(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let (error, drop) = (text(event, "error"), text(event, "drop"));
        let n = event["n"].as_u64();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let receipt = self.handed[index].receipt;
        if error.is_empty() && drop.is_empty() && receipt != Receipt::Command {
            if receipt == Receipt::Prompt {
                self.handed[index].receipt =
                    Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
            }
            return;
        }
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        self.picker.take_if(|picker| *picker == handed.n);
        if receipt == Receipt::Prompt && STOPPED.contains(&drop) {
            chat.queue.take_back(&handed.queued);
            chat.queue.rests = true;
        } else if receipt == Receipt::Command && drop.is_empty() {
            self.ran_command(chat, handed, at);
            if !error.is_empty() {
                chat.push(at, failed_note(error, ""));
            }
        } else {
            let reason = if drop.is_empty() { error } else { drop };
            let reason = start_of(reason, MOST_TARGET).to_owned();
            chat.queue.give_back(&handed.queued, reason);
        }
    }

    pub(super) fn ran_command(&mut self, chat: &mut Chat, handed: Handed, at: u64) {
        self.end_writing(chat);
        chat.read(&handed.queued, at, |by| person(&handed.text, by));
        self.ran = Some(handed.text);
    }
}

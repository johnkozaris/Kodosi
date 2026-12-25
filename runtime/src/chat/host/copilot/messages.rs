//! The messages of people to Copilot, and what became of them.

use serde_json::Value;

use super::{Copilot, tools::is_picture};
use crate::{
    chat::{
        host::{
            agent::{answer, failed_note, list, pictured, text, words},
            pictures,
            state::Chat,
        },
        items::ChatGiven,
    },
    text::without_escapes,
};

impl Copilot {
    pub(super) fn said_by_person(&mut self, chat: &mut Chat, id: &str, data: &Value, at: u64) {
        let said = text(data, "content");
        let pictures = list(data, "attachments")
            .filter(|attached| is_picture(attached))
            .map(pictures::sent)
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return;
        }
        let row = if let Some(handed) = self.handed.take_if(|handed| handed.text == said) {
            chat.read(&handed.queued, at, |by| pictured(said, by, pictures));
            handed.queued
        } else {
            chat.queue.rests = false;
            chat.push(at, pictured(said, self.senders.remove(id), pictures))
        };
        self.people.remember(chat, id, row);
    }

    pub(super) fn did(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let n = event["n"].as_u64();
        let error = if event["timedOut"] == true {
            Some(
                text!("No answer arrived in time, and Kodosi did not send the request again.")
                    .to_string(),
            )
        } else {
            words(event, "error")
        };
        if event["stop"] == true {
            self.stopping = false;
            if let Some(handed) = &mut self.handed {
                handed.uncertain |= error.is_some();
            }
            if let Some(turn) = &mut self.turn {
                if error.is_some() {
                    turn.stopped = false;
                }
            } else {
                if error.is_none() {
                    self.compacting = None;
                }
                self.retire_handed(chat);
            }
        } else if let Some(change) = self.changes.iter().position(|change| Some(*change) == n) {
            self.changes.remove(change);
        } else if n.is_some() {
            self.sent_message(chat, n, error, event, at);
            return;
        }
        if let Some(error) = error {
            chat.push(at, failed_note(&error, ""));
        }
    }

    fn sent_message(
        &mut self,
        chat: &mut Chat,
        n: Option<u64>,
        error: Option<String>,
        event: &Value,
        at: u64,
    ) {
        let Some(handed) = self.handed.take_if(|handed| Some(handed.n) == n) else {
            return;
        };
        if let Some(error) = error {
            if handed.into_turn {
                if let Some(turn) = &mut self.turn {
                    turn.refuses_messages = true;
                }
                chat.queue.take_back(&handed.queued);
            } else {
                chat.queue.refuse(&handed.queued, error);
            }
        } else if event["back"] == true {
            chat.queue.take_back(&handed.queued);
        } else if event["terminal"] == true {
            chat.queue.take_back(&handed.queued);
            chat.queue.in_terminal(&handed.queued);
        } else if let Some(said) = event["said"].as_str() {
            chat.ran(&handed.queued, at);
            let said = without_escapes(said);
            if !said.trim().is_empty() {
                chat.push(at, answer(&said, false));
            }
        } else if !handed.expects_echo {
            chat.queue.remove(&handed.queued);
        } else {
            if handed.into_turn {
                chat.give(&handed.queued, ChatGiven::Step);
            }
            self.handed = Some(handed);
        }
    }

    pub(super) fn retire_handed(&mut self, chat: &mut Chat) {
        if let Some(handed) = self.handed.take() {
            if handed.uncertain {
                chat.queue.unconfirm(&handed.queued);
            } else {
                chat.queue.remove(&handed.queued);
            }
        }
    }
}

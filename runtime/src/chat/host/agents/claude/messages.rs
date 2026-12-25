//! The messages of people to Claude, and what became of them.

use serde_json::{Value, json};
use tokio::time::{Duration, Instant};

use super::{Claude, NO_CONTENT};
use crate::{
    chat::{
        host::{
            MOST_TARGET, MOST_TEXT,
            agents::bodies::{answer, failed_note},
            cut::{joined, start_of},
            json::{parts, text},
            mention::{person, pictured, with_attached_pictures},
            pictures,
            state::Chat,
        },
        items::{ChatBody, ChatGiven, ChatPicture},
    },
    text::without_escapes,
};

const PROMPT_RECEIPT_LIMIT: Duration = Duration::from_mins(1);
/// The answer to `/context` begins so.
const CONTEXT: &str = "Context usage";
pub(super) const RENAME: &str = "/rename ";
const STOPPED: [&str; 2] = [
    "the prompt was removed from the queue before it ran",
    "the session was stopped and nobody has sent input since",
];

/// A message that Claude has.
pub(super) struct Handed {
    pub(super) n: u64,
    pub(super) queued: String,
    pub(super) text: String,
    pub(super) receipt: Receipt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Receipt {
    /// A command runs, and nothing else goes out.
    Command,
    /// It takes longer, so the chat says that Claude works.
    Works,
    /// A command shows something in the terminal until somebody closes it. The next command waits.
    View,
    /// A command offers a choice in the terminal. Whatever comes next ends it.
    Choice,
    Prompt,
    Accepted(Instant),
    Unconfirmed,
}

impl Receipt {
    pub(super) const fn is_command(self) -> bool {
        matches!(
            self,
            Self::Command | Self::Works | Self::View | Self::Choice
        )
    }
}

pub(super) fn between<'a>(row: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let after = &row[row.find(start)? + start.len()..];
    Some(&after[..after.find(end)?])
}

impl Claude {
    /// What waits for Claude goes to it, as far as it takes something now. A command goes alone.
    pub(super) fn hand_over(&mut self, chat: &mut Chat) -> Vec<Value> {
        let mut commands = Vec::new();
        let any = |receipt: fn(Receipt) -> bool| {
            let mut handed = self.handed.iter();
            handed.any(|handed| receipt(handed.receipt))
        };
        let runs = any(|receipt| matches!(receipt, Receipt::Command | Receipt::Works));
        if self.switches || self.compacting || runs || !chat.asks.is_empty() {
            return commands;
        }
        let waits = any(|receipt| !matches!(receipt, Receipt::Choice | Receipt::Unconfirmed));
        let starts = self.turn.is_none() && !waits;
        while let Some(next) = chat.queue.next() {
            let command = next.is_command();
            if command && (!starts || !commands.is_empty()) {
                break;
            }
            let queued = next.shown.id.clone();
            let text = if command {
                next.said.clone()
            } else {
                with_attached_pictures(&next.said, &next.pictured)
            };
            self.sent += 1;
            let what = if command { "command" } else { "prompt" };
            let prompt = json!({"do": what, "n": self.sent, "text": text});
            chat.queue.goes_out(&queued);
            let receipt = if command {
                Receipt::Command
            } else {
                let given = if starts && commands.is_empty() {
                    ChatGiven::Turn
                } else {
                    ChatGiven::Step
                };
                chat.give(&queued, given);
                Receipt::Prompt
            };
            commands.push(prompt);
            self.handed.push_back(Handed {
                n: self.sent,
                queued,
                text,
                receipt,
            });
            if command {
                break;
            }
        }
        commands
    }

    /// The link is heard again. What Claude accepted long ago and never wrote down did not reach it.
    pub(super) fn wait_on(&mut self, chat: &mut Chat) {
        // The next step can be minutes away. Only idle time after acceptance counts
        // against a missing transcript row, never time spent waiting for a tool.
        let busy = self.turn.is_some() || self.compacting || !chat.asks.is_empty();
        self.handed.retain_mut(|item| {
            match item.receipt {
                Receipt::Accepted(_) if busy => {
                    item.receipt = Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
                }
                Receipt::Accepted(until) if Instant::now() >= until => {
                    chat.queue.unconfirm(&item.queued);
                    item.receipt = Receipt::Unconfirmed;
                }
                Receipt::Unconfirmed => return chat.queue.has_returned(&item.queued),
                _ => {}
            }
            true
        });
    }

    /// Whether something that a command opened in the terminal closes with an Escape.
    pub(super) fn close_view(&mut self, chat: &mut Chat, queued: &str) -> bool {
        let mut handed = self.handed.iter();
        let Some(index) = handed.position(|handed| handed.queued == queued) else {
            return false;
        };
        let receipt = self.handed[index].receipt;
        if receipt == Receipt::Choice {
            self.handed.remove(index);
            chat.queue.remove(queued);
        }
        matches!(receipt, Receipt::View | Receipt::Choice)
    }

    /// Something that a person wrote is in the conversation. It has the number of a message when it
    /// comes from the chat.
    pub(super) fn prompt(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let words = event["said"].as_str().map_or_else(
            || {
                let blocks = parts(event, "content", "text");
                joined(blocks.map(|block| text(block, "text")), "\n", MOST_TEXT)
            },
            str::to_owned,
        );
        // An older record does not say who wrote a message.
        if event["unsigned"] == true && !crate::provider::claude_prompt(&words) {
            return;
        }
        let pictures = pictures::all(parts(event, "content", "image"));
        if !words.is_empty() || !pictures.is_empty() {
            let handed = event["n"].as_u64().and_then(|n| {
                let index = self.handed.iter().position(|handed| handed.n == n)?;
                self.handed.remove(index)
            });
            // Kodosi names a conversation so. In the record nothing tells it from a person.
            self.renaming = handed.is_none() && words.starts_with(RENAME);
            if !self.renaming {
                self.person_said(chat, &words, handed, pictures, at);
            }
        }
    }

    /// What a command answered. The command itself comes as words of the person who ran it.
    pub(super) fn answered(&mut self, chat: &mut Chat, row: &str, at: u64) {
        if let Some(output) = between(row, "<local-command-stdout>", "</local-command-stdout>") {
            let output = without_escapes(output);
            let output = output.trim();
            let named = std::mem::take(&mut self.renaming);
            if !named && !output.is_empty() && output != NO_CONTENT {
                let item = chat.push(at, answer(output, false));
                self.context = output.starts_with(CONTEXT).then_some(item);
            }
        } else if let Some(error) =
            between(row, "<local-command-stderr>", "</local-command-stderr>")
        {
            chat.push(at, failed_note(without_escapes(error).trim(), ""));
        }
    }

    /// What `/context` shows, as Claude writes it for itself: with tables in place of the signs that
    /// its terminal draws. The terminal shows the first one, and the others only after `/context all`.
    pub(super) fn context_table(&mut self, chat: &mut Chat, written: &str, at: u64) {
        let said = chat.items().iter().rev().find_map(|item| match &item.body {
            ChatBody::Person { text, .. } => Some(text.as_str()),
            _ => None,
        });
        let all = said.is_some_and(|words| words.ends_with(" all"));
        let others = written.match_indices("\n### ").nth(1).filter(|_| !all);
        let shown = others.map_or(written, |(start, _)| &written[..start]);
        let table = answer(shown.trim(), false);
        let last = chat.items().last().map(|item| &item.id);
        match self.context.take().filter(|signs| last == Some(signs)) {
            Some(signs) => chat.put(&signs, table),
            None => drop(chat.push(at, table)),
        }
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

    /// Whether a command takes its time.
    pub(super) fn runs_command(&self) -> bool {
        let mut handed = self.handed.iter();
        handed.any(|handed| handed.receipt == Receipt::Works)
    }

    pub(super) fn works_on(&mut self, chat: &mut Chat, event: &Value) {
        let n = event["n"].as_u64();
        let mut handed = self.handed.iter_mut();
        if let Some(handed) = handed.find(|handed| Some(handed.n) == n) {
            chat.give(&handed.queued, ChatGiven::Turn);
            handed.receipt = Receipt::Works;
        }
    }

    pub(super) fn waits(&mut self, chat: &mut Chat, event: &Value) {
        let n = event["n"].as_u64();
        let mut handed = self.handed.iter_mut();
        if let Some(handed) = handed.find(|handed| Some(handed.n) == n) {
            handed.receipt = if event["choice"] == true {
                Receipt::Choice
            } else {
                Receipt::View
            };
            chat.queue.in_terminal(&handed.queued);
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
        if error.is_empty() && drop.is_empty() && !receipt.is_command() {
            if receipt == Receipt::Prompt {
                self.handed[index].receipt =
                    Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
            }
            return;
        }
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        if receipt == Receipt::Prompt && STOPPED.contains(&drop) {
            chat.queue.take_back(&handed.queued);
            chat.queue.rests = true;
        } else if receipt.is_command() && drop.is_empty() {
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
        self.renaming = false;
        chat.read(&handed.queued, at, |by| person(&handed.text, by));
    }
}

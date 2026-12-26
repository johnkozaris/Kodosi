//! The chat of Antigravity.

mod asks;
mod items;
mod opening;
mod settings;
mod tools;
mod turn;

use std::{collections::HashSet, sync::Arc};

use serde_json::Value;

use super::{
    Agent, Route,
    bodies::{failed_note, own_words, tasks},
    calls::{Calls, outcome},
    items::Items,
};
use crate::{
    agents::{GroupedPlan, SessionFace},
    chat::{
        facts::{ChatCommand, ChatContext, ChatNow},
        host::{
            command::{offered, slash},
            json::{list, number, text, words},
            state::{Chat, Doing},
        },
        items::ChatPicture,
    },
    text::Text,
};

use settings::changes;
use turn::Turn;

#[cfg(unix)]
pub(super) use asks::unanswered;
#[cfg(unix)]
pub(super) use opening::{can_reopen, cannot_reopen, is_signed_out};

pub(super) const SIGN_IN: &str = "kodosi/signIn";
pub(super) const FORM: &str = "elicitation/create";
const MOST_SHOWN: usize = 1024;

#[derive(Default)]
pub(super) struct Antigravity {
    calls: Calls<Self>,
    offers: Offers,
    folder: String,
    start: Value,
    conversation: Option<String>,
    starting: bool,
    turn: Option<Turn>,
    items: Items,
    writing: Option<String>,
    told: Option<Told>,
    options: Vec<Value>,
    advertised: Vec<ChatCommand>,
    modes: Vec<String>,
    models: Vec<String>,
    plan: Option<Arc<GroupedPlan>>,
    now: Option<ChatNow>,
    shown: HashSet<String>,
}

/// A message of a person that comes again in pieces, as it came so far.
#[derive(Default)]
struct Told {
    item: Option<String>,
    said: String,
    pictures: Vec<ChatPicture>,
}

#[derive(Default, Clone, Copy)]
struct Offers {
    unrestricted: bool,
    pictures: bool,
}

impl Antigravity {
    pub(super) const NAME: &'static str = "antigravity";

    fn clear_plan(&mut self, chat: &mut Chat) {
        if self.plan.take().is_some() {
            chat.change_facts(|facts| facts.limits.clear());
        }
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let params = &event["p"];
        if text(event, "m") != "session/update"
            || self
                .conversation
                .as_deref()
                .is_some_and(|conversation| text(params, "sessionId") != conversation)
        {
            return;
        }
        let update = &params["update"];
        let kind = text(update, "sessionUpdate");
        if matches!(
            kind,
            "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" | "tool_call"
        ) {
            self.begin(chat, at);
        }
        match kind {
            "user_message_chunk" => self.told(chat, update, at),
            "agent_message_chunk" => self.write(chat, update, at, false),
            "agent_thought_chunk" => self.write(chat, update, at, true),
            "tool_call" | "tool_call_update" => self.tool(chat, update, at),
            "plan" => chat.tasks = tasks(list(update, "entries"), "content"),
            "current_mode_update" => self.show_mode(chat, text(update, "currentModeId")),
            "config_option_update" => self.took(chat, update),
            "available_commands_update" => {
                let commands = list(update, "availableCommands").filter_map(|command| {
                    let origin = words(command, "origin").or_else(|| words(command, "source"));
                    Some(ChatCommand {
                        origin: origin.unwrap_or_default(),
                        hint: words(&command["input"], "hint").unwrap_or_default(),
                        opens: None,
                        ..offered(command)?
                    })
                });
                self.advertised = ChatCommand::catalog(commands);
                self.publish_commands(chat);
            }
            "usage_update" => {
                if let (Some(tokens), Some(window)) =
                    (update["used"].as_u64(), update["size"].as_u64())
                {
                    chat.change_facts(|facts| {
                        facts.context = Some(ChatContext::of(tokens, window));
                    });
                }
            }
            _ => {}
        }
    }

    /// The person wrote in the terminal.
    fn typed(&mut self, chat: &mut Chat, line: &str) {
        if !line.is_empty() && changes(line).is_none() {
            chat.enqueue(line.to_owned().into(), None, Vec::new(), false);
        } else {
            self.setting(line);
        }
    }
}

impl Agent for Antigravity {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        let kind = text(event, "k");
        if !chat.linked && !matches!(kind, "hello" | "end") {
            return;
        }
        match kind {
            "hello" => self.hello(chat, event, at),
            // What comes before the start is from the conversation that goes on, and nobody says when it was.
            "note" => self.note(chat, event, if self.starting { 0 } else { at }),
            "request" => self.request(chat, event, at),
            "reply" => {
                if let Some(then) = self.calls.answered(event) {
                    then(self, chat, at, outcome(event));
                }
            }
            "typed" => self.typed(chat, text(event, "text").trim()),
            "usage" if self.conversation.is_some() => {
                let now = crate::clock::now_ms();
                let plan = crate::agents::antigravity_plan(&event["usage"], at, now);
                self.plan = plan.map(Arc::new);
                self.show_options(chat);
            }
            "interrupt" => {
                self.cancel(chat);
                chat.close_asks(|_| true);
            }
            "end" => self.lost(chat),
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        self.calls.clear();
        self.clear_plan(chat);
        self.turn = None;
        self.now = None;
        self.writing = None;
        self.told = None;
        chat.leave();
    }

    fn does(&self) -> Doing {
        if self.turn.is_some() {
            Doing::Works(self.now.clone())
        } else {
            Doing::Rests
        }
    }

    fn conversation(&self) -> Option<&str> {
        self.conversation.as_deref()
    }

    fn works_in(&self) -> SessionFace {
        SessionFace::Chat
    }

    fn plan(&self) -> Option<Arc<GroupedPlan>> {
        self.plan.clone()
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, Text> {
        self.configuration(text, literal)?;
        Ok(if slash(text).is_some() {
            Route::Command
        } else {
            Route::Message
        })
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let steers = self.turn.as_ref().is_none_or(|turn| !turn.stopped);
        if steers && !self.starting && chat.asks.is_empty() && !chat.queue.any_out() {
            self.send(chat);
        }
        self.calls.take()
    }

    fn says_when_it_reads(&self) -> bool {
        false
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        self.cancel(chat);
        chat.refuse_asks();
        None
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        if self.setting(line) {
            self.calls.take()
        } else {
            Vec::new()
        }
    }
}

fn failed(chat: &mut Chat, error: &Value, at: u64) {
    let detail = error.pointer("/data/message").unwrap_or(&error["data"]);
    let error = own_words(text(error, "message"));
    let note = failed_note(error, detail.as_str().unwrap_or_default());
    chat.push(at, note);
}

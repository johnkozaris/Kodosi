//! The chat of Claude Code.

mod asks;
mod commands;
mod facts;
mod helpers;
mod messages;
mod rows;
mod settings;
mod steps;
mod tools;
mod turn;

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use super::{Adapter, Route, bodies::own_words, items::Items};
use crate::{
    agents::{Agent, AgentSettings},
    chat::{
        facts::{ChatFacts, ChatNow},
        host::{
            MOST_OUTPUT,
            command::is_command,
            cut::ends_of,
            json::{list, number, text, words},
            state::{Chat, Doing},
        },
        items::ChatNote,
        steps::ToolState,
    },
    text::Text,
};

use asks::{Ways, mode};
use facts::{measure, started_with};
use helpers::Helper;
use messages::{Handed, RENAME, Receipt};
use rows::Rows;
use settings::{setting, setting_value};
use turn::{Turn, Writing};

pub(crate) use messages::is_prompt;

const REFUSED_WITH_WORDS: &str = "The user doesn't want to proceed with this tool use. The tool \
    use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To \
    tell you how to proceed, the user said:\n";
const NO_CONTENT: &str = "(no content)";

#[derive(Default)]
pub(super) struct Claude {
    /// The steps that show the calls. A call without a step is not for a person.
    calls: Items,
    helpers: HashMap<String, Helper>,
    rows: Rows,
    writing: VecDeque<Writing>,
    turn: Option<Turn>,
    now: Option<ChatNow>,
    compacting: bool,
    /// Claude answers next that its conversation has a new name. The name stands above the chat.
    renaming: bool,
    /// The item with the signs of the last `/context`, until Claude wrote them as a table.
    context: Option<String>,
    handed: VecDeque<Handed>,
    sent: u64,
    changing: Option<HashMap<String, String>>,
    /// Claude left the conversation that the chat shows, and the next one is not here yet.
    switches: bool,
    conversation: String,
    model: Option<String>,
    /// The model that somebody chose in Claude, in their words. Claude keeps it when it loads another
    /// conversation.
    typed_model: Option<String>,
    /// The effort that a command has set. Claude does not say which one it started with.
    effort: Option<String>,
    ways: Ways,
}

impl Claude {
    fn item_of(&self, call: &str) -> Option<&String> {
        self.calls.get(call).filter(|item| !item.is_empty())
    }

    fn hello(&mut self, chat: &mut Chat, event: &Value) {
        let conversation = text(event, "session");
        let other = !self.conversation.is_empty() && self.conversation != conversation;
        let other = other || event["rewound"] == true;
        if other {
            // The command that led here is done. What else waits was for the old conversation.
            let mut sent = chat.queue.active().iter();
            let done = sent.find(|message| message.out && message.is_command());
            if let Some(done) = done.map(|message| message.shown.id.clone()) {
                chat.queue.remove(&done);
            }
            self.handed.clear();
            chat.return_messages();
        }
        if other || self.switches {
            self.renew(chat);
        }
        conversation.clone_into(&mut self.conversation);
        chat.linked = true;
        let started_in = self.ways.greeted(event).and_then(mode);
        self.saw_mode(chat, event);
        self.switched(chat, event);
        chat.change_facts(|facts| {
            // Claude itself says both only with its first answer.
            facts.mode = facts.mode.or(started_in);
            let effort = started_with(event, "--effort").map(str::to_owned);
            facts.effort = facts.effort.take().or(effort);
            facts.agent = Some(Agent::Claude.name().to_owned());
            facts.draft_key = crate::chat::facts::draft_key(Agent::Claude, Some(conversation));
            facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
        });
        if let Some(usage) = event.get("usage") {
            measure(chat, usage);
        }
        self.changing = (event["settings"] == true).then(HashMap::new);
        self.publish_commands(chat, event);
    }

    /// Another conversation starts in the same program.
    fn renew(&mut self, chat: &mut Chat) {
        *self = Self {
            handed: std::mem::take(&mut self.handed),
            sent: self.sent,
            conversation: std::mem::take(&mut self.conversation),
            typed_model: self.typed_model.take(),
            effort: self.effort.take(),
            ways: self.ways.clone(),
            ..Self::default()
        };
        chat.reset();
    }

    fn end(&mut self, chat: &mut Chat, reason: &str) {
        // The link lets go of the prompts that Claude did not accept yet, so they wait again.
        self.handed.retain(|handed| {
            let waits = handed.receipt == Receipt::Prompt;
            if waits {
                chat.queue.take_back(&handed.queued);
            }
            !waits
        });
        if matches!(reason, "clear" | "resume") {
            self.switches = true;
        } else {
            self.lost(chat);
        }
    }
}

impl Adapter for Claude {
    fn kind(&self) -> Agent {
        Agent::Claude
    }

    fn runs(&self, _facts: &ChatFacts) -> AgentSettings {
        AgentSettings {
            model: self.model.clone(),
            effort: self.effort.clone(),
            ..AgentSettings::default()
        }
    }

    fn typed(&self) -> AgentSettings {
        AgentSettings {
            model: self.typed_model.clone(),
            effort: self.effort.clone(),
            ..AgentSettings::default()
        }
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        let helper = text(event, "agent");
        let kind = text(event, "k");
        if matches!(kind, "step" | "think" | "text" | "tool") {
            self.turn.get_or_insert(Turn { stopped: false });
        }
        match kind {
            "hello" => self.hello(chat, event),
            "history" => self.history(chat, event),
            // The next conversation brings all its rows when it is here.
            "row" if self.switches => {}
            "row" => self.row(chat, event, at),
            "turn" if helper.is_empty() => {
                self.turn = Some(Turn { stopped: false });
                self.now = None;
                chat.queue.rests = false;
            }
            "turn" => self.helper(helper).working = true,
            "step" => {
                self.end_writing(chat);
                self.writing.clear();
                self.compacting = false;
                chat.change_facts(|facts| {
                    facts.model = words(event, "model").or_else(|| facts.model.take());
                    facts.effort = words(event, "effort").or_else(|| facts.effort.take());
                });
            }
            "think" => self.write(chat, event, at, true),
            "text" => self.write(chat, event, at, false),
            "tool" => self.begin(chat, event, at),
            "stepEnd" => self.end_step(chat, event, at),
            "turnEnd" if helper.is_empty() => self.end_turn(chat, event, at),
            "turnEnd" => self.end_helper(chat, helper, event),
            "ask" => self.ask(chat, event),
            "releaseAsk" => {
                let id = text(event, "ask");
                chat.end_ask(|ask| ask.id == id, |_| (ToolState::Preparing, None));
            }
            "decided" => self.decided(chat, event),
            "done" => self.done(chat, event),
            "halted" => self.halted(chat, event),
            "agent" => self.started_helper(chat, event),
            "mode" | "measure" | "model" | "effort" | "cwd" => self.fact(chat, kind, event),
            "compact" => self.compacts(chat, event, at),
            "failure" => {
                let error = own_words(text(event, "error"));
                let text = ends_of(text(event, "details"), MOST_OUTPUT);
                chat.push(at, ChatNote::Failed { error, text });
            }
            "stop" => {
                if let Some(turn) = &mut self.turn {
                    turn.stopped = true;
                }
            }
            "end" => self.end(chat, text(event, "reason")),
            "did" => self.did(chat, event, at),
            "recap" => self.recap(chat, event, at),
            "works" => self.works_on(chat, event),
            "waits" => self.waits(chat, event),
            "commands" => self.publish_commands(chat, event),
            "settings" => chat.set_settings(list(event, "rows").filter_map(setting)),
            "set" => self.was_set(chat, event),
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        // A late word can still say what became of a message, but not of a command.
        self.handed.retain_mut(|handed| {
            let message = !handed.receipt.is_command();
            handed.receipt = Receipt::Unconfirmed;
            message
        });
        self.turn = None;
        self.now = None;
        self.compacting = false;
        for helper in self.helpers.values_mut() {
            helper.working = false;
        }
        chat.leave();
    }

    fn back(&mut self, chat: &mut Chat) {
        self.wait_on(chat);
        chat.linked = true;
    }

    fn relinked(&mut self) {
        self.handed.clear();
        // This is another Claude, which works as its own line says.
        self.typed_model = None;
        self.effort = None;
    }

    fn does(&self) -> Doing {
        if self.switches {
            Doing::Rests
        } else if self.compacting {
            Doing::Works(Some(ChatNow::Compacting))
        } else if self.turn.is_some() || self.runs_command() {
            Doing::Works(self.now.clone())
        } else {
            Doing::Rests
        }
    }

    /// Claude runs whatever begins with one of its commands.
    fn route(&self, text: &str, literal: bool) -> Result<Route, Text> {
        match is_command(text) {
            true if literal => Err(text!(
                "Claude Code takes words that begin with / as a command. Put another word first."
            )),
            true => Ok(Route::Command),
            false => Ok(Route::Message),
        }
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        self.hand_over(chat)
    }

    /// Claude says when a view closes, but not when a choice does, so that command goes at once.
    fn closes(&mut self, chat: &mut Chat, queued: &str) -> bool {
        self.close_view(chat, queued)
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        self.sent += 1;
        self.renaming = line.starts_with(RENAME);
        vec![json!({"do": "command", "n": self.sent, "text": line})]
    }

    fn settings(&mut self, chat: &mut Chat) -> Option<Value> {
        self.changing.as_ref()?;
        for setting in &mut chat.settings {
            setting.refusal = None;
        }
        Some(json!({"do": "settings"}))
    }

    fn set(&mut self, chat: &mut Chat, key: &str, value: &str) -> Option<Value> {
        let changing = self.changing.as_mut()?;
        let mut settings = chat.settings.iter_mut();
        let setting = settings.find(|setting| setting.key == key && !setting.locked)?;
        let typed = setting_value(setting, value)?;
        let before = std::mem::replace(&mut setting.value, value.to_owned());
        changing.entry(key.to_owned()).or_insert(before);
        setting.refusal = None;
        Some(json!({"do": "set", "key": key, "value": typed}))
    }

    /// Claude takes a stop from the link for a turn only.
    fn stops_by_key(&self) -> bool {
        self.turn.is_none() && (self.compacting || self.runs_command())
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        let stops = !chat.refuse_asks() && self.turn.is_some();
        stops.then(|| json!({"do": "stop"}))
    }
}

//! The chat of Claude Code.

mod asks;
mod messages;
mod rows;
mod settings;
mod steps;
mod tools;

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Value, json};
use tokio::time::{Duration, Instant};

use super::{Agent, Route, items::Items};
use crate::{
    agents::AgentSettings,
    chat::{
        facts::{ChatContext, ChatFacts, ChatNow},
        host::{
            MOST_CALLS, MOST_OUTPUT, MOST_TARGET,
            command::is_command,
            cut::{ends_of, start_of},
            json::{list, number, text, words},
            mention::with_attached_pictures,
            state::{Chat, Doing},
        },
        items::{ChatBody, ChatGiven, ChatNote, TurnEnd},
        steps::ToolState,
    },
    text::Text,
};

use asks::{Ways, mode};
use settings::{setting, setting_value};

const REFUSED_WITH_WORDS: &str = "The user doesn't want to proceed with this tool use. The tool \
    use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To \
    tell you how to proceed, the user said:\n";
const MOST_ROWS: usize = 4096;
const NO_CONTENT: &str = "(no content)";
const RENAME: &str = "/rename ";
const PROMPT_RECEIPT_LIMIT: Duration = Duration::from_mins(1);
const STOPPED: [&str; 2] = [
    "the prompt was removed from the queue before it ran",
    "the session was stopped and nobody has sent input since",
];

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
    handed: VecDeque<Handed>,
    sent: u64,
    changing: Option<HashMap<String, String>>,
    /// Claude left the conversation that the chat shows, and the next one is not here yet.
    switches: bool,
    conversation: String,
    model: Option<String>,
    /// The effort that a command has set. Claude does not say which one it started with.
    effort: Option<String>,
    ways: Ways,
}

#[derive(Default)]
struct Helper {
    call: Option<String>,
    task: String,
    working: bool,
}

struct Writing {
    block: u64,
    item: String,
    thought: bool,
}

struct Turn {
    stopped: bool,
}

/// A message that Claude has.
struct Handed {
    n: u64,
    queued: String,
    text: String,
    receipt: Receipt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Receipt {
    /// A command runs, and nothing else goes out.
    Command,
    /// A command shows something in the terminal until somebody closes it. The next command waits.
    View,
    /// A command offers a choice in the terminal. Whatever comes next ends it.
    Choice,
    Prompt,
    Accepted(Instant),
    Unconfirmed,
}

impl Receipt {
    const fn is_command(self) -> bool {
        matches!(self, Self::Command | Self::View | Self::Choice)
    }
}

#[derive(Default)]
struct Rows {
    seen: HashSet<String>,
    order: VecDeque<String>,
}

impl Rows {
    fn is_new(&mut self, uuid: &str) -> bool {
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
    pub(super) const NAME: &'static str = "claude";

    fn item_of(&self, call: &str) -> Option<&String> {
        self.calls.get(call).filter(|item| !item.is_empty())
    }

    fn helper(&mut self, id: &str) -> &mut Helper {
        if self.helpers.len() >= MOST_CALLS {
            let shown = |call: &String| self.calls.knows(call);
            self.helpers
                .retain(|_, helper| helper.working || helper.call.as_ref().is_some_and(shown));
        }
        self.helpers.entry(id.to_owned()).or_default()
    }

    fn saw_mode(&mut self, chat: &mut Chat, event: &Value) {
        let name = text(event, "mode");
        self.ways.saw(name, text(event, "from"));
        chat.change_facts(|facts| facts.mode = mode(name).or(facts.mode));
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
            facts.agent = Some(Self::NAME.to_owned());
            facts.draft_key = crate::chat::facts::draft_key(Self::NAME, Some(conversation));
            facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
        });
        if let Some(usage) = event.get("usage") {
            measure(chat, usage);
        }
        self.changing = (event["settings"] == true).then(HashMap::new);
        self.publish_commands(chat, event);
    }

    fn switched(&mut self, chat: &mut Chat, event: &Value) {
        if let Some(model) = words(event, "model") {
            self.model = Some(model.clone());
            chat.change_facts(|facts| facts.model = Some(model));
        }
    }

    /// Another conversation starts in the same program.
    fn renew(&mut self, chat: &mut Chat) {
        *self = Self {
            handed: std::mem::take(&mut self.handed),
            sent: self.sent,
            conversation: std::mem::take(&mut self.conversation),
            effort: self.effort.take(),
            ways: self.ways.clone(),
            ..Self::default()
        };
        chat.reset();
    }

    fn end_turn(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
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

    fn end(&mut self, chat: &mut Chat, reason: &str) {
        if matches!(reason, "clear" | "resume") {
            self.switches = true;
            return;
        }
        // A clean exit gives back prompts still waiting in Claude, not ones it accepted.
        for handed in &self.handed {
            if handed.receipt == Receipt::Prompt {
                chat.queue.take_back(&handed.queued);
            }
        }
        self.lost(chat);
    }
}

impl Agent for Claude {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs(&self, _facts: &ChatFacts) -> AgentSettings {
        AgentSettings {
            model: self.model.clone(),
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
            "mode" => {
                self.saw_mode(chat, event);
                if let Some(background) = event["background"].as_u64() {
                    chat.change_facts(|facts| {
                        facts.background = u32::try_from(background).unwrap_or(u32::MAX);
                    });
                }
            }
            "measure" => measure(chat, event),
            "model" => self.switched(chat, event),
            "effort" => {
                self.effort = words(event, "effort");
                chat.change_facts(|facts| facts.effort.clone_from(&self.effort));
            }
            "cwd" => chat.change_facts(|facts| {
                facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
            }),
            "compact" => {
                self.compacting = text(event, "phase") == "start";
                let compact = self.handed.iter().position(|handed| {
                    handed.receipt.is_command()
                        && handed.text.split_whitespace().next() == Some("/compact")
                });
                if self.compacting
                    && let Some(handed) = compact.and_then(|index| self.handed.remove(index))
                {
                    self.ran_command(chat, handed, at);
                }
                if !self.compacting {
                    chat.push(at, ChatNote::Compacted);
                }
            }
            "failure" => {
                let error = start_of(text(event, "error"), MOST_TARGET).to_owned();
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
        chat.linked = true;
    }

    fn relinked(&mut self) {
        self.handed.clear();
    }

    fn does(&self) -> Doing {
        if self.switches {
            Doing::Rests
        } else if self.compacting {
            Doing::Works(Some(ChatNow::Compacting))
        } else if self.turn.is_some() {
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
        let mut commands = Vec::new();
        let any = |receipt: fn(Receipt) -> bool| {
            let mut handed = self.handed.iter();
            handed.any(|handed| receipt(handed.receipt))
        };
        let runs = any(|receipt| receipt == Receipt::Command);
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

    /// Claude says when a view closes, but not when a choice does, so that command goes at once.
    fn closes(&mut self, chat: &mut Chat, queued: &str) -> bool {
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

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        let stops = !chat.refuse_asks() && self.turn.is_some();
        stops.then(|| json!({"do": "stop"}))
    }
}

/// What the line that started Claude gives for this option.
fn started_with<'a>(hello: &'a Value, option: &str) -> Option<&'a str> {
    let mut arguments = list(hello, "arguments").filter_map(Value::as_str);
    while let Some(argument) = arguments.next() {
        if argument == option {
            return arguments.next();
        }
        let value = argument.strip_prefix(option);
        if let Some(value) = value.and_then(|value| value.strip_prefix('=')) {
            return Some(value);
        }
    }
    None
}

fn measure(chat: &mut Chat, usage: &Value) {
    chat.change_facts(|facts| {
        if let Some(window) = usage.pointer("/context/window").and_then(Value::as_u64) {
            facts.context = Some(ChatContext::of(
                usage
                    .pointer("/context/tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                window,
            ));
        }
        let limits = usage.get("limits").or_else(|| usage.get("rateLimits"));
        if let Some(limits) =
            limits.filter(|limits| limits.as_array().is_some_and(|l| !l.is_empty()))
        {
            facts.limits = crate::agents::claude_limits(limits);
        }
        facts.cost = usage
            .pointer("/cost/usd")
            .and_then(Value::as_f64)
            .filter(|cost| cost.is_finite() && *cost >= 0.0)
            .or(facts.cost);
    });
}

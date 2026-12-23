mod asks;
mod messages;
mod rows;
mod settings;
mod steps;
mod tools;

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Value, json};
use tokio::time::{Duration, Instant};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatBody, ChatContext, ChatControl, ChatFacts, ChatGiven,
    ChatMode, ChatNote, ChatNow, ChatPicture, ChatQuestion, ChatSetting, ChatSettingKind, ChatTool,
    MOST_CALLS, MOST_CHOICES, MOST_DIALOGUE, MOST_OUTPUT, MOST_QUESTIONS, MOST_QUEUED, MOST_TARGET,
    MOST_TEXT, PlanChoice, ToolDetail, ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, answer, answers_all, failed_note, list, mcp, mcp_text, number, offered, parts,
        person, pictured, question, reasoning, said_in, sources, text, words,
    },
    asks::{Ask, Fields, Filled, Reply},
    cut::{ends_of, joined, start_of},
    diff,
    items::Items,
    mention::with_pictures,
    pictures,
    places::Places,
    state::{Chat, Doing},
};
use crate::text::without_escapes;
use asks::{Ways, mode};
use settings::{setting, setting_value};
use tools::{described, fail, finish, is_hidden, kind};

pub(crate) const MODULE: &str = include_str!("../../../links/claude.js");
pub(super) const VERSION: u64 = 1;
const REFUSED_WITH_WORDS: &str = "The user doesn't want to proceed with this tool use. The tool \
    use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To \
    tell you how to proceed, the user said:\n";
const MOST_ROWS: usize = 4096;
const NO_CONTENT: &str = "(no content)";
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
    handed: VecDeque<Handed>,
    picker: Option<u64>,
    ran: Option<String>,
    changes: VecDeque<String>,
    sent: u64,
    changing: Option<HashMap<String, String>>,
    awaiting_session: Option<&'static str>,
    conversation: String,
    model: Option<String>,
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
    Command,
    Prompt,
    Accepted(Instant),
    Unconfirmed,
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
        let switching = self.awaiting_session.take();
        if other || event["rewound"] == true {
            let mut sent = chat.queue.active().iter();
            let done = sent.find(|message| {
                message.out
                    && message.is_command()
                    && !conversation.is_empty()
                    && message.said.split_whitespace().next() == switching
            });
            if let Some(done) = done.map(|message| message.shown.id.clone()) {
                chat.queue.remove(&done);
            }
            self.handed.clear();
            chat.return_messages();
            self.renew(chat);
        }
        conversation.clone_into(&mut self.conversation);
        chat.linked = true;
        self.ways.greeted(event);
        self.saw_mode(chat, event);
        self.switched(chat, event);
        chat.change_facts(|facts| {
            facts.agent = Some(Self::NAME.to_owned());
            facts.draft_key = super::draft_key(Self::NAME, Some(conversation));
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
        let switches = match reason {
            "clear" => "/clear",
            "resume" => "/resume",
            _ => {
                // A clean exit gives back prompts still waiting in Claude, not ones it accepted.
                for handed in &self.handed {
                    if handed.receipt == Receipt::Prompt {
                        chat.queue.take_back(&handed.queued);
                    }
                }
                return self.lost(chat);
            }
        };
        self.renew(chat);
        self.awaiting_session = Some(switches);
    }
}

impl Agent for Claude {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, _facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        self.model.as_deref().map(|model| (model, None))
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
            "turnEnd" => self.end_helper(chat, helper, text(event, "reason")),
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
            "cwd" => chat.change_facts(|facts| {
                facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
            }),
            "compact" => {
                self.compacting = text(event, "phase") == "start";
                let compact = self.handed.iter().position(|handed| {
                    handed.receipt == Receipt::Command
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
            let message = handed.receipt != Receipt::Command;
            handed.receipt = Receipt::Unconfirmed;
            message
        });
        self.turn = None;
        self.now = None;
        self.compacting = false;
        self.picker = None;
        self.changes.clear();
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
        if self.awaiting_session.is_some() {
            Doing::Away
        } else if self.compacting {
            Doing::Works(Some(ChatNow::Compacting))
        } else if self.turn.is_some() {
            Doing::Works(self.now.clone())
        } else {
            Doing::Rests
        }
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let mut commands = Vec::new();
        if self.awaiting_session.is_some() || self.compacting || !chat.asks.is_empty() {
            return commands;
        }
        let waits = |handed: &Handed| {
            handed.receipt != Receipt::Unconfirmed && Some(handed.n) != self.picker
        };
        let starts = self.turn.is_none() && !self.handed.iter().any(waits);
        while let Some(next) = chat.queue.next() {
            let command = next.is_command();
            if command && (!starts || !commands.is_empty()) {
                break;
            }
            let queued = next.shown.id.clone();
            let text = if command {
                next.said.clone()
            } else {
                with_pictures(&next.said, &next.pictured)
            };
            self.sent += 1;
            let mut prompt = json!({"do": "prompt", "n": self.sent, "text": text});
            if next.literal || (!command && text.trim_start().starts_with('/')) {
                prompt["literal"] = true.into();
            }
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

    fn change(&mut self, line: &str) -> Vec<Value> {
        self.sent += 1;
        self.changes.push_back(line.to_owned());
        if self.changes.len() > MOST_QUEUED {
            self.changes.pop_front();
        }
        vec![json!({"do": "change", "n": self.sent, "text": line})]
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

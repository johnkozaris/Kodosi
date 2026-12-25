//! The chat of Copilot.

mod asks;
mod messages;
mod steps;
mod tools;

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use super::{
    agent::{
        Agent, Route, answer, failed_note, is_command, list, native_command, number, offered,
        person, plan_command, reasoning, sources, tasks, text, words, writing,
    },
    items::Items,
    state::{Chat, Doing},
};
use crate::{
    agents::AgentSettings,
    chat::{
        facts::{ChatCommand, ChatContext, ChatCredits, ChatFacts, ChatMode, ChatNow},
        items::{ChatBody, ChatGiven, ChatNote, ChatPerson, TurnEnd},
        steps::ChatTool,
    },
};

use asks::{helper_call, refusal};

pub(crate) use steps::tool_succeeded;

/// The commands that only the terminal of Copilot has, by its own help of 1.0.130. It does not tell its
/// extensions of them.
const IN_TERMINAL: [&str; 43] = [
    "agent",
    "ahp",
    "app",
    "ask",
    "changelog",
    "collect-debug-logs",
    "config",
    "copy",
    "delegate",
    "diagnose",
    "diff",
    "environments",
    "exit",
    "experimental",
    "feedback",
    "fork",
    "help",
    "ide",
    "instructions",
    "keep-alive",
    "limits",
    "login",
    "logout",
    "lsp",
    "move",
    "pr",
    "refine",
    "restart",
    "resume",
    "rewind",
    "search",
    "settings",
    "statusline",
    "subagents",
    "tasks",
    "terminal-setup",
    "theme",
    "update",
    "user",
    "version",
    "vim",
    "voice",
    "worktree",
];

const MOST_HELPERS: usize = 256;
const MOST_REQUESTS: usize = 8;
const MOST_CHANGES: usize = 16;

#[derive(Default)]
pub(super) struct Copilot {
    session: Option<String>,
    restoring: bool,
    history_at: u64,
    /// Who wrote the messages of a conversation that is shown again.
    senders: HashMap<String, ChatPerson>,
    stopping: bool,
    turn: Option<Turn>,
    compacting: Option<String>,
    items: Items,
    people: Items,
    picture_rows: Items,
    thoughts: Items,
    /// The commands that went on without the agent, by the shell of each.
    shells: HashMap<String, String>,
    helpers: HashMap<String, Helper>,
    /// The requests of forms and plans, each with the call that waits for it.
    requests: VecDeque<(String, String)>,
    handed: Option<Handed>,
    sent: u64,
    now: Option<ChatNow>,
    planning: bool,
    permissions: Option<ChatMode>,
    tier: Option<String>,
    changes: VecDeque<u64>,
}

#[derive(Default)]
struct Turn {
    id: Option<String>,
    searches: HashMap<u64, String>,
    began: u64,
    stopped: bool,
    failed: bool,
    refuses_messages: bool,
}

struct Helper {
    item: String,
    call: String,
    background: bool,
    calls: Vec<(String, ChatTool)>,
}

struct Handed {
    n: u64,
    queued: String,
    text: String,
    into_turn: bool,
    expects_echo: bool,
    uncertain: bool,
}

impl Copilot {
    pub(super) const NAME: &'static str = "copilot";

    fn hello(&mut self, chat: &mut Chat, event: &Value) {
        let session = words(event, "session");
        let same = session.is_some() && session == self.session;
        *self = Self {
            session,
            planning: text(event, "mode") == "plan",
            permissions: permissions(text(event, "permissions")),
            tier: words(event, "contextTier"),
            ..Self::default()
        };
        let facts = ChatFacts {
            agent: Some(Self::NAME.to_owned()),
            draft_key: crate::chat::facts::draft_key(Self::NAME, self.session.as_deref()),
            model: words(event, "model"),
            effort: words(event, "effort"),
            mode: self.mode(),
            folder: words(event, "cwd"),
            context: context(&event["context"]),
            ..ChatFacts::default()
        };
        chat.greeted(same, facts);
        chat.set_commands(["compact", "plan"].map(native_command));
    }

    /// The conversation is shown again from its start.
    fn rewind(&mut self, chat: &mut Chat) {
        let senders = self.people.iter().filter_map(|(id, item)| {
            let Some(ChatBody::Person { by: Some(by), .. }) = chat.body(item) else {
                return None;
            };
            Some((id.clone(), by.clone()))
        });
        *self = Self {
            senders: senders.collect(),
            restoring: true,
            session: self.session.take(),
            planning: self.planning,
            permissions: self.permissions,
            tier: self.tier.take(),
            sent: self.sent,
            ..Self::default()
        };
        chat.linked = true;
        chat.return_messages();
        chat.reset();
        chat.change_facts(|facts| facts.context = None);
    }

    const fn mode(&self) -> Option<ChatMode> {
        if self.planning {
            Some(ChatMode::Plan)
        } else {
            self.permissions
        }
    }

    fn history(&mut self, chat: &mut Chat, event: &Value) {
        for earlier in list(event, "events") {
            if matches!(
                text(earlier, "type"),
                "session.model_change"
                    | "session.mode_changed"
                    | "session.permissions_changed"
                    | "session.usage_info"
                    | "session.context_cleared"
            ) {
                continue;
            }
            let at = number(earlier, "at");
            // The journal can omit idle events. A fresh request, also one for a
            // compaction, and a new start of Copilot end the previous turn at its
            // last activity. A steer stays in that turn.
            let fresh = match text(earlier, "type") {
                "user.message" => text(&earlier["data"], "delivery") != "steering",
                "session.compaction_start" => text(&earlier["data"], "trigger") == "manual",
                "session.resume" => true,
                _ => false,
            };
            if fresh && text(earlier, "agent").is_empty() && self.turn.is_some() {
                self.end_turn(chat, self.history_at, false);
            }
            self.history_at = at;
            self.event(chat, earlier, at);
            if let Some(words) = refusal(earlier) {
                chat.push(at, person(words, None));
            }
        }
        if event.get("more").and_then(Value::as_bool) != Some(true) {
            self.restoring = false;
            self.end_turn(chat, self.history_at, false);
        }
    }

    fn event(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let data = &event["data"];
        let helper = text(event, "agent");
        match text(event, "type") {
            "permission.completed" => self.decided(chat, data),
            "elicitation.requested" => {
                self.waits_for(text(data, "requestId"), text(data, "toolCallId"));
            }
            "elicitation.completed" | "exit_plan_mode.completed" => self.settled(chat, data),
            _ if !helper.is_empty() => {
                self.helper_event(chat, helper, event);
                if matches!(
                    text(event, "type"),
                    "subagent.completed" | "subagent.failed" | "tool.execution_complete"
                ) {
                    self.close_finished(chat, None);
                }
            }
            "user.message" => {
                // A history event can be redelivered after the extension hands
                // over to live input. Identical words with a fresh ID are new.
                let id = text(event, "id");
                if self.people.knows(id) {
                    return;
                }
                self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
                self.said_by_person(chat, id, data, at);
            }
            "assistant.turn_start" => {
                let turn = self.turn.get_or_insert_with(|| Turn {
                    began: at,
                    ..Turn::default()
                });
                let id = words(data, "turnId");
                if id != turn.id {
                    turn.id = id;
                    self.end_searches(chat);
                }
                if self.now == Some(ChatNow::Retrying) {
                    self.now = None;
                }
            }
            "assistant.turn_end" if self.current(data) => {
                self.end_searches(chat);
                if let Some(turn) = &mut self.turn {
                    turn.id = None;
                }
            }
            "assistant.server_tool_progress" => self.search(chat, data, at),
            "assistant.service_tier_wait" if self.current(data) => self.retrying(chat, data),
            "session.compaction_start" if text(data, "trigger") != "threshold" => {
                if self.turn.is_some() || text(data, "trigger") == "manual" {
                    self.compacting = Some(words(data, "compactionAttemptId").unwrap_or_default());
                }
            }
            "session.compaction_complete" if text(data, "trigger") != "threshold" => {
                self.compacted(chat, data, at);
            }
            "assistant.message_start" if !self.items.knows(text(data, "messageId")) => {
                self.now = Some(ChatNow::Writing);
            }
            "assistant.reasoning_delta" => self.thought(chat, data, at, false),
            "assistant.reasoning" => self.thought(chat, data, at, true),
            "assistant.message_delta" => {
                let (id, more) = (text(data, "messageId"), text(data, "deltaContent"));
                if !more.is_empty() && self.items.grow(chat, id, at, more, answer) {
                    self.now = Some(ChatNow::Writing);
                }
            }
            "assistant.message" => self.message(chat, data, at),
            "tool.execution_start" => self.tool(chat, data, at),
            "tool.shell_output" => {
                if let Some(item) = self.items.get(text(data, "toolCallId")) {
                    chat.grow(item, text(data, "text"));
                }
            }
            "tool.execution_progress" => {
                if let Some(item) = self.items.get(text(data, "toolCallId")) {
                    chat.mcp_progress(item, text(data, "progressMessage"));
                }
            }
            "tool.execution_complete" => self.complete(chat, data, at),
            "system.notification" => self.shell_ended(chat, &data["kind"]),
            "session.usage_info" => {
                chat.change_facts(|facts| facts.context = context(data));
            }
            "session.context_cleared" => chat.change_facts(|facts| facts.context = None),
            "session.context_changed" => {
                if let Some(folder) = words(data, "cwd") {
                    chat.change_facts(|facts| facts.folder = Some(folder));
                }
            }
            "session.model_change" => self.model_changed(chat, data),
            "session.mode_changed" => {
                self.planning = text(data, "newMode") == "plan";
                chat.change_facts(|facts| facts.mode = self.mode());
            }
            "session.permissions_changed" => {
                if let Some(changed) = permissions(text(data, "mode")) {
                    self.permissions = Some(changed);
                    chat.change_facts(|facts| facts.mode = self.mode());
                }
            }
            "abort" => {
                self.compacting = None;
                if let Some(turn) = &mut self.turn {
                    turn.stopped = true;
                }
            }
            "session.error" => {
                self.compacting = None;
                if let Some(turn) = &mut self.turn {
                    turn.failed = true;
                }
                chat.push(
                    at,
                    failed_note(text(data, "errorType"), text(data, "message")),
                );
            }
            idle @ ("assistant.idle" | "session.idle") => {
                if let Some(turn) = &mut self.turn {
                    turn.stopped |= data["aborted"] == true;
                }
                self.end_turn(chat, at, idle == "assistant.idle");
            }
            _ => {}
        }
    }

    fn compacted(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        if self.compacting.as_deref() == Some(text(data, "compactionAttemptId")) {
            self.compacting = None;
            if text(data, "trigger") == "manual" {
                let note = if data["success"] == true {
                    ChatNote::Compacted.into()
                } else {
                    failed_note(text(data, "error"), "/compact")
                };
                chat.push(at, note);
            }
        }
    }

    /// Another model or another size of its context starts without the numbers of the last one.
    fn model_changed(&mut self, chat: &mut Chat, data: &Value) {
        let model = words(data, "newModel");
        let switched = model.is_some() && model != chat.facts().model;
        let tier = words(data, "contextTier");
        let resized = (switched || data.get("contextTier").is_some()) && self.tier != tier;
        if resized {
            self.tier = tier;
        }
        chat.change_facts(|facts| {
            if switched || resized {
                facts.context = None;
            }
            facts.model = model.or_else(|| facts.model.take());
            if switched || data.get("reasoningEffort").is_some() {
                facts.effort = words(data, "reasoningEffort");
            }
        });
    }

    fn current(&self, data: &Value) -> bool {
        self.turn.as_ref().and_then(|turn| turn.id.as_deref()) == Some(text(data, "turnId"))
    }

    fn retrying(&mut self, chat: &mut Chat, data: &Value) {
        self.end_searches(chat);
        for id in list(data, "discardedMessageIds").filter_map(Value::as_str) {
            self.items.retract(chat, id);
        }
        for id in list(data, "discardedReasoningIds").filter_map(Value::as_str) {
            self.thoughts.retract(chat, id);
        }
        self.now = Some(ChatNow::Retrying);
    }

    fn message(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let id = text(data, "messageId");
        let said = text(data, "content");
        let empty = said.trim().is_empty();
        if let Some(item) = self.items.get(id) {
            let Some(ChatBody::Text { text, .. }) = chat.body(item) else {
                return;
            };
            if !empty {
                chat.put(item, answer(said, false));
            } else if text.trim().is_empty() {
                chat.remove(item);
            } else {
                chat.finish_text(item);
            }
        } else if empty {
            self.items.retract(chat, id);
        } else {
            self.items.show(chat, id, at, answer(said, false));
        }
        if let Some(item) = self.items.get(id) {
            chat.set_sources(item, at, sources(list(data, "sources")));
        }
        if matches!(self.now, Some(ChatNow::Writing | ChatNow::Retrying)) {
            self.now = writing(chat).then_some(ChatNow::Writing);
        }
    }

    fn thought(&mut self, chat: &mut Chat, data: &Value, at: u64, done: bool) {
        let id = text(data, "reasoningId");
        if done {
            let whole = text(data, "content");
            self.thoughts.finish(chat, id, at, whole, reasoning);
            self.now.take_if(|now| *now == ChatNow::Thinking);
            return;
        }
        let more = text(data, "deltaContent");
        if !more.is_empty() && self.thoughts.grow(chat, id, at, more, reasoning) {
            self.now = Some(ChatNow::Thinking);
        }
    }

    fn end_turn(&mut self, chat: &mut Chat, at: u64, assistant_idle: bool) {
        self.now = None;
        self.compacting = None;
        let Some(turn) = self.turn.take() else {
            chat.finish_open(false, |_, tool| !assistant_idle && tool.in_background());
            return;
        };
        self.helpers
            .retain(|_, helper| helper.background && !turn.stopped && !turn.failed);
        chat.finish_open(
            assistant_idle && !turn.stopped && !turn.failed,
            |id, tool| {
                (!assistant_idle || !tool.in_background())
                    && !self.helpers.values().any(|helper| helper.item == id)
            },
        );
        if (turn.stopped || turn.failed)
            && let Some(handed) = &mut self.handed
        {
            handed.uncertain = true;
        }
        if !self.stopping {
            self.retire_handed(chat);
        }
        let end = if turn.stopped {
            TurnEnd::Stopped
        } else if turn.failed {
            TurnEnd::Failed
        } else {
            TurnEnd::Done
        };
        let ms = at.saturating_sub(turn.began);
        chat.push(at, ChatBody::Turn { end, ms });
        self.requests.clear();
        chat.close_asks(|ask| helper_call(&self.helpers, &ask.call).is_none());
    }
}

impl Agent for Copilot {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs(&self, facts: &ChatFacts) -> AgentSettings {
        AgentSettings {
            model: facts.model.clone(),
            effort: facts.effort.clone(),
            context: self.tier.clone(),
            ..AgentSettings::default()
        }
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        match text(event, "k") {
            "hello" => self.hello(chat, event),
            "rewind" => self.rewind(chat),
            "history" => self.history(chat, event),
            "event" => {
                let at = event["at"].as_u64().unwrap_or(at);
                self.event(chat, event, at)
            }
            "picture" => self.picture(chat, event),
            "ask" if event.get("form").is_some() => self.form(chat, event),
            "ask" if event.get("plan").is_some() => self.plan(chat, event),
            "ask" => self.ask(chat, event),
            "tasks" => chat.tasks = tasks(list(event, "rows"), "title"),
            "commands" => {
                let offered = list(event, "commands").filter_map(offered);
                let own = ["compact", "plan", "clear", "new"].map(native_command);
                let in_terminal = IN_TERMINAL.map(|name| ChatCommand {
                    terminal: true,
                    ..native_command(name)
                });
                chat.set_commands(offered.chain(own).chain(in_terminal));
            }
            "did" => self.did(chat, event, at),
            "quota" => {
                let limits = crate::agents::copilot_limits(&event["quota"]);
                chat.change_facts(|facts| facts.limits = limits);
            }
            "credits" => {
                let credits = credits(event);
                chat.change_facts(|facts| facts.credits = credits);
            }
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        self.turn = None;
        self.compacting = None;
        self.now = None;
        self.handed = None;
        self.stopping = false;
        self.helpers.clear();
        self.requests.clear();
        chat.leave();
    }

    fn does(&self) -> Doing {
        if self.compacting.is_some() {
            Doing::Works(Some(ChatNow::Compacting))
        } else if self.turn.is_some() {
            Doing::Works(self.now.clone())
        } else {
            Doing::Rests
        }
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(
            if !literal && is_command(text) && plan_command(text).is_none() {
                Route::Command
            } else {
                Route::Message
            },
        )
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        if self.restoring
            || self.stopping
            || self.compacting.is_some()
            || chat.queue.any_out()
            || !chat.asks.is_empty()
        {
            return Vec::new();
        }
        let Some(next) = chat.queue.next() else {
            return Vec::new();
        };
        let is_command = !next.literal && is_command(&next.said);
        let plan = plan_command(&next.said).filter(|_| is_command);
        if let Some(turn) = &self.turn
            && (turn.stopped || turn.refuses_messages || is_command)
        {
            return Vec::new();
        }
        self.sent += 1;
        let text = plan.unwrap_or(&next.said);
        let runs = is_command && plan.is_none();
        let mut command = if runs {
            json!({"do": "command", "n": self.sent, "text": text.trim()})
        } else {
            json!({"do": "prompt", "n": self.sent, "text": text})
        };
        if !runs && !next.pictured.is_empty() {
            command["pictures"] = json!(next.pictured);
        }
        if plan.is_some() {
            command["mode"] = "plan".into();
        }
        let into_turn = self.turn.is_some();
        if into_turn {
            command["steer"] = true.into();
        }
        let handed = Handed {
            n: self.sent,
            queued: next.shown.id.clone(),
            text: text.to_owned(),
            into_turn,
            // A native command can complete without producing a user.message event.
            expects_echo: !runs && (!text.is_empty() || !next.pictured.is_empty()),
            uncertain: false,
        };
        chat.queue.goes_out(&handed.queued);
        if !into_turn && handed.expects_echo {
            chat.give(&handed.queued, ChatGiven::Turn);
        }
        self.handed = Some(handed);
        vec![command]
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        let works = self.turn.is_some() || self.compacting.is_some();
        if chat.refuse_asks() || self.stopping || !works {
            return None;
        }
        self.stopping = true;
        if let Some(turn) = &mut self.turn {
            turn.stopped = true;
        }
        let back = self.handed.iter().filter(|handed| handed.into_turn);
        let back = back.map(|handed| handed.n).collect::<Vec<_>>();
        Some(json!({"do": "stop", "back": back}))
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        let mut words = line.split_whitespace();
        let runs = match words.next() {
            Some("/rename") => true,
            Some("/model") => words.any(|word| word.starts_with("--")),
            _ => false,
        };
        if self.restoring || !runs {
            return Vec::new();
        }
        self.sent += 1;
        self.changes.push_back(self.sent);
        if self.changes.len() > MOST_CHANGES {
            self.changes.pop_front();
        }
        vec![json!({"do": "change", "n": self.sent, "text": line})]
    }
}

fn credits(event: &Value) -> Option<ChatCredits> {
    let amount = |key: &str| {
        event
            .get(key)
            .and_then(Value::as_f64)
            .filter(|amount| amount.is_finite() && *amount >= 0.0)
    };
    Some(ChatCredits::of(
        amount("used")?,
        amount("limit").filter(|limit| *limit > 0.0),
    ))
}

fn permissions(mode: &str) -> Option<ChatMode> {
    Some(match mode {
        "manual" => ChatMode::Ask,
        "assisted" => ChatMode::Auto,
        "allow-all" => ChatMode::Unrestricted,
        _ => return None,
    })
}

fn context(usage: &Value) -> Option<ChatContext> {
    Some(ChatContext::of(
        usage.get("currentTokens")?.as_u64()?,
        usage
            .get("tokenLimit")?
            .as_u64()
            .filter(|limit| *limit > 0)?,
    ))
}

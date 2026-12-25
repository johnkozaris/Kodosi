//! The chat of Copilot.

mod asks;
mod facts;
mod messages;
mod steps;
mod tools;
mod turn;

use std::collections::{HashMap, VecDeque};

use serde_json::Value;

use super::{
    agent::{
        Agent, Route, is_command, list, native_command, number, person, plan_command, tasks, text,
        words,
    },
    items::Items,
    state::{Chat, Doing},
};
use crate::{
    agents::AgentSettings,
    chat::{
        facts::{ChatFacts, ChatMode, ChatNow},
        items::{ChatBody, ChatPerson},
        steps::ChatTool,
    },
};

use asks::refusal;
use facts::OF_THE_PRESENT;
use messages::Handed;
use turn::Turn;

pub(crate) use steps::tool_succeeded;

const MOST_HELPERS: usize = 256;
const MOST_REQUESTS: usize = 8;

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

struct Helper {
    item: String,
    call: String,
    background: bool,
    calls: Vec<(String, ChatTool)>,
}

impl Copilot {
    pub(super) const NAME: &'static str = "copilot";

    fn hello(&mut self, chat: &mut Chat, event: &Value) {
        let session = words(event, "session");
        let same = session.is_some() && session == self.session;
        *self = Self {
            session,
            planning: text(event, "mode") == "plan",
            permissions: facts::permissions(text(event, "permissions")),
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
            context: facts::context(&event["context"]),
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

    fn history(&mut self, chat: &mut Chat, event: &Value) {
        for earlier in list(event, "events") {
            if OF_THE_PRESENT.contains(&text(earlier, "type")) {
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
            _ if !helper.is_empty() => self.helper_event(chat, helper, event),
            "user.message" => self.said_by_person(chat, text(event, "id"), data, at),
            "assistant.turn_start" => self.round_starts(chat, data, at),
            "assistant.turn_end" => self.round_ends(chat, data),
            "assistant.service_tier_wait" => self.retrying(chat, data),
            "assistant.server_tool_progress" => self.search(chat, data, at),
            "assistant.reasoning_delta" => self.thought(chat, data, at, false),
            "assistant.reasoning" => self.thought(chat, data, at, true),
            "assistant.message_start" => self.message_begins(data),
            "assistant.message_delta" => self.message_grows(chat, data, at),
            "assistant.message" => self.message(chat, data, at),
            "tool.execution_start" => self.tool(chat, data, at),
            "tool.shell_output" => self.printed_more(chat, data),
            "tool.execution_progress" => self.progressed(chat, data),
            "tool.execution_complete" => self.complete(chat, data, at),
            "system.notification" => self.shell_ended(chat, &data["kind"]),
            "session.compaction_start" => self.compacts(data),
            "session.compaction_complete" => self.compacted(chat, data, at),
            "session.error" => self.failed(chat, data, at),
            "abort" => self.aborted(),
            "assistant.idle" => self.rests(chat, data, at, false),
            "session.idle" => self.rests(chat, data, at, true),
            fact => self.fact(chat, fact, data),
        }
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
            "commands" => chat.set_commands(facts::commands(event)),
            "did" => self.did(chat, event, at),
            "quota" => {
                let limits = crate::agents::copilot_limits(&event["quota"]);
                chat.change_facts(|facts| facts.limits = limits);
            }
            "credits" => {
                let credits = facts::credits(event);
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
        self.hand_over(chat).into_iter().collect()
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        self.stop_turn(chat)
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        self.change_to(line).into_iter().collect()
    }
}

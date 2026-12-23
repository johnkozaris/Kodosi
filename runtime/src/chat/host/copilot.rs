mod tools;

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatBody, ChatCommand, ChatContext, ChatControl, ChatCredits,
    ChatFacts, ChatGiven, ChatMode, ChatNote, ChatNow, ChatPerson, ChatStep, ChatTask, ChatTool,
    MOST_OUTPUT, MOST_STEPS, MOST_TARGET, MOST_TEXT, PlanChoice, TaskState, ToolDetail, ToolKind,
    ToolState, TurnEnd,
    agent::{
        Agent, Places, Route, answer, failed_note, is_command, list, mcp, mcp_text, native_command,
        number, pictured, plan_command, reasoning, remember, retract, sources, text, words,
        writing,
    },
    asks::{Ask, Reply},
    diff,
    form::Form,
    pictures,
    state::{Chat, Doing, ends_of, start_of},
};
use tools::{DRAWS, change, described, is_picture, saved_pictures};

pub(crate) const HISTORY: &str = include_str!("../../../links/copilot-history.mjs");
pub(crate) const EXTENSION: &str = include_str!("../../../links/copilot.mjs");
const MOST_HELPERS: usize = 256;
const MOST_SAID: usize = 400;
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
    items: HashMap<String, String>,
    people: HashMap<String, String>,
    picture_rows: HashMap<String, String>,
    thoughts: HashMap<String, String>,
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
        chat.queue.lose();
        if session.is_none() || session != self.session {
            chat.return_messages();
        }
        chat.reset();
        chat.linked = true;
        *self = Self {
            session,
            planning: text(event, "mode") == "plan",
            permissions: permissions(text(event, "permissions")),
            tier: words(event, "contextTier"),
            ..Self::default()
        };
        chat.change_facts(|facts| {
            *facts = ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                draft_key: self
                    .session
                    .as_deref()
                    .and_then(|id| super::draft_key(Self::NAME, id)),
                model: words(event, "model"),
                effort: words(event, "effort"),
                mode: self.mode(),
                folder: words(event, "cwd"),
                context: context(&event["context"]),
                ..ChatFacts::default()
            };
        });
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
            // The journal can omit idle events. A fresh request ends the
            // previous turn at its last activity. A steer stays in that turn.
            if text(earlier, "type") == "user.message"
                && text(&earlier["data"], "delivery") != "steering"
                && text(earlier, "agent").is_empty()
                && self.turn.is_some()
            {
                self.end_turn(chat, self.history_at, false);
            }
            self.history_at = at;
            self.event(chat, earlier, at);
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
                if self.people.contains_key(id) {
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
            "assistant.message_start" if !self.items.contains_key(text(data, "messageId")) => {
                self.now = Some(ChatNow::Writing);
            }
            "assistant.reasoning_delta" => self.thought(chat, data, at, false),
            "assistant.reasoning" => self.thought(chat, data, at, true),
            "assistant.message_delta" => {
                let id = text(data, "messageId");
                let more = text(data, "deltaContent");
                match self.items.get(id) {
                    Some(item)
                        if matches!(chat.body(item), Some(ChatBody::Text { live: true, .. })) =>
                    {
                        chat.grow(item, more)
                    }
                    Some(_) => return,
                    None if !id.is_empty() && !more.is_empty() => {
                        let item = chat.push(at, answer(more, true));
                        remember(&mut self.items, chat, id, item);
                    }
                    None => {}
                }
                self.now = Some(ChatNow::Writing);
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
            "session.usage_info" => {
                chat.change_facts(|facts| facts.context = context(data));
            }
            "session.context_cleared" => chat.change_facts(|facts| facts.context = None),
            "session.context_changed" => {
                if let Some(folder) = words(data, "cwd") {
                    chat.change_facts(|facts| facts.folder = Some(folder));
                }
            }
            "session.model_change" => {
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

    fn current(&self, data: &Value) -> bool {
        self.turn.as_ref().and_then(|turn| turn.id.as_deref()) == Some(text(data, "turnId"))
    }

    fn search(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let (Some(turn), Some(index)) = (&mut self.turn, data["outputIndex"].as_u64()) else {
            return;
        };
        if turn.id.is_none() || text(data, "kind") != "web_search" {
            return;
        }
        let state = match text(data, "status") {
            "in_progress" | "searching" => ToolState::Running,
            "completed" => ToolState::Done,
            _ => return,
        };
        if let Some(item) = turn.searches.get(&index) {
            if state == ToolState::Done {
                Self::finish_search(chat, &mut self.now, item, state);
            }
            return;
        }
        if turn.searches.len() >= MOST_STEPS {
            return;
        }
        let tool = ChatTool::new("web_search", ToolKind::Web, state);
        let item = chat.push(at, tool);
        if state == ToolState::Running {
            self.now = Some(ChatNow::Tool { item: item.clone() });
        }
        turn.searches.insert(index, item);
    }

    fn finish_search(chat: &mut Chat, now: &mut Option<ChatNow>, item: &str, state: ToolState) {
        if matches!(now, Some(ChatNow::Tool { item: shown }) if shown == item) {
            *now = None;
        }
        if chat.tool(item).is_some_and(|tool| tool.state.is_open()) {
            chat.change_tool(item, |tool| tool.state = state);
        }
    }

    fn end_searches(&mut self, chat: &mut Chat) {
        if let Some(turn) = &mut self.turn {
            for (_, item) in turn.searches.drain() {
                Self::finish_search(chat, &mut self.now, &item, ToolState::Stopped);
            }
        }
    }

    fn retrying(&mut self, chat: &mut Chat, data: &Value) {
        self.end_searches(chat);
        for id in list(data, "discardedMessageIds").filter_map(Value::as_str) {
            retract(&mut self.items, chat, id);
        }
        for id in list(data, "discardedReasoningIds").filter_map(Value::as_str) {
            retract(&mut self.thoughts, chat, id);
        }
        self.now = Some(ChatNow::Retrying);
    }

    fn helper_event(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        let data = &event["data"];
        let kind = text(event, "type");
        let call = text(data, "toolCallId");
        if kind == "subagent.started" {
            let Some(item) = self.items.get(call) else {
                return;
            };
            if self.helpers.contains_key(id)
                || self.helpers.len() >= MOST_HELPERS
                || !chat
                    .tool(item)
                    .is_some_and(|tool| tool.kind == ToolKind::Agent)
            {
                return;
            }
            self.helpers.insert(
                id.to_owned(),
                Helper {
                    item: item.clone(),
                    call: call.to_owned(),
                    background: text(data, "executionMode") == "background",
                    calls: Vec::new(),
                },
            );
            chat.change_tool(item, |tool| {
                if let Some(ToolDetail::Agent { name, .. }) = &mut tool.detail
                    && let Some(label) =
                        words(data, "agentDisplayName").or_else(|| words(data, "agentName"))
                {
                    *name = label;
                }
            });
            return;
        }
        if kind == "tool.execution_start"
            && self.helpers.values().map(|h| h.calls.len()).sum::<usize>() >= MOST_STEPS
        {
            return;
        }
        let Some(helper) = self.helpers.get_mut(id) else {
            return;
        };
        match kind {
            "tool.execution_start" | "tool.execution_complete" => {
                let started = kind == "tool.execution_start";
                let known = helper.calls.iter().position(|(key, _)| key == call);
                if started {
                    if call.is_empty() || known.is_some() {
                        return;
                    }
                    helper
                        .calls
                        .push((call.to_owned(), described(data, &Places::of(chat))));
                } else if let Some(index) = known {
                    helper.calls.remove(index);
                    if index < helper.calls.len() {
                        return;
                    }
                } else {
                    return;
                }
                chat.change_tool(&helper.item, |tool| {
                    if let Some(ToolDetail::Agent { steps, doing, .. }) = &mut tool.detail {
                        *steps = steps.saturating_add(u32::from(started));
                        *doing = helper.calls.last().map(|(_, next)| ChatStep {
                            kind: next.kind,
                            target: next.target.clone(),
                        });
                    }
                });
            }
            "assistant.message" => {
                let content = text(data, "content");
                if !content.is_empty() {
                    chat.change_tool(&helper.item, |tool| {
                        if let Some(ToolDetail::Agent { said, .. }) = &mut tool.detail {
                            start_of(content, MOST_SAID).clone_into(said);
                        }
                    });
                }
            }
            "subagent.completed" | "subagent.failed" if call.is_empty() || call == helper.call => {
                chat.change_tool(&helper.item, |tool| {
                    if tool.state.is_open() {
                        tool.state = if data["cancelled"] == true {
                            ToolState::Stopped
                        } else if kind == "subagent.failed" {
                            ToolState::Failed
                        } else {
                            ToolState::Done
                        };
                    }
                    if let Some(ToolDetail::Agent { doing, .. }) = &mut tool.detail {
                        *doing = None;
                    }
                });
                self.helpers.remove(id);
            }
            _ => {}
        }
    }

    fn said_by_person(&mut self, chat: &mut Chat, id: &str, data: &Value, at: u64) {
        let said = text(data, "content");
        let pictures = list(data, "attachments")
            .filter(|attached| is_picture(attached))
            .map(|attached| {
                pictures::of(attached)
                    .filter(|got| !got.name.is_empty())
                    .unwrap_or_else(|| pictures::named(text(attached, "path")))
            })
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
        if !id.is_empty() && id.len() <= MOST_TARGET {
            remember(&mut self.people, chat, id, row);
        }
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
            retract(&mut self.items, chat, id);
        } else {
            let item = chat.push(at, answer(said, false));
            remember(&mut self.items, chat, id, item);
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
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        let shown = text(data, if done { "content" } else { "deltaContent" });
        match self.thoughts.get(id) {
            Some(item) if done && shown.is_empty() => chat.finish_text(item),
            Some(item) if done => chat.put(item, reasoning(shown, false)),
            Some(item)
                if matches!(
                    chat.body(item),
                    Some(ChatBody::Reasoning { live: true, .. })
                ) =>
            {
                chat.grow(item, shown)
            }
            None if !shown.is_empty() => {
                let item = chat.push(at, reasoning(shown, !done));
                remember(&mut self.thoughts, chat, id, item);
            }
            _ => return,
        }
        if !done {
            self.now = Some(ChatNow::Thinking);
        } else if self.now == Some(ChatNow::Thinking) {
            self.now = None;
        }
    }

    fn tool(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        if call.is_empty() || self.items.contains_key(call) {
            return;
        }
        let item = chat.push(at, described(data, &Places::of(chat)));
        self.now = Some(ChatNow::Tool { item: item.clone() });
        remember(&mut self.items, chat, call, item);
    }

    fn complete(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        let Some(item) = self.items.get(call).cloned() else {
            return;
        };
        if matches!(&self.now, Some(ChatNow::Tool { item: shown }) if *shown == item) {
            self.now = None;
        }
        let result = &data["result"];
        let shown = Some(text(result, "detailedContent"))
            .filter(|shown| !shown.is_empty())
            .unwrap_or_else(|| text(result, "content"));
        let Some(tool) = chat.tool(&item) else {
            return self.close_finished(chat, Some(call));
        };
        let drew = tool.name == DRAWS && !matches!(tool.detail, Some(ToolDetail::Mcp { .. }));
        let file_step = matches!(tool.kind, ToolKind::Read | ToolKind::Write | ToolKind::Edit);
        let (for_person, looked_at): (Vec<_>, Vec<_>) = list(data, "pictures")
            .map(|got| {
                let picture = pictures::of(got).unwrap_or_default();
                (drew || (!file_step && got["shown"] == true), picture)
            })
            .partition(|(for_person, _)| *for_person);
        let prompt = if drew {
            tool.target.clone()
        } else {
            String::new()
        };
        let elapsed = chat
            .items()
            .iter()
            .rev()
            .find(|shown| shown.id == item)
            .filter(|shown| shown.at != 0)
            .and_then(|shown| at.checked_sub(shown.at));
        let success = tool_succeeded(data);
        if !success {
            self.helpers.retain(|_, helper| helper.item != item);
        }
        chat.change_tool(&item, |tool| {
            if tool.kind == ToolKind::Agent
                && self.helpers.values().any(|helper| helper.item == item)
            {
                return;
            }
            if tool.state.is_open() {
                tool.state = if success {
                    ToolState::Done
                } else {
                    ToolState::Failed
                };
            }
            match &mut tool.detail {
                Some(ToolDetail::Mcp {
                    output, error, ms, ..
                }) => {
                    *output = mcp_text(shown).to_owned();
                    *error = mcp_text(text(&data["error"], "message")).to_owned();
                    *ms = elapsed;
                }
                Some(ToolDetail::Command {
                    output, background, ..
                }) => {
                    *background = false;
                    if output.is_empty() {
                        *output = ends_of(shown, MOST_OUTPUT);
                    }
                }
                None if matches!(tool.kind, ToolKind::Edit | ToolKind::Write) => {
                    tool.detail = change(shown, "");
                }
                _ => {}
            }
            tool.pictures = looked_at.into_iter().map(|(_, picture)| picture).collect();
            if success
                && (file_step || drew && for_person.is_empty())
                && let Some(files) = saved_pictures(data, drew)
            {
                if drew || tool.target.is_empty() {
                    tool.target.clone_from(&files);
                }
                tool.picture_target = files;
                if drew {
                    tool.kind = ToolKind::Write;
                    if !prompt.is_empty() {
                        tool.detail = Some(ToolDetail::Output {
                            text: prompt.clone(),
                        });
                    }
                }
            }
        });
        if !for_person.is_empty() {
            let row = chat.push(
                at,
                ChatBody::Pictures {
                    pictures: for_person.into_iter().map(|(_, picture)| picture).collect(),
                    text: prompt,
                },
            );
            remember(&mut self.picture_rows, chat, call, row);
        }
        self.close_finished(chat, Some(call))
    }

    fn picture(&self, chat: &mut Chat, event: &Value) {
        let Some(picture) = pictures::of(event).filter(|picture| !picture.name.is_empty()) else {
            return;
        };
        for slot in list(event, "slots").take(MOST_STEPS) {
            let call = text(slot, "call");
            if let Some(item) = self.picture_rows.get(call).or_else(|| self.items.get(call))
                && let Some(index) = slot["index"].as_u64().and_then(|n| usize::try_from(n).ok())
            {
                chat.fill_picture(item, index, &picture);
            }
        }
    }

    fn close_finished(&self, chat: &mut Chat, completed: Option<&str>) {
        chat.close_asks(|ask| {
            let of_helper = ask.is_permission() && ask.item.is_none();
            completed == Some(ask.call.as_str())
                || of_helper && helper_call(&self.helpers, &ask.call).is_none()
        });
    }

    fn waiting(&self, chat: &Chat, name: &str) -> Option<(String, String)> {
        let item = chat
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.body {
                ChatBody::Tool { tool }
                    if tool.name == name
                        && tool.state.is_open()
                        && !matches!(tool.detail, Some(ToolDetail::Mcp { .. })) =>
                {
                    Some(&item.id)
                }
                _ => None,
            })?;
        let (call, _) = self.items.iter().find(|(_, shown)| *shown == item)?;
        let asks = chat.asks.iter().any(|ask| ask.call == *call);
        (!asks).then(|| (call.clone(), item.clone()))
    }

    fn ask(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let request = &event["request"];
        let call = text(request, "toolCallId");
        if !chat.asks.has_room(ask) || call.is_empty() {
            return;
        }
        let given = change(text(request, "diff"), text(request, "fileName"));
        let (item, mut tool, helper) = if let Some(item) = self.items.get(call).cloned() {
            let Some(tool) = chat.tool(&item).cloned() else {
                return;
            };
            (Some(item), tool, String::new())
        } else if let Some((helper, pending)) = helper_call(&self.helpers, call) {
            let task = chat
                .tool(&helper.item)
                .map_or_default(|task| task.target.clone());
            (None, pending.clone(), task)
        } else {
            return;
        };
        if given.is_some() {
            tool.detail.clone_from(&given);
        }
        let shell = text(request, "kind") == "shell";
        let offered = shell && request["canOfferSessionApproval"] == true;
        let commands = list(request, "commands")
            .map(|command| text(command, "identifier"))
            .filter(|id| offered && !id.is_empty())
            .collect::<Vec<_>>();
        let always = AskAlways::rule(commands.join(", "), true);
        let mut yes = vec![(
            ChatAnswer::Allow,
            Reply::Hears(json!({"kind": "approve-once"})),
        )];
        if always.is_some() {
            let hears = json!({
                "kind": "approve-for-session",
                "approval": {"kind": "commands", "commandIdentifiers": commands},
            });
            yes.push((ChatAnswer::Always, Reply::Hears(hears)));
        }
        let command = request["fullCommandText"].as_str().filter(|_| shell);
        let Some(body) = AskBody::permission(tool, command, always, helper) else {
            // Copilot handles requests the extension leaves unanswered.
            return;
        };
        if let (Some(item), Some(_)) = (&item, &given) {
            chat.change_tool(item, |tool| tool.detail = given);
        }
        chat.ask(Ask {
            yes,
            no: Some(json!({"kind": "reject"})),
            no_because: Some(|words| json!({"kind": "reject", "feedback": words})),
            stop: Some(json!({"kind": "reject"})),
            ..Ask::new(ask, call, item, body)
        });
    }

    fn form(&self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let Some((questions, form)) = Form::copilot(&event["form"]) else {
            return;
        };
        if !chat.asks.has_room(ask) {
            return;
        }
        let (call, item) = self.waiting(chat, "ask_user").unzip();
        let body = AskBody::Question { questions };
        chat.ask(Ask {
            fields: Some(Box::new(form)),
            no: Some(json!({"action": "decline"})),
            stop: Some(json!({"action": "cancel"})),
            ..Ask::new(ask, &call.unwrap_or_default(), item, body)
        });
    }

    fn waits_for(&mut self, request: &str, call: &str) {
        if request.is_empty() {
            return;
        }
        if self.requests.len() >= MOST_REQUESTS {
            self.requests.pop_front();
        }
        self.requests
            .push_back((request.to_owned(), call.to_owned()));
    }

    fn plan(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let plan = &event["plan"];
        let shown = Some(text(plan, "planContent"))
            .filter(|shown| !shown.trim().is_empty())
            .unwrap_or_else(|| text(plan, "summary"));
        if !chat.asks.has_room(ask) || shown.trim().is_empty() {
            return;
        }
        let recommended = text(plan, "recommendedAction");
        let mut actions = list(plan, "actions")
            .filter_map(Value::as_str)
            .filter_map(|action| Some((plan_choice(action)?, action.to_owned())))
            .collect::<Vec<_>>();
        actions.sort_by_key(|(_, action)| *action != recommended);
        let (call, item) = self.waiting(chat, "exit_plan_mode").unzip();
        let body = AskBody::Plan {
            text: start_of(shown, MOST_TEXT).to_owned(),
            choices: actions.iter().map(|(choice, _)| *choice).collect(),
        };
        let call = call.unwrap_or_default();
        self.waits_for(text(plan, "requestId"), &call);
        let yes = actions.into_iter().map(|(choice, action)| {
            let mut hears = json!({"approved": true, "selectedAction": action});
            if matches!(choice, PlanChoice::Alone | PlanChoice::Helpers) {
                hears["autoApproveEdits"] = true.into();
            }
            (ChatAnswer::Plan { choice }, Reply::Hears(hears))
        });
        chat.ask(Ask {
            yes: yes.collect(),
            no: Some(json!({"approved": false})),
            no_because: Some(|words| json!({"approved": false, "feedback": words})),
            stop: Some(json!({"approved": false})),
            ..Ask::new(ask, &call, item, body)
        });
    }

    fn decided(&self, chat: &mut Chat, data: &Value) {
        let call = text(data, "toolCallId");
        let result = text(&data["result"], "kind");
        let state = if result.starts_with("approved") {
            ToolState::Running
        } else if result == "cancelled" {
            ToolState::Stopped
        } else {
            ToolState::Denied
        };
        if let Some(item) = self.items.get(call) {
            chat.change_tool(item, |tool| {
                if tool.state.is_open() {
                    tool.state = state;
                }
            });
        }
        chat.close_asks(|ask| ask.is_permission() && ask.call == call);
    }

    /// The person answered a form or a plan in the terminal, or there and here.
    fn settled(&mut self, chat: &mut Chat, data: &Value) {
        let request = text(data, "requestId");
        let mut requests = self.requests.iter();
        let Some(at) = requests.position(|(known, _)| known == request) else {
            return;
        };
        let Some((_, call)) = self.requests.remove(at) else {
            return;
        };
        let refused =
            data["approved"] == false || matches!(text(data, "action"), "decline" | "cancel");
        chat.end_ask(
            |ask| !ask.is_permission() && ask.call == call,
            |_| {
                if refused {
                    (ToolState::Denied, None)
                } else {
                    (ToolState::Running, Some(data.clone()))
                }
            },
        );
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
        chat.push(
            at,
            ChatBody::Turn {
                end: if turn.stopped {
                    TurnEnd::Stopped
                } else if turn.failed {
                    TurnEnd::Failed
                } else {
                    TurnEnd::Done
                },
                ms: at.saturating_sub(turn.began),
            },
        );
        self.requests.clear();
        chat.close_asks(|ask| helper_call(&self.helpers, &ask.call).is_none());
    }

    fn retire_handed(&mut self, chat: &mut Chat) {
        if let Some(handed) = self.handed.take() {
            if handed.uncertain {
                chat.queue.unconfirm(&handed.queued);
            } else {
                chat.queue.remove(&handed.queued);
            }
        }
    }

    fn did(&mut self, chat: &mut Chat, event: &Value) {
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
        } else if let Some(at) = self.changes.iter().position(|change| Some(*change) == n) {
            self.changes.remove(at);
        } else {
            self.sent_message(chat, n, error, event);
            return;
        }
        if let Some(error) = error {
            chat.push(crate::identity::now_ms(), failed_note(&error, ""));
        }
    }

    fn sent_message(
        &mut self,
        chat: &mut Chat,
        n: Option<u64>,
        error: Option<String>,
        event: &Value,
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
        } else if !handed.expects_echo {
            chat.queue.remove(&handed.queued);
        } else {
            if handed.into_turn {
                chat.give(&handed.queued, ChatGiven::Step);
            }
            self.handed = Some(handed);
        }
    }
}

impl Agent for Copilot {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        facts
            .model
            .as_deref()
            .map(|model| (model, self.tier.as_deref()))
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
            "tasks" => {
                chat.set_tasks(list(event, "rows").map(|row| ChatTask {
                    text: text(row, "title").to_owned(),
                    state: match text(row, "status") {
                        "done" | "completed" => TaskState::Done,
                        "in_progress" => TaskState::Working,
                        _ => TaskState::Pending,
                    },
                }));
            }
            "commands" => {
                let offered = list(event, "commands").filter_map(|row| {
                    let name = words(row, "name")?;
                    let opens = match name.as_str() {
                        "model" | "effort" => Some(ChatControl::Model),
                        "usage" | "context" => Some(ChatControl::Usage),
                        _ => None,
                    };
                    Some(ChatCommand {
                        name,
                        opens,
                        description: start_of(text(row, "description"), MOST_TARGET).to_owned(),
                        origin: words(row, "origin").unwrap_or_default(),
                        hint: words(row, "hint").unwrap_or_default(),
                        terminal: false,
                    })
                });
                chat.set_commands(offered.chain(["compact", "plan"].map(native_command)));
            }
            "did" => self.did(chat, event),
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

fn helper_call<'a>(
    helpers: &'a HashMap<String, Helper>,
    call: &str,
) -> Option<(&'a Helper, &'a ChatTool)> {
    helpers.values().find_map(|helper| {
        helper
            .calls
            .iter()
            .find(|(key, _)| key == call)
            .map(|(_, tool)| (helper, tool))
    })
}

pub(crate) fn tool_succeeded(data: &Value) -> bool {
    data["success"] == true
        && data["shellExecution"]["exitCode"]
            .as_i64()
            .is_none_or(|code| code == 0)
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

fn plan_choice(action: &str) -> Option<PlanChoice> {
    match action {
        "interactive" => Some(PlanChoice::Go),
        "autopilot" => Some(PlanChoice::Alone),
        "autopilot_fleet" => Some(PlanChoice::Helpers),
        "exit_only" => Some(PlanChoice::Leave),
        _ => None,
    }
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

mod asks;
mod history;
mod threads;
mod tools;
mod workers;

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
};

use serde_json::{Map, Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatBody, ChatChild, ChatContext, ChatControl, ChatFacts,
    ChatGiven, ChatMode, ChatNote, ChatNow, ChatPerson, ChatPicture, ChatTask, ChatTool,
    MOST_OUTPUT, MOST_QUESTIONS, MOST_TARGET, MOST_TEXT, PlanChoice, TaskState, ToolDetail,
    ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Route, Stop, answer, answers_all, ask_name, failed_note, list, mcp,
        mcp_text, native_command, pictured, question, reasoning, refusal_words, remember, retract,
        show_state, slash, sources, stop_open, text, visible_content, words, writing,
    },
    asked::Asked,
    diff, pictures,
    state::{Chat, ends_of, joined, start_of},
};
use asks::answers_for;
use history::{HISTORY, HISTORY_PAGES};
use threads::{MOST_THREADS, Startup};
use tools::{change, command, end, mcp_call, other, pictures_of, plan, show, state_of};
pub(super) use tools::{has_pictures, take_pictures};
use workers::refresh_children;

pub(super) const DELEGATION: &str = "collabAgentToolCall";
const IMPLEMENT: &str = "Implement the plan.";

#[derive(Default)]
pub(super) struct Codex {
    linked: bool,
    thread: Option<String>,
    previous_thread: Option<String>,
    startup: Startup,
    follows: Follows,
    passed: VecDeque<String>,
    observed: u64,
    selected: Option<u64>,
    turn: Option<Turn>,
    last_ended: Option<String>,
    reverted_turns: VecDeque<String>,
    items: HashMap<String, String>,
    reverted_by: HashMap<String, ChatPerson>,
    history_pages: usize,
    summary_part: Option<(String, u64)>,
    children: VecDeque<(String, Child)>,
    asked: Asked<Ask>,
    calls: VecDeque<Value>,
    handed: VecDeque<Handed>,
    pending: Option<PendingCommand>,
    command_tail: Option<String>,
    sent: u64,
    said: Option<(String, Option<ChatPerson>)>,
    implement: bool,
    default_mode: Option<(String, Option<String>)>,
    plan_mode: Option<Value>,
    loading_modes: bool,
    plan: Option<String>,
    stopped: Vec<String>,
    now: Option<ChatNow>,
    held: bool,
}

#[derive(Default)]
struct Child {
    name: String,
    model: String,
    state: Option<ToolState>,
    text: String,
}

impl Child {
    fn update(&mut self, state: ToolState) {
        if state.is_open() && self.state != Some(state) {
            self.text.clear();
        }
        self.state = Some(state);
    }

    fn shown(&self, id: &str) -> Option<ChatChild> {
        Some(ChatChild {
            id: id.to_owned(),
            name: self.name.clone(),
            model: self.model.clone(),
            state: self.state?,
            text: self.text.clone(),
        })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Follows {
    #[default]
    No,
    Asked,
    RetryAfterReply,
    Yes,
}

#[derive(Default)]
struct Turn {
    id: Option<String>,
    root: Option<String>,
    review: bool,
    stopped: bool,
    refuses_messages: bool,
    pause: Option<Pause>,
}

enum Pause {
    Sleep(String),
    Retry,
}

impl Turn {
    fn review_root(&self, id: &str) -> bool {
        self.review && self.root.as_deref() == Some(id)
    }

    fn includes(&self, id: &str) -> bool {
        self.id.as_deref() == Some(id) || self.review_root(id)
    }

    fn interrupt(&mut self, thread: &str) -> Option<Value> {
        self.stopped = true;
        let id = self.id.as_deref()?;
        Some(json!({
            "do": "call",
            "tag": format!("stop:{id}"),
            "m": "turn/interrupt",
            "p": {"threadId": thread, "turnId": id},
        }))
    }

    fn observe_pause(&mut self, method: &str, params: &Value) {
        match method {
            "error" if params["willRetry"] == true => self.pause = Some(Pause::Retry),
            "item/started" if text(&params["item"], "type") == "sleep" => {
                let id = text(&params["item"], "id");
                if !id.is_empty() && id.len() <= MOST_TARGET {
                    self.pause = Some(Pause::Sleep(id.to_owned()));
                }
            }
            "item/completed" => {
                let item = &params["item"];
                if matches!(&self.pause, Some(Pause::Sleep(id)) if id == text(item, "id"))
                    || text(item, "type") == "agentMessage"
                {
                    self.pause = None;
                }
            }
            "item/started"
            | "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/reasoning/summaryTextDelta"
            | "turn/plan/updated" => self.pause = None,
            _ => {}
        }
    }
}

enum Ask {
    Terminal,
    Approval { offer: Option<Value> },
    Question { ids: Vec<String> },
    Plan,
}

struct Handed {
    n: u64,
    queued: Option<String>,
    text: String,
    by: Option<ChatPerson>,
    steering: Option<String>,
}

struct PendingCommand {
    n: u64,
    queued: String,
    method: &'static str,
}

enum Input<'a> {
    Message,
    Plan(&'a str),
    Call(&'static str, Value),
    Terminal,
}

impl<'a> Input<'a> {
    fn parse(line: &'a str, literal: bool) -> Result<Self, crate::text::Text> {
        let Some((name, args)) = slash(line).filter(|_| !literal) else {
            return Ok(Self::Message);
        };
        Ok(match (name, args) {
            ("plan", words) => Self::Plan(words),
            ("compact", "") => Self::Call("thread/compact/start", json!({})),
            ("compact", _) => return Err(text!("Codex /compact takes no arguments.")),
            ("rename", title) if !title.is_empty() && !title.contains(char::is_control) => {
                Self::Call("thread/name/set", json!({"name": title}))
            }
            ("review", words) => {
                let mut args = words.split_whitespace();
                let target = match (args.next(), args.next(), args.next()) {
                    (None | Some("--uncommitted"), None, _) => json!({"type":"uncommittedChanges"}),
                    (Some("--base"), Some(branch), None) => {
                        json!({"type":"baseBranch","branch":branch})
                    }
                    (Some("--commit"), Some(sha), None) => json!({"type":"commit","sha":sha}),
                    _ if words.starts_with('-') => return Ok(Self::Terminal),
                    _ => json!({"type":"custom","instructions":words}),
                };
                Self::Call(
                    "review/start",
                    json!({"delivery":"inline", "target":target}),
                )
            }
            ("goal", "") => Self::Call("thread/goal/get", json!({})),
            ("skills", "") => Self::Call("skills/list", json!({})),
            _ if name.bytes().all(|letter| {
                letter.is_ascii_lowercase()
                    || letter.is_ascii_digit()
                    || matches!(letter, b'-' | b'_')
            }) =>
            {
                Self::Terminal
            }
            _ => Self::Message,
        })
    }
}

impl Codex {
    pub(super) const NAME: &'static str = "codex";

    fn show(&self, chat: &mut Chat) {
        chat.count_background_commands();
        let now = match self.turn.as_ref().and_then(|turn| turn.pause.as_ref()) {
            Some(Pause::Sleep(_)) => Some(ChatNow::Waiting),
            Some(Pause::Retry) => Some(ChatNow::Retrying),
            None => self.now.clone(),
        };
        show_state(chat, self.can_show_chat(), self.turn.is_some(), now);
    }

    fn call(&mut self, tag: &str, method: &str, params: &Value) {
        self.calls
            .push_back(json!({"do": "call", "tag": tag, "m": method, "p": params}));
    }

    fn hello(&mut self, chat: &mut Chat) -> Vec<String> {
        let closed = chat.close_asks(|_| true);
        chat.reset();
        *self = Self {
            linked: true,
            loading_modes: true,
            previous_thread: self.thread.take().or_else(|| self.previous_thread.take()),
            ..Self::default()
        };
        chat.change_facts(|facts| {
            *facts = ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                // Codex usually still has the same thread open. Another one brings its own key.
                draft_key: self
                    .previous_thread
                    .as_deref()
                    .and_then(|id| super::draft_key(Self::NAME, id)),
                ..ChatFacts::default()
            };
        });
        let mut model = native_command("model");
        model.opens = Some(ChatControl::Model);
        let mut review = native_command("review");
        review.hint = "[--uncommitted | --base main | --commit <sha>]".to_owned();
        chat.set_commands([
            native_command("compact"),
            native_command("plan"),
            native_command("rename"),
            review,
            model,
            native_command("goal"),
            native_command("skills"),
        ]);
        self.call("modes", "collaborationMode/list", &json!({}));
        self.call("limits", "account/rateLimits/read", &Value::Null);
        self.call("loaded", "thread/loaded/list", &json!({}));
        closed
    }

    fn reply(&mut self, chat: &mut Chat, event: &Value) {
        let (tag, name) = text(event, "tag")
            .split_once(':')
            .unwrap_or_else(|| (text(event, "tag"), ""));
        let result = event.get("r").filter(|result| !result.is_null());
        match (tag, result) {
            ("limits", Some(result)) => limits(chat, result),
            ("modes", result) => {
                self.loading_modes = false;
                self.plan_mode = result.and_then(|result| {
                    list(result, "data")
                        .find(|mask| text(mask, "mode") == "plan")
                        .cloned()
                });
            }
            ("plan", Some(_)) => {
                let n = name.parse::<u64>().ok();
                if let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n)
                    && let Some(handed) = self.handed.remove(index)
                    && let Some(queued) = &handed.queued
                {
                    chat.unqueue(queued);
                }
            }
            ("loaded", Some(result)) if self.thread.is_none() => {
                let Some(loaded) = result["data"].as_array() else {
                    return;
                };
                let pending = match &self.previous_thread {
                    Some(previous) if loaded.iter().any(|id| id == previous.as_str()) => {
                        vec![previous.clone()]
                    }
                    _ if loaded.len() > 8 || !text(result, "nextCursor").is_empty() => return,
                    _ => loaded
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                };
                for thread in &pending {
                    self.call(
                        &format!("root:{thread}"),
                        "thread/read",
                        &json!({"threadId": thread,"includeTurns":false}),
                    );
                }
                self.startup = Startup {
                    pending,
                    root: None,
                };
            }
            ("root", result) => {
                let thread = result.map(|result| &result["thread"]);
                if let Some(thread) = self.startup.read(name, thread) {
                    self.consider(chat, &thread, 0);
                }
            }
            ("read", Some(result)) => {
                if let Ok(order) = name.parse() {
                    self.consider(chat, &result["thread"], order);
                }
            }
            ("follow", result) if self.thread.as_deref() == Some(name) => match result {
                Some(result) => {
                    self.follows = Follows::Yes;
                    if let Some(thread) = result.get("thread") {
                        describe(chat, thread);
                        if text(&thread["status"], "type") == "active" && self.last_ended.is_none()
                        {
                            self.turn.get_or_insert_default();
                        }
                    }
                    settings(chat, result);
                    self.saw_settings(result);
                    self.request_history(chat, name);
                }
                None => {
                    let retry = self.follows == Follows::RetryAfterReply;
                    self.follows = Follows::No;
                    if retry {
                        self.follow();
                    }
                }
            },
            ("history", result) if chat.destination() == name => {
                if let Some(result) = result {
                    self.history(chat, result);
                    // Full pages keep progress messages that the summary view omits.
                    let cursor = text(result, "nextCursor");
                    if self.history_pages + 1 < HISTORY_PAGES
                        && !chat.dialogue_full()
                        && !cursor.is_empty()
                        && cursor.len() <= MOST_TEXT
                        && list(result, "data").next().is_some()
                        && let Some(thread) = self.thread.clone()
                    {
                        self.history_pages += 1;
                        self.history_page(chat, &thread, Some(cursor));
                        return;
                    }
                }
                self.reverted_by.clear();
            }
            ("prompt" | "plan", None) => self.refused(chat, name, event),
            ("command", _) => self.command_reply(chat, name, event, result),
            ("steer", result) => self.steered(chat, name, result.is_some()),
            ("stop", None) => {
                if let Some(turn) = &mut self.turn
                    && turn.stopped
                    && turn.id.as_deref() == Some(name)
                {
                    turn.stopped = false;
                    let error = words(&event["e"], "message")
                        .unwrap_or_else(|| text!("That did not work.").to_string());
                    chat.push(
                        event["t"].as_u64().unwrap_or_default(),
                        failed_note(&error, ""),
                    );
                }
            }
            ("background", Some(result)) if self.thread.as_deref() == Some(name) => {
                let ended = std::mem::take(&mut self.stopped);
                let Some(thread) = self.thread.clone() else {
                    return;
                };
                for process in list(result, "data")
                    .filter(|process| ended.iter().any(|item| item == text(process, "itemId")))
                    .filter_map(|process| words(process, "processId"))
                {
                    self.call(
                        "end",
                        "thread/backgroundTerminals/terminate",
                        &json!({"threadId": thread, "processId": process}),
                    );
                }
            }
            _ => {}
        }
    }

    fn command_reply(&mut self, chat: &mut Chat, n: &str, event: &Value, result: Option<&Value>) {
        let Some(sent) = self.pending.take_if(|sent| Some(sent.n) == n.parse().ok()) else {
            return;
        };
        let Some(result) = result else {
            let error = words(&event["e"], "message")
                .unwrap_or_else(|| text!("The message did not go out. Send it again.").to_string());
            chat.return_message(&sent.queued, error);
            return;
        };
        if sent.method == "review/start" {
            chat.unqueue(&sent.queued);
            if text(&result["turn"], "status") == "inProgress" {
                self.enter_review(text(&result["turn"], "id"));
            }
            return;
        }
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        chat.read_command(&sent.queued, at);
        self.command_tail = Some(sent.queued);
        let reply = match sent.method {
            "thread/goal/get" => {
                let goal = &result["goal"];
                if goal.is_null() {
                    text!("No goal is set.").to_string()
                } else {
                    format!("{}: {}", text(goal, "status"), text(goal, "objective"))
                }
            }
            "skills/list" => {
                let skills = list(result, "data")
                    .filter(|row| Some(text(row, "cwd")) == chat.facts().folder.as_deref())
                    .flat_map(|row| list(row, "skills"))
                    .filter(|skill| skill["enabled"] == true)
                    .filter_map(|skill| words(skill, "name"))
                    .filter(|name| !name.contains('`') && !name.contains(char::is_control))
                    .take(super::MOST_COMMANDS)
                    .map(|name| format!("`${name}`"))
                    .collect::<Vec<_>>();
                if skills.is_empty() {
                    text!("No skills available.").to_string()
                } else {
                    skills.join("\n")
                }
            }
            _ => return,
        };
        self.command_tail = Some(chat.push(at, answer(&reply, false)));
    }

    fn refused(&mut self, chat: &mut Chat, n: &str, event: &Value) {
        let n = n.parse::<u64>().ok();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        let queued = handed
            .queued
            .or_else(|| chat.queue(handed.text, handed.by, Vec::new()));
        if let Some(queued) = queued {
            let reason = words(&event["e"], "message")
                .unwrap_or_else(|| text!("The message did not go out. Send it again.").to_string());
            if chat.queued_command(&queued) {
                chat.return_message(&queued, reason);
            } else {
                chat.refuse(&queued, Some(reason));
                self.held = true;
            }
        }
    }

    fn steered(&mut self, chat: &mut Chat, n: &str, accepted: bool) {
        let n = n.parse::<u64>().ok();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let Some(expected) = self.handed[index].steering.take() else {
            return;
        };
        let target = self
            .turn
            .as_mut()
            .filter(|turn| turn.id.as_ref() == Some(&expected));
        if accepted && target.is_some() {
            if let Some(queued) = &self.handed[index].queued {
                chat.give(queued, ChatGiven::Step);
            }
            return;
        }
        if let Some(handed) = self.handed.remove(index) {
            if accepted {
                if let Some(queued) = handed.queued {
                    chat.unqueue(&queued);
                }
            } else if let Some(turn) = target {
                turn.refuses_messages = true;
            }
        }
    }

    fn steer(&mut self, chat: &Chat) -> Option<Value> {
        let turn = self
            .turn
            .as_ref()
            .filter(|turn| !turn.stopped && !turn.refuses_messages)?
            .id
            .clone()?;
        let thread = self.thread.clone()?;
        if self.said.is_some() {
            return None;
        }
        let queued = chat
            .queued()
            .iter()
            .find(|queued| !queued.terminal)
            .filter(|queued| queued.literal || !queued.said.trim_start().starts_with(['/', '!']))?;
        self.sent += 1;
        self.handed.push_back(Handed {
            n: self.sent,
            queued: Some(queued.id.clone()),
            text: queued.said.clone(),
            by: queued.by.clone(),
            steering: Some(turn.clone()),
        });
        Some(json!({
            "do": "call",
            "tag": format!("steer:{}", self.sent),
            "m": "turn/steer",
            "p": {
                "threadId": thread,
                "expectedTurnId": turn,
                "input": input(&queued.said, &queued.pictured),
            },
        }))
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) -> Vec<String> {
        let params = event.get("p").unwrap_or(&Value::Null);
        let method = text(event, "m");
        let ours = self.is_ours(params);
        let turn_id = text(params, "turnId");
        let current = self.accepts_turn(turn_id);
        match method {
            "thread/started" => {
                if let Some(thread) = params.get("thread") {
                    self.observed += 1;
                    self.consider(chat, thread, self.observed);
                }
            }
            "account/rateLimits/updated" => limits(chat, params),
            "thread/status/changed" if !ours => {
                if text(&params["status"], "type") == "active" {
                    self.look(text(params, "threadId"));
                }
            }
            "thread/goal/cleared" if !ours => self.look(text(params, "threadId")),
            _ if !ours => {}
            "thread/reverted" => {
                let thread = text(params, "threadId");
                if let Some(turn) = self.turn.take() {
                    self.reverted_turns.extend(turn.id);
                    self.reverted_turns.extend(turn.root);
                }
                self.reverted_turns.extend(self.last_ended.take());
                self.reverted_turns.retain_back(HISTORY);
                self.keep_senders(chat);
                self.reset_transcript(chat, thread);
                chat.change_facts(|facts| facts.context = None);
                chat.push(
                    at,
                    ChatBody::Note {
                        note: ChatNote::Reverted,
                    },
                );
                self.request_history(chat, thread);
            }
            "thread/status/changed" => match text(&params["status"], "type") {
                "active" => {
                    if self.turn.is_none() || self.follows == Follows::No {
                        self.activity_changed();
                    }
                    self.turn.get_or_insert_default();
                }
                "idle" if self.follows != Follows::Yes && self.turn.take().is_some() => {
                    self.activity_changed();
                }
                _ if self.follows != Follows::Yes => self.turn = None,
                _ => {}
            },
            "turn/started" => {
                let turn = &params["turn"];
                if self.retired(text(turn, "id")) || self.retired(text(turn, "rootTurnId")) {
                    return Vec::new();
                }
                if let Some(active) = &self.turn {
                    if active.review_root(text(turn, "id")) {
                        return Vec::new();
                    }
                    if !active.review_root(text(turn, "rootTurnId")) {
                        self.turn = None;
                    }
                }
                self.identify_turn(turn);
                self.now = None;
                self.summary_part = None;
                self.held = false;
                self.plan = None;
                return self.close_plan(chat);
            }
            "turn/completed" => {
                let turn = &params["turn"];
                let id = text(turn, "id");
                if !self.accepts_turn(id) {
                    return Vec::new();
                }
                self.last_ended = words(turn, "id");
                self.completed_items(chat, turn, at);
                let closed = self.end_turn(chat, turn, at);
                let (steering, handed) = std::mem::take(&mut self.handed)
                    .into_iter()
                    .partition(|handed| handed.steering.is_some());
                self.handed = steering;
                for handed in handed {
                    if let Some(queued) = handed.queued {
                        chat.unqueue(&queued);
                    }
                }
                self.offer_plan(chat, turn);
                return closed;
            }
            "turn/plan/updated" if current => {
                chat.set_tasks(list(params, "plan").map(|step| ChatTask {
                    text: text(step, "step").to_owned(),
                    state: match text(step, "status") {
                        "completed" => TaskState::Done,
                        "inProgress" => TaskState::Working,
                        _ => TaskState::Pending,
                    },
                }))
            }
            "item/started" | "item/completed"
                if text(&params["item"], "type") == "enteredReviewMode" =>
            {
                self.enter_review(turn_id);
            }
            "item/started" | "item/completed"
                if text(&params["item"], "type") == "exitedReviewMode" =>
            {
                if let Some(active) = &mut self.turn
                    && active.root.as_deref() == Some(turn_id)
                {
                    active.review = true;
                }
            }
            "item/started" if current => {
                if let Some(turn) = words(params, "turnId") {
                    let active = self.turn.get_or_insert_default();
                    if !active.review_root(&turn) {
                        active.id = Some(turn);
                    }
                }
                self.item(chat, &params["item"], at, false);
            }
            "item/completed"
                if current
                    || (!self.reverted_turns.iter().any(|turn| turn == turn_id)
                        && self.background_completion(chat, &params["item"])) =>
            {
                self.item(chat, &params["item"], at, true)
            }
            "item/reasoning/summaryTextDelta" if current => self.summary_delta(chat, params, at),
            "item/fileChange/patchUpdated" if current => {
                let id = text(params, "itemId");
                if id.is_empty() || id.len() > MOST_TARGET {
                    return Vec::new();
                }
                let known = self.items.get(id);
                if known.is_none_or(|row| {
                    chat.tool(row).is_some_and(|tool| {
                        tool.state == ToolState::Running
                            && matches!(tool.kind, ToolKind::Edit | ToolKind::Write)
                    })
                }) && let Some(tool) = change(params, &Places::of(chat))
                {
                    let body = ChatBody::Tool {
                        tool: Box::new(tool),
                    };
                    if let Some(row) = known {
                        chat.put(row, body);
                    } else {
                        let row = chat.push(at, body);
                        remember(&mut self.items, chat, id, row);
                    }
                }
            }
            "item/mcpToolCall/progress" => {
                if let Some(id) = self.items.get(text(params, "itemId")) {
                    chat.mcp_progress(id, text(params, "message"));
                }
            }
            "item/agentMessage/delta" if current => self.piece(chat, method, params, at),
            "item/plan/delta" if current => self.piece(chat, method, params, at),
            "item/commandExecution/outputDelta" => self.piece(chat, method, params, at),
            "serverRequest/resolved" => {
                let Some(ask) = ask_name(&params["requestId"]) else {
                    return Vec::new();
                };
                let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
                return self.asked.settle(chat, &ask, |ask| {
                    let state = match ask {
                        Ask::Approval { .. } => ToolState::Running,
                        Ask::Question { .. } if stopped => ToolState::Stopped,
                        Ask::Question { .. } | Ask::Plan | Ask::Terminal => ToolState::Done,
                    };
                    (state, Vec::new())
                });
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                if let (Some(tokens), Some(window)) = (
                    usage.pointer("/last/totalTokens").and_then(Value::as_u64),
                    usage.get("modelContextWindow").and_then(Value::as_u64),
                ) {
                    chat.change_facts(|facts| {
                        facts.context = Some(ChatContext::of(tokens, window));
                    });
                }
            }
            "thread/settings/updated" => {
                settings(chat, &params["threadSettings"]);
                self.saw_settings(&params["threadSettings"]);
            }
            _ => {}
        }
        if ours
            && let Some(turn) = &mut self.turn
            && (turn.pause.is_some() || matches!(method, "error" | "item/started"))
            && turn.includes(turn_id)
        {
            turn.observe_pause(method, params);
        }
        Vec::new()
    }

    fn message(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        let moderation = &item["moderation"];
        let visible = match text(&moderation["display"], "mode") {
            "show" => true,
            "" => moderation["moderated"] != true,
            _ => false,
        };
        if !visible || (done && item["text"] == "") {
            retract(&mut self.items, chat, id);
        } else if let Some(shown) = self.items.get(id) {
            if !done || !matches!(chat.body(shown), Some(ChatBody::Text { live: true, .. })) {
                return;
            }
            if let Some(words) = item["text"].as_str() {
                chat.put(shown, answer(words, false));
            } else {
                chat.finish_text(shown);
            }
        } else {
            let words = text(item, "text");
            if words.is_empty() {
                return;
            }
            let shown = chat.push(at, answer(words, !done));
            remember(&mut self.items, chat, id, shown);
        }
        if done && self.now == Some(ChatNow::Writing) && !writing(chat) {
            self.now = None;
        }
    }

    fn identify_stream(&mut self, params: &Value) {
        if let Some(turn) = &mut self.turn
            && turn.id.is_none()
            && !turn.review_root(text(params, "turnId"))
        {
            turn.id = words(params, "turnId");
        }
    }

    fn piece(&mut self, chat: &mut Chat, method: &str, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if id.is_empty() || id.len() > MOST_TARGET || more.is_empty() {
            return;
        }
        let item = self.items.get(id);
        match (method, item) {
            ("item/agentMessage/delta", Some(shown))
                if matches!(chat.body(shown), Some(ChatBody::Text { live: true, .. })) =>
            {
                chat.write(shown, more);
                self.now = Some(ChatNow::Writing);
            }
            ("item/plan/delta", Some(item)) => chat.write_tool(item, ToolKind::Plan, more),
            ("item/agentMessage/delta", None) if self.turn.is_some() => {
                self.identify_stream(params);
                let shown = chat.push(at, answer(more, true));
                remember(&mut self.items, chat, id, shown);
                self.now = Some(ChatNow::Writing);
            }
            ("item/plan/delta", None) if self.turn.is_some() => {
                self.identify_stream(params);
                let shown = chat.push(at, plan(more, false));
                remember(&mut self.items, chat, id, shown.clone());
                self.now = Some(ChatNow::Tool { item: shown });
            }
            ("item/commandExecution/outputDelta", Some(item)) => {
                chat.write_tool(item, ToolKind::Command, more)
            }
            _ => {}
        }
    }

    fn summary_delta(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if id.is_empty() || id.len() > MOST_TARGET || more.is_empty() {
            return;
        }
        let index = params
            .get("summaryIndex")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if let Some(shown) = self.items.get(id) {
            if !matches!(
                chat.body(shown),
                Some(ChatBody::Reasoning { live: true, .. })
            ) {
                return;
            }
            if self
                .summary_part
                .as_ref()
                .is_some_and(|(last, part)| last == id && *part != index)
            {
                chat.write(shown, "\n\n");
            }
            chat.write(shown, more);
        } else {
            self.identify_stream(params);
            let shown = chat.push(at, reasoning(more, true));
            remember(&mut self.items, chat, id, shown);
        }
        self.summary_part = Some((id.to_owned(), index));
        self.now = Some(ChatNow::Thinking);
    }

    fn summary(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        // `content` and textDelta are model-private; only the separate summary is displayable.
        let summary = joined(
            list(item, "summary").filter_map(Value::as_str),
            "\n\n",
            MOST_TEXT,
        );
        match self.items.get(id) {
            Some(shown) if !matches!(chat.body(shown), Some(ChatBody::Reasoning { .. })) => return,
            Some(shown) if done && summary.is_empty() => chat.finish_text(shown),
            Some(shown) if done => chat.put(shown, reasoning(&summary, false)),
            None if !summary.is_empty() => {
                let shown = chat.push(at, reasoning(&summary, !done));
                remember(&mut self.items, chat, id, shown);
            }
            _ => {}
        }
        if !done {
            self.summary_part = item
                .get("summary")
                .and_then(Value::as_array)
                .and_then(|parts| parts.len().checked_sub(1))
                .map(|index| (id.to_owned(), index as u64));
            self.now = Some(ChatNow::Thinking);
        } else if self.now == Some(ChatNow::Thinking) {
            self.now = None;
        }
    }

    fn item(&mut self, chat: &mut Chat, item: &Value, at: u64, done: bool) {
        let id = text(item, "id");
        if id.is_empty() || id.len() > MOST_TARGET {
            return;
        }
        let kind = text(item, "type");
        if kind == "agentMessage" {
            self.message(chat, item, at, done);
            return;
        }
        if kind == "reasoning" {
            self.summary(chat, item, at, done);
            return;
        }
        if kind == "subAgentActivity" {
            if done && !self.items.contains_key(id) {
                self.activity(chat, item, at);
            }
            return;
        }
        let detail = match kind {
            DELEGATION => Some(self.collab(chat, item)),
            "mcpToolCall" => Some(mcp_call(item)),
            _ => None,
        };
        let known = self.items.get(id).cloned();
        if done
            && let Some(shown) = &known
            && matches!(&self.now, Some(ChatNow::Tool { item }) if item == shown)
        {
            self.now = None;
        }
        let places = &Places::of(chat);
        let shown = match (kind, known) {
            ("userMessage", None) => self.said_by_person(chat, item, at),
            ("contextCompaction", None) => {
                self.now = (!done).then_some(ChatNow::Compacting);
                done.then(|| {
                    let shown = chat.push(
                        at,
                        ChatBody::Note {
                            note: ChatNote::Compacted,
                        },
                    );
                    if self.turn.is_none() {
                        self.command_tail = Some(shown.clone());
                    }
                    shown
                })
            }
            ("plan", None) => Some(chat.push(at, plan(text(item, "text"), done))),
            ("plan", Some(shown)) if done => {
                chat.put(&shown, plan(text(item, "text"), true));
                None
            }
            ("commandExecution" | "fileChange", known) if done || known.is_none() => {
                let previous = known.as_deref().and_then(|id| chat.tool(id));
                let mut tool = if kind == "fileChange" {
                    let Some(file) = change(item, places).or_else(|| previous.cloned()) else {
                        return;
                    };
                    file
                } else {
                    previous.cloned().unwrap_or_else(|| command(item, places))
                };
                end(&mut tool, item, done);
                if previous.is_some_and(|old| old.state == ToolState::Stopped) {
                    tool.state = ToolState::Stopped;
                }
                let body = ChatBody::Tool {
                    tool: Box::new(tool),
                };
                if let Some(shown) = known {
                    chat.put(&shown, body);
                    None
                } else {
                    Some(chat.push(at, body))
                }
            }
            (kind, None) => other(kind, item, places, done).map(|mut tool| {
                let (looked_at, for_person) = pictures_of(kind, item);
                tool.pictures = looked_at;
                tool.detail = detail;
                let shown = chat.push(
                    at,
                    ChatBody::Tool {
                        tool: Box::new(tool),
                    },
                );
                if done {
                    show(chat, at, for_person, item);
                }
                shown
            }),
            (kind, Some(shown)) if done => {
                let state = state_of(item, done);
                let (looked_at, for_person) = pictures_of(kind, item);
                chat.change_tool(&shown, |tool| {
                    tool.state = state;
                    if kind == "webSearch" && !text(item, "query").is_empty() {
                        start_of(text(item, "query"), MOST_TARGET).clone_into(&mut tool.target);
                    }
                    if let Some(detail) = detail {
                        tool.detail = Some(detail);
                    }
                    if !looked_at.is_empty() {
                        tool.pictures = looked_at;
                    }
                });
                show(chat, at, for_person, item);
                None
            }
            _ => None,
        };
        if let Some(shown) = shown {
            if !done && chat.tool(&shown).is_some() {
                self.now = Some(ChatNow::Tool {
                    item: shown.clone(),
                });
            }
            remember(&mut self.items, chat, id, shown);
        }
        if done && text(item, "type") == "plan" {
            self.plan = self.items.get(id).cloned();
        }
        if done
            && kind == "webSearch"
            && let Some(shown) = self.items.get(id)
        {
            chat.set_sources(shown, at, sources(list(item, "results")));
        }
    }

    fn said_by_person(&mut self, chat: &mut Chat, item: &Value, at: u64) -> Option<String> {
        let said = list(item, "content")
            .filter(|part| text(part, "type") == "text")
            .map(|part| text(part, "text"))
            .collect::<Vec<_>>()
            .join("\n");
        let pictures = list(item, "content")
            .filter_map(|part| match text(part, "type") {
                "localImage" => Some(
                    pictures::of(part)
                        .filter(|kept| !kept.name.is_empty())
                        .unwrap_or_else(|| pictures::named(text(part, "path"))),
                ),
                "image" => Some(pictures::of(part).unwrap_or_default()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return None;
        }
        let (queued, by) = match self.handed.front() {
            Some(handed) if handed.text == said => {
                let handed = self.handed.pop_front()?;
                (handed.queued, handed.by)
            }
            _ => {
                self.held = false;
                (None, self.reverted_by.remove(text(item, "id")))
            }
        };
        let mut body = pictured(&said, by, pictures);
        if let ChatBody::Person { text: display, .. } = &mut body
            && let Some(answer) = question_reply(&said)
            && list(item, "content")
                .filter(|part| !matches!(text(part, "type"), "skill" | "mention"))
                .count()
                == 1
        {
            *display = answer;
        }
        Some(match queued {
            Some(id) => {
                chat.read_queued(id.clone(), at, body);
                id
            }
            None => chat.push(at, body),
        })
    }

    fn end_turn(&mut self, chat: &mut Chat, turn: &Value, at: u64) -> Vec<String> {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
        let end = match text(turn, "status") {
            "interrupted" => TurnEnd::Stopped,
            "failed" => TurnEnd::Failed,
            _ => TurnEnd::Done,
        };
        let cancelling = stopped && end == TurnEnd::Stopped;
        let mut cancelled = Vec::new();
        chat.finish_open(!stopped && end == TurnEnd::Stopped, |id, tool| {
            if tool.in_background() {
                return false;
            }
            if cancelling && matches!(tool.detail, Some(ToolDetail::Command { .. })) {
                cancelled.push(id.to_owned());
            }
            true
        });
        if cancelling {
            self.stopped = self
                .items
                .iter()
                .filter(|(_, shown)| cancelled.contains(shown))
                .map(|(item, _)| item.clone())
                .collect();
            if let (false, Some(thread)) = (self.stopped.is_empty(), self.thread.clone()) {
                self.call(
                    &format!("background:{thread}"),
                    "thread/backgroundTerminals/list",
                    &json!({"threadId": thread}),
                );
            }
        }
        if end == TurnEnd::Failed {
            let error = turn.pointer("/error/message").and_then(Value::as_str);
            chat.push(at, failed_note("", error.unwrap_or_default()));
        }
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: turn
                    .get("durationMs")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
            },
        );
        self.asked.close(chat, |_| true)
    }
}

impl Agent for Codex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        facts.model.as_deref().map(|model| (model, None))
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) -> Vec<String> {
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        let closed = match text(event, "k") {
            "hello" => self.hello(chat),
            "note" => self.note(chat, event, at),
            "request" => {
                self.request(chat, event);
                Vec::new()
            }
            "reply" => {
                self.reply(chat, event);
                Vec::new()
            }
            "end" => return self.lost(chat),
            _ => Vec::new(),
        };
        self.show(chat);
        closed
    }

    fn lost(&mut self, chat: &mut Chat) -> Vec<String> {
        self.linked = false;
        self.turn = None;
        self.now = None;
        self.said = None;
        self.implement = false;
        self.plan = None;
        if let Some(sent) = self.pending.take() {
            chat.return_unconfirmed(&sent.queued);
        }
        for handed in self.handed.drain(..) {
            if let Some(id) = handed.queued {
                chat.return_unconfirmed(&id);
            }
        }
        chat.take_back_all();
        self.calls.clear();
        self.reverted_by.clear();
        self.stopped.clear();
        self.children.clear();
        chat.change_children(|child| {
            child.state.is_open().then(|| ChatChild {
                state: ToolState::Stopped,
                ..child.clone()
            })
        });
        stop_open(chat);
        let closed = self.asked.close(chat, |_| true);
        self.show(chat);
        closed
    }

    fn is_linked(&self) -> bool {
        self.linked
    }

    fn can_show_chat(&self) -> bool {
        // The app-server connects before the CLI asks its startup questions.
        self.linked && self.thread.is_some()
    }

    fn conversation(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    fn retry(&mut self) {
        self.held = false;
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(match Input::parse(text, literal)? {
            Input::Message | Input::Plan(_) => Route::Message,
            Input::Call(..) => Route::Command,
            Input::Terminal => Route::Terminal,
        })
    }

    fn has(&self, queued: &str) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|sent| sent.queued == queued)
            || self
                .handed
                .iter()
                .any(|handed| handed.queued.as_deref() == Some(queued))
    }

    fn decision(
        &mut self,
        _chat: &mut Chat,
        ask: &str,
        answer: &ChatAnswer,
        by: Option<&ChatPerson>,
    ) -> Option<Value> {
        Some(match (self.asked.get(ask)?, answer) {
            (Ask::Question { ids }, answer) => return answers_for(ids, answer),
            (
                Ask::Plan,
                ChatAnswer::Plan {
                    choice: PlanChoice::Go,
                },
            ) => {
                self.said = Some((IMPLEMENT.to_owned(), by.cloned()));
                self.implement = true;
                json!({"implement": true})
            }
            (Ask::Plan, ChatAnswer::Deny { .. }) => {
                self.said = refusal_words(answer).map(|words| (words.to_owned(), by.cloned()));
                json!({"implement": false})
            }
            (Ask::Approval { .. }, ChatAnswer::Allow) => json!({"decision": "accept"}),
            (Ask::Approval { offer }, ChatAnswer::Always) => json!({"decision": offer.as_ref()?}),
            (Ask::Approval { .. }, ChatAnswer::Deny { .. }) => {
                self.said = refusal_words(answer).map(|words| (words.to_owned(), by.cloned()));
                json!({"decision": "cancel"})
            }
            _ => return None,
        })
    }

    fn answered(&mut self, chat: &mut Chat, ask: &str, decision: &Value) -> bool {
        let provider_waits = !matches!(self.asked.get(ask), Some(Ask::Plan));
        self.asked.settle(chat, ask, |ask| match ask {
            Ask::Question { ids } => {
                let given = ids.iter().map(|id| {
                    list(&decision["answers"][id], "answers")
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                });
                (ToolState::Done, given.collect())
            }
            Ask::Approval { .. } if text(decision, "decision") == "cancel" => {
                (ToolState::Denied, Vec::new())
            }
            Ask::Approval { .. } => (ToolState::Running, Vec::new()),
            Ask::Plan | Ask::Terminal => (ToolState::Done, Vec::new()),
        });
        self.show(chat);
        provider_waits
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let mut commands = self.calls.drain(..).collect::<Vec<_>>();
        let free = self.linked
            && !self.held
            && self.pending.is_none()
            && self.handed.is_empty()
            && chat.asks().is_empty();
        if free && let Some(steer) = self.steer(chat) {
            commands.push(steer);
            return commands;
        }
        let ready = free && self.turn.is_none();
        let (true, Some(thread)) = (ready, self.thread.clone()) else {
            return commands;
        };
        let implement = std::mem::take(&mut self.implement) && self.said.is_some();
        while let Some((queued, text, by, pictures, literal)) = self
            .said
            .take()
            .map(|(said, by)| (None, said, by, Vec::new(), true))
            .or_else(|| {
                let queued = chat.queued().iter().find(|queued| !queued.terminal)?;
                Some((
                    Some(queued.id.clone()),
                    queued.said.clone(),
                    queued.by.clone(),
                    queued.pictured.clone(),
                    queued.literal,
                ))
            })
        {
            self.sent += 1;
            let plan = match Input::parse(&text, literal) {
                Ok(Input::Call(method, mut params)) => {
                    let Some(id) = queued else { return commands };
                    if method == "skills/list" {
                        let Some(folder) = chat
                            .facts()
                            .folder
                            .as_deref()
                            .filter(|cwd| cwd.len() < MOST_TARGET)
                        else {
                            chat.in_terminal(&id);
                            continue;
                        };
                        params["cwds"] = json!([folder]);
                    } else {
                        params["threadId"] = json!(thread);
                    }
                    chat.give(&id, ChatGiven::Turn);
                    self.pending = Some(PendingCommand {
                        n: self.sent,
                        queued: id,
                        method,
                    });
                    commands.push(json!({"do":"call","tag":format!("command:{}", self.sent),"m":method,"p":params}));
                    return commands;
                }
                Ok(Input::Plan(words)) => Some(words),
                Ok(Input::Message) => None,
                Ok(Input::Terminal) => {
                    if let Some(id) = queued {
                        chat.in_terminal(&id);
                    }
                    continue;
                }
                Err(error) => {
                    if let Some(id) = queued {
                        chat.return_message(&id, error.to_string());
                    }
                    continue;
                }
            };
            let plan_mode = plan.and_then(|_| self.plan_settings(chat));
            if plan.is_some() && plan_mode.is_none() {
                if self.loading_modes
                    || matches!(self.follows, Follows::Asked | Follows::RetryAfterReply)
                {
                    return commands;
                }
                if let Some(id) = queued {
                    chat.return_message(
                        &id,
                        text!("Codex needs a model to start a plan.").to_string(),
                    );
                }
                continue;
            }
            if plan == Some("") && pictures.is_empty() {
                if let Some(mode) = plan_mode {
                    commands.push(json!({
                        "do": "call",
                        "tag": format!("plan:{}", self.sent),
                        "m": "thread/settings/update",
                        "p": {"threadId": thread, "collaborationMode": mode},
                    }));
                    self.handed.push_back(Handed {
                        n: self.sent,
                        queued,
                        text: String::new(),
                        by,
                        steering: None,
                    });
                }
                return commands;
            }
            let text = plan.map(str::to_owned).unwrap_or(text);
            let mut start = json!({
                "threadId": thread,
                "input": input(&text, &pictures),
            });
            if let Some(mode) = plan_mode {
                start["collaborationMode"] = mode;
            }
            let default_mode = self.default_mode.clone().or_else(|| {
                let facts = chat.facts();
                facts
                    .model
                    .clone()
                    .map(|model| (model, facts.effort.clone()))
            });
            if let (true, Some((model, effort))) = (implement, default_mode) {
                start["collaborationMode"] = json!({
                    "mode": "default",
                    "settings": {
                        "model": model,
                        "reasoning_effort": effort,
                        "developer_instructions": null,
                    },
                });
            }
            commands.push(json!({
                "do": "call",
                "tag": format!("prompt:{}", self.sent),
                "m": "turn/start",
                "p": start,
            }));
            if let Some(id) = &queued {
                chat.give(id, ChatGiven::Turn);
            }
            self.handed.push_back(Handed {
                n: self.sent,
                queued,
                text,
                by,
                steering: None,
            });
            break;
        }
        commands
    }

    fn stop(&mut self, chat: &mut Chat) -> Stop {
        let question = |ask: &Ask| matches!(ask, Ask::Question { .. } | Ask::Terminal);
        if !chat.asks().is_empty() && self.asked.find(question).is_none() {
            return Stop::Decisions(
                chat.asks()
                    .iter()
                    .map(|ask| (ask.id.clone(), json!({"decision": "cancel"})))
                    .collect(),
            );
        }
        let (Some(thread), Some(turn)) = (&self.thread, &mut self.turn) else {
            return Stop::Nothing;
        };
        if turn.stopped || (turn.id.is_none() && !turn.review) {
            return Stop::Nothing;
        }
        turn.interrupt(thread).map_or(Stop::Nothing, Stop::Command)
    }
}

fn starts_review(turn: &Value) -> bool {
    list(turn, "items").any(|item| text(item, "type") == "enteredReviewMode")
}

fn question_reply(said: &str) -> Option<String> {
    let mut message = said.trim();
    if message.starts_with("# Context from my IDE setup:\n") {
        message = message
            .rsplit_once("\n## My request for Codex:\n")?
            .1
            .trim();
    }
    let json = message
        .strip_prefix("<send_user_message_question_reply>")?
        .strip_suffix("</send_user_message_question_reply>")?;
    if json.len() > MOST_TEXT {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let replies = value
        .as_array()
        .map_or(std::slice::from_ref(&value), Vec::as_slice);
    let mut display = String::new();
    for reply in replies {
        let question = reply["question"].as_str()?;
        let answer = reply["answer"].as_str()?;
        if text(reply, "questionItemId").is_empty() || question.is_empty() {
            return None;
        }
        if !display.is_empty() {
            display.push_str("\n\n");
        }
        display.push_str(question);
        display.push('\n');
        display.push_str(answer);
    }
    (!display.is_empty()).then_some(display)
}

fn input(text: &str, pictures: &[String]) -> Value {
    let words = (!text.is_empty() || pictures.is_empty())
        .then(|| json!({"type": "text", "text": text, "text_elements": []}));
    words
        .into_iter()
        .chain(
            pictures
                .iter()
                .map(|path| json!({"type": "localImage", "path": path})),
        )
        .collect()
}

fn describe(chat: &mut Chat, thread: &Value) {
    chat.change_facts(|facts| {
        facts.model = words(thread, "model").or_else(|| facts.model.take());
        facts.effort = words(thread, "reasoningEffort").or_else(|| facts.effort.take());
        facts.folder = words(thread, "cwd").or_else(|| facts.folder.take());
    });
}

fn settings(chat: &mut Chat, settings: &Value) {
    let sandbox = settings
        .get("sandboxPolicy")
        .or_else(|| settings.get("sandbox"))
        .unwrap_or(&Value::Null);
    let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
    let mode = if text(&settings["collaborationMode"], "mode") == "plan" {
        Some(ChatMode::Plan)
    } else if text(settings, "approvalsReviewer") != "user"
        && !text(settings, "approvalsReviewer").is_empty()
    {
        Some(ChatMode::Auto)
    } else {
        match (text(settings, "approvalPolicy"), text(sandbox, "type")) {
            ("never", "dangerFullAccess") => Some(ChatMode::Unrestricted),
            ("never", _) => Some(ChatMode::Rules),
            (_, "readOnly") => Some(ChatMode::Ask),
            (_, "workspaceWrite") => Some(ChatMode::Edits),
            _ => None,
        }
    };
    chat.change_facts(|facts| {
        facts.model = words(settings, "model").or_else(|| facts.model.take());
        facts.effort = effort.or_else(|| facts.effort.take());
        facts.folder = words(settings, "cwd").or_else(|| facts.folder.take());
        facts.mode = mode.or(facts.mode);
    });
}

fn limits(chat: &mut Chat, result: &Value) {
    let limits = crate::agents::codex_limits(result);
    if result.get("rateLimits").is_some() || result.get("rateLimitsByLimitId").is_some() {
        chat.change_facts(|facts| facts.limits = limits);
    }
}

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
        Agent, Places, Route, answer, answers_all, ask_name, failed_note, list, mcp, mcp_text,
        native_command, number, pictured, question, reasoning, refusal_words, remember, retract,
        slash, sources, text, visible_content, words, writing,
    },
    asks::{Ask, Fields, Filled, Reply},
    calls::{Calls, outcome},
    diff, pictures,
    state::{Chat, Doing, ends_of, joined, start_of},
};
use history::HISTORY;
use threads::{MOST_THREADS, Startup};
use tools::{change, command, end, mcp_call, other, pictures_of, plan, show, state_of};
pub(super) use tools::{has_pictures, take_pictures};
use workers::refresh_children;

pub(super) const DELEGATION: &str = "collabAgentToolCall";
const IMPLEMENT: &str = "Implement the plan.";

#[derive(Default)]
pub(super) struct Codex {
    calls: Calls<Self>,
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
    summary_part: Option<(String, u64)>,
    children: VecDeque<(String, Child)>,
    handed: Option<Handed>,
    command_tail: Option<String>,
    default_mode: Option<(String, Option<String>)>,
    plan_mode: Option<Value>,
    loading_modes: bool,
    plan: Option<String>,
    now: Option<ChatNow>,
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

/// The message that Codex has.
struct Handed {
    queued: String,
    text: String,
    /// It was for the turn that runs, and nobody knows yet whether that took it.
    asks: bool,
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

    fn hello(&mut self, chat: &mut Chat) {
        chat.queue.lose();
        chat.reset();
        chat.linked = true;
        *self = Self {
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
        self.calls
            .ask("collaborationMode/list", json!({}), |codex, _, _, modes| {
                let mut modes = modes.into_iter().flat_map(|modes| list(modes, "data"));
                codex.plan_mode = modes.find(|mask| text(mask, "mode") == "plan").cloned();
                codex.loading_modes = false;
            });
        self.calls.ask(
            "account/rateLimits/read",
            Value::Null,
            |_, chat, _, read| {
                if let Ok(read) = read {
                    limits(chat, read);
                }
            },
        );
        self.calls
            .ask("thread/loaded/list", json!({}), |codex, _, _, loaded| {
                if let Ok(loaded) = loaded {
                    codex.find_conversation(loaded);
                }
            });
    }

    /// Codex ran a command that it has a call for.
    fn ran(
        &mut self,
        chat: &mut Chat,
        queued: &str,
        method: &str,
        at: u64,
        reply: Result<&Value, &Value>,
    ) {
        if !chat.queue.is_out(queued) {
            return;
        }
        let result = match reply {
            Ok(result) => result,
            Err(error) => return chat.queue.give_back(queued, refusal(error)),
        };
        if method == "review/start" {
            chat.queue.remove(queued);
            if text(&result["turn"], "status") == "inProgress" {
                self.enter_review(text(&result["turn"], "id"));
            }
            return;
        }
        chat.ran(queued, at);
        self.command_tail = Some(queued.to_owned());
        let reply = match method {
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

    fn refused(&mut self, chat: &mut Chat, queued: &str, error: &Value) {
        if self
            .handed
            .take_if(|handed| handed.queued == queued)
            .is_some()
        {
            chat.queue.refuse(queued, refusal(error));
        }
    }

    /// Sends the next message into the turn that runs.
    fn steer(&mut self, chat: &mut Chat, thread: &str) {
        let turn = self.turn.as_ref();
        let turn = turn.filter(|turn| !turn.stopped && !turn.refuses_messages);
        let Some(turn) = turn.and_then(|turn| turn.id.clone()) else {
            return;
        };
        // A turn ends with the step that the person refused.
        let refused = matches!(
            chat.items().last().map(|item| &item.body),
            Some(ChatBody::Tool { tool }) if tool.state == ToolState::Denied
        );
        let Some(next) = chat.queue.next().filter(|next| {
            !refused && (next.literal || !next.said.trim_start().starts_with(['/', '!']))
        }) else {
            return;
        };
        let handed = Handed {
            queued: next.shown.id.clone(),
            text: next.said.clone(),
            asks: true,
        };
        let params = json!({
            "threadId": thread,
            "expectedTurnId": turn,
            "input": input(&next.said, &next.pictured),
        });
        let queued = handed.queued.clone();
        chat.queue.goes_out(&queued);
        self.handed = Some(handed);
        self.calls
            .ask("turn/steer", params, move |codex, chat, _, reply| {
                codex.steered(chat, &queued, &turn, reply.is_ok());
            });
    }

    fn steered(&mut self, chat: &mut Chat, queued: &str, turn: &str, accepted: bool) {
        let handed = self.handed.as_mut();
        let Some(handed) = handed.filter(|handed| handed.queued == queued) else {
            return;
        };
        let known = self.turn.as_mut();
        let known = known.filter(|known| known.id.as_deref() == Some(turn));
        if accepted && known.is_some() {
            handed.asks = false;
            chat.give(queued, ChatGiven::Step);
            return;
        }
        self.handed = None;
        if accepted {
            chat.queue.remove(queued);
        } else {
            chat.queue.take_back(queued);
            if let Some(turn) = known {
                turn.refuses_messages = true;
            }
        }
    }

    /// Starts a turn with the next message, or runs the command that it is.
    fn start(&mut self, chat: &mut Chat, thread: &str) {
        while let Some(next) = chat.queue.next() {
            let queued = next.shown.id.clone();
            let (said, literal, pictured) =
                (next.said.clone(), next.literal, next.pictured.clone());
            let plan = match Input::parse(&said, literal) {
                Ok(Input::Message) => None,
                Ok(Input::Plan(words)) => Some(words),
                Ok(Input::Call(method, params))
                    if self.run(chat, thread, &queued, method, &params) =>
                {
                    return;
                }
                Ok(Input::Call(..) | Input::Terminal) => {
                    chat.queue.in_terminal(&queued);
                    continue;
                }
                Err(error) => {
                    chat.queue.give_back(&queued, error.to_string());
                    continue;
                }
            };
            let mode = if plan.is_some() {
                let mode = self.plan_settings(chat);
                if mode.is_none() {
                    if self.loading_modes
                        || matches!(self.follows, Follows::Asked | Follows::RetryAfterReply)
                    {
                        return;
                    }
                    let reason = text!("Codex needs a model to start a plan.");
                    chat.queue.give_back(&queued, reason.to_string());
                    continue;
                }
                mode
            } else {
                let implements = literal && said == IMPLEMENT;
                implements.then(|| self.default_settings(chat)).flatten()
            };
            chat.queue.goes_out(&queued);
            let text = plan.unwrap_or(&said);
            self.handed = Some(Handed {
                queued: queued.clone(),
                text: text.to_owned(),
                asks: false,
            });
            if plan == Some("") && pictured.is_empty() {
                let params = json!({"threadId": thread, "collaborationMode": mode});
                self.calls.ask(
                    "thread/settings/update",
                    params,
                    move |codex, chat, _, reply| match reply {
                        Ok(_) => {
                            codex.handed.take_if(|handed| handed.queued == queued);
                            chat.queue.remove(&queued);
                        }
                        Err(error) => codex.refused(chat, &queued, error),
                    },
                );
                return;
            }
            let mut params = json!({"threadId": thread, "input": input(text, &pictured)});
            if let Some(mode) = mode {
                params["collaborationMode"] = mode;
            }
            chat.give(&queued, ChatGiven::Turn);
            self.calls
                .ask("turn/start", params, move |codex, chat, _, reply| {
                    if let Err(error) = reply {
                        codex.refused(chat, &queued, error);
                    }
                });
            return;
        }
    }

    /// `false` when only the terminal can run this command now.
    fn run(
        &mut self,
        chat: &mut Chat,
        thread: &str,
        queued: &str,
        method: &'static str,
        params: &Value,
    ) -> bool {
        let mut params = params.clone();
        if method == "skills/list" {
            let folder = chat.facts().folder.as_deref();
            let Some(folder) = folder.filter(|folder| folder.len() < MOST_TARGET) else {
                return false;
            };
            params["cwds"] = json!([folder]);
        } else {
            params["threadId"] = json!(thread);
        }
        chat.queue.goes_out(queued);
        chat.give(queued, ChatGiven::Turn);
        let queued = queued.to_owned();
        self.calls
            .ask(method, params, move |codex, chat, at, reply| {
                codex.ran(chat, &queued, method, at, reply);
            });
        true
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let params = &event["p"];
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
                chat.push(at, ChatNote::Reverted);
                self.load_history(chat, thread, 0, None);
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
                    return;
                }
                if let Some(active) = &self.turn {
                    if active.review_root(text(turn, "id")) {
                        return;
                    }
                    if !active.review_root(text(turn, "rootTurnId")) {
                        self.turn = None;
                    }
                }
                self.identify_turn(turn);
                self.now = None;
                self.summary_part = None;
                self.plan = None;
                chat.queue.rests = false;
                let plan = |ask: &Ask| matches!(ask.body, AskBody::Plan { .. });
                chat.end_ask(plan, |_| (ToolState::Done, None));
            }
            "turn/completed" => {
                let turn = &params["turn"];
                let id = text(turn, "id");
                if !self.accepts_turn(id) {
                    return;
                }
                self.last_ended = words(turn, "id");
                self.completed_items(chat, turn, at);
                self.end_turn(chat, turn, at);
                if let Some(read) = self.handed.take_if(|handed| !handed.asks) {
                    chat.queue.remove(&read.queued);
                }
                self.offer_plan(chat, turn);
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
                    return;
                }
                let known = self.items.get(id);
                if known.is_none_or(|row| {
                    chat.tool(row).is_some_and(|tool| {
                        tool.state == ToolState::Running
                            && matches!(tool.kind, ToolKind::Edit | ToolKind::Write)
                    })
                }) && let Some(tool) = change(params, &Places::of(chat))
                {
                    if let Some(row) = known {
                        chat.put(row, tool);
                    } else {
                        let row = chat.push(at, tool);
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
                    return;
                };
                let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
                chat.end_ask(
                    |open| open.id == ask,
                    |open| {
                        let state = match open.body {
                            AskBody::Permission { .. } => ToolState::Running,
                            AskBody::Question { .. } if stopped => ToolState::Stopped,
                            _ => ToolState::Done,
                        };
                        (state, None)
                    },
                );
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                if let (Some(tokens), Some(window)) = (
                    usage.pointer("/last/totalTokens").and_then(Value::as_u64),
                    usage["modelContextWindow"].as_u64(),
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
                chat.grow(shown, more);
                self.now = Some(ChatNow::Writing);
            }
            ("item/plan/delta" | "item/commandExecution/outputDelta", Some(item)) => {
                chat.grow(item, more)
            }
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
            _ => {}
        }
    }

    fn summary_delta(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        let more = text(params, "delta");
        if id.is_empty() || id.len() > MOST_TARGET || more.is_empty() {
            return;
        }
        let index = number(params, "summaryIndex");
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
                chat.grow(shown, "\n\n");
            }
            chat.grow(shown, more);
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
            self.summary_part = item["summary"]
                .as_array()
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
                    let shown = chat.push(at, ChatNote::Compacted);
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
                let body = tool;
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
                let shown = chat.push(at, tool);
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
        let body = |by| {
            let mut body = pictured(&said, by, pictures);
            let mut parts = list(item, "content")
                .filter(|part| !matches!(text(part, "type"), "skill" | "mention"));
            if let ChatBody::Person { text: display, .. } = &mut body
                && let Some(answer) = question_reply(&said)
                && parts.next().is_some()
                && parts.next().is_none()
            {
                *display = answer;
            }
            body
        };
        if let Some(handed) = self.handed.take_if(|handed| handed.text == said) {
            chat.read(&handed.queued, at, body);
            return Some(handed.queued);
        }
        chat.queue.rests = false;
        let by = self.reverted_by.remove(text(item, "id"));
        Some(chat.push(at, body(by)))
    }

    fn end_turn(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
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
            self.end_commands(&cancelled);
        }
        if end == TurnEnd::Failed {
            let error = turn.pointer("/error/message").and_then(Value::as_str);
            chat.push(at, failed_note("", error.unwrap_or_default()));
        }
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: number(turn, "durationMs"),
            },
        );
        chat.close_asks(|_| true);
    }

    /// Ends the commands that a stopped turn leaves behind.
    fn end_commands(&mut self, shown: &[String]) {
        let items = self.items.iter().filter(|(_, item)| shown.contains(item));
        let ended = items.map(|(id, _)| id.clone()).collect::<Vec<_>>();
        let Some(thread) = self.thread.clone().filter(|_| !ended.is_empty()) else {
            return;
        };
        let method = "thread/backgroundTerminals/list";
        let params = json!({"threadId": thread});
        self.calls.ask(method, params, move |codex, _, _, open| {
            if codex.thread.as_ref() != Some(&thread) {
                return;
            }
            let open = open.into_iter().flat_map(|open| list(open, "data"));
            for process in open.filter(|open| ended.iter().any(|id| id == text(open, "itemId"))) {
                let Some(process) = words(process, "processId") else {
                    continue;
                };
                let method = "thread/backgroundTerminals/terminate";
                let params = json!({"threadId": thread, "processId": process});
                codex.calls.ask(method, params, |_, _, _, _| {});
            }
        });
    }
}

impl Agent for Codex {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn runs<'a>(&'a self, facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        facts.model.as_deref().map(|model| (model, None))
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        match text(event, "k") {
            "hello" => self.hello(chat),
            "note" => self.note(chat, event, at),
            "request" => self.request(chat, event, at),
            "reply" => {
                if let Some(then) = self.calls.answered(event) {
                    then(self, chat, at, outcome(event));
                }
            }
            "end" => self.lost(chat),
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        self.calls.clear();
        self.turn = None;
        self.now = None;
        self.plan = None;
        self.handed = None;
        self.reverted_by.clear();
        self.children.clear();
        chat.leave();
    }

    fn does(&self) -> Doing {
        let Some(turn) = &self.turn else {
            // The app-server connects before the CLI asks its startup questions.
            return if self.thread.is_some() {
                Doing::Rests
            } else {
                Doing::Away
            };
        };
        Doing::Works(match turn.pause {
            Some(Pause::Sleep(_)) => Some(ChatNow::Waiting),
            Some(Pause::Retry) => Some(ChatNow::Retrying),
            None => self.now.clone(),
        })
    }

    fn can_show_chat(&self) -> bool {
        self.thread.is_some()
    }

    fn conversation(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(match Input::parse(text, literal)? {
            Input::Message | Input::Plan(_) => Route::Message,
            Input::Call(..) => Route::Command,
            Input::Terminal => Route::Terminal,
        })
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        if let Some(thread) = self.thread.clone()
            && chat.asks.is_empty()
            && !chat.queue.any_out()
        {
            if self.turn.is_some() {
                self.steer(chat, &thread);
            } else {
                self.start(chat, &thread);
            }
        }
        self.calls.take()
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        let runs = |turn: &Turn| !turn.stopped && (turn.id.is_some() || turn.review);
        if !chat.refuse_asks() && self.turn.as_ref().is_some_and(runs) {
            self.interrupt();
        }
        None
    }
}

/// Why Codex did not take a message.
fn refusal(error: &Value) -> String {
    words(error, "message")
        .unwrap_or_else(|| text!("The message did not go out. Send it again.").to_string())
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

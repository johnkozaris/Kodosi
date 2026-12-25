//! The chat of Codex.

mod asks;
mod history;
mod items;
mod messages;
mod threads;
mod tools;
mod workers;

use std::collections::{HashMap, VecDeque};

use serde_json::{Value, json};

use super::{
    MOST_TARGET,
    agent::{
        Agent, Route, ask_name, failed_note, list, native_command, number, tasks, text, words,
    },
    asks::Ask,
    calls::{Calls, outcome},
    items::{Items, is_name},
    places::Places,
    state::{Chat, Doing},
};
use crate::{
    agents::{AgentSettings, Permissions},
    chat::{
        facts::{ChatCommand, ChatContext, ChatControl, ChatFacts, ChatMode, ChatNow},
        items::{ChatBody, ChatNote, ChatPerson, TurnEnd},
        questions::AskBody,
        steps::{ChatChild, ToolDetail, ToolKind, ToolState},
    },
};

use history::HISTORY;
use messages::{Input, changed_settings};
use threads::Startup;
use tools::change;

pub(super) use tools::{has_pictures, take_pictures};

pub(super) const DELEGATION: &str = "collabAgentToolCall";
const IMPLEMENT: &str = "Implement the plan.";
/// The commands that only the terminal of Codex has, by its own list of 0.180.0. Its server does not
/// tell of them.
const IN_TERMINAL: [&str; 48] = [
    "agents",
    "app",
    "approve",
    "archive",
    "cd",
    "clear",
    "config",
    "copy",
    "daemon",
    "daybreak",
    "delete",
    "diff",
    "exit",
    "experimental",
    "export",
    "feedback",
    "fork",
    "hooks",
    "ide",
    "import",
    "init",
    "keymap",
    "logout",
    "mcp",
    "memories",
    "mention",
    "new",
    "persistent",
    "pets",
    "plugins",
    "presets",
    "ps",
    "pwd",
    "raw",
    "rc",
    "recap",
    "resume",
    "side",
    "status",
    "statusline",
    "stop",
    "subagents",
    "theme",
    "title",
    "tui",
    "vim",
    "voice",
    "warnings",
];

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
    items: Items,
    reverted_by: HashMap<String, ChatPerson>,
    summary_part: Option<(String, u64)>,
    children: VecDeque<(String, Child)>,
    handed: Option<Handed>,
    command_tail: Option<String>,
    default_mode: Option<(String, Option<String>)>,
    plan_mode: Option<Value>,
    loading_modes: bool,
    plan: Option<String>,
    /// The terminal shows the question about its plan too.
    asks_there: bool,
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

impl Codex {
    pub(super) const NAME: &'static str = "codex";

    fn hello(&mut self, chat: &mut Chat) {
        *self = Self {
            loading_modes: true,
            previous_thread: self.thread.take().or_else(|| self.previous_thread.take()),
            ..Self::default()
        };
        // Codex usually still has the same thread open. Another one brings its own key.
        let facts = ChatFacts {
            agent: Some(Self::NAME.to_owned()),
            draft_key: crate::chat::facts::draft_key(Self::NAME, self.previous_thread.as_deref()),
            ..ChatFacts::default()
        };
        chat.greeted(true, facts);
        let own = ["compact", "plan", "rename", "goal", "skills"].map(native_command);
        let review = ChatCommand {
            hint: "[--uncommitted | --base main | --commit <sha>]".to_owned(),
            ..native_command("review")
        };
        let settings = ["model", "fast", "permissions"].map(|name| ChatCommand {
            opens: Some(ChatControl::Model),
            ..native_command(name)
        });
        let in_terminal = IN_TERMINAL.map(|name| ChatCommand {
            terminal: true,
            ..native_command(name)
        });
        let commands = own.into_iter().chain([review]).chain(settings);
        chat.set_commands(commands.chain(in_terminal));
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
            "thread/reverted" => self.reverted(chat, text(params, "threadId"), at),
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
            "turn/started" => self.turn_started(chat, &params["turn"]),
            "turn/completed" => self.turn_completed(chat, &params["turn"], at),
            "turn/plan/updated" if current => chat.tasks = tasks(list(params, "plan"), "step"),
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
            "item/fileChange/patchUpdated" if current => self.patched(chat, params, at),
            "item/mcpToolCall/progress" => {
                if let Some(id) = self.items.get(text(params, "itemId")) {
                    chat.mcp_progress(id, text(params, "message"));
                }
            }
            "item/agentMessage/delta" if current => self.piece(chat, method, params, at),
            "item/plan/delta" if current => self.piece(chat, method, params, at),
            "item/commandExecution/outputDelta" => self.piece(chat, method, params, at),
            "serverRequest/resolved" => self.resolved(chat, &params["requestId"]),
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

    /// The person took the conversation back to an earlier turn.
    fn reverted(&mut self, chat: &mut Chat, thread: &str, at: u64) {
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

    fn turn_started(&mut self, chat: &mut Chat, turn: &Value) {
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
        self.asks_there = false;
        chat.queue.rests = false;
        let plan = |ask: &Ask| matches!(ask.body, AskBody::Plan { .. });
        chat.end_ask(plan, |_| (ToolState::Done, None));
    }

    fn turn_completed(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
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

    /// What an edit changes, as far as Codex knows it while it waits or runs.
    fn patched(&mut self, chat: &mut Chat, params: &Value, at: u64) {
        let id = text(params, "itemId");
        if !is_name(id) {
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
                self.items.show(chat, id, at, tool);
            }
        }
    }

    /// Somebody answered a question, here or in the terminal.
    fn resolved(&self, chat: &mut Chat, request: &Value) {
        let Some(ask) = ask_name(request) else {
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
        // Codex lets a command run on after its turn. Only a stop in the chat ends it too.
        chat.finish_open(!stopped, |id, tool| {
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
        let ms = number(turn, "durationMs");
        chat.push(at, ChatBody::Turn { end, ms });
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

    fn runs(&self, facts: &ChatFacts) -> AgentSettings {
        AgentSettings {
            model: facts.model.clone(),
            effort: facts.effort.clone(),
            // Its line does not tell them once it came back to a conversation.
            permissions: match facts.mode {
                Some(ChatMode::Ask) => Some(Permissions::Ask),
                Some(ChatMode::Auto) => Some(Permissions::Auto),
                Some(ChatMode::Unrestricted) => Some(Permissions::Unrestricted),
                _ => None,
            },
            ..AgentSettings::default()
        }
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
        self.asks_there = false;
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

    fn leaves_question(&mut self, chat: &Chat) -> bool {
        chat.asks.is_empty() && std::mem::take(&mut self.asks_there)
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        let (Some(thread), Some(mut settings)) = (&self.thread, changed_settings(line)) else {
            return Vec::new();
        };
        // It counts for the work after a plan too.
        if let Some((model, effort)) = &mut self.default_mode {
            *model = words(&settings, "model").unwrap_or_else(|| std::mem::take(model));
            *effort = words(&settings, "effort").or_else(|| effort.take());
        }
        settings["threadId"] = json!(thread);
        let method = "thread/settings/update";
        self.calls.ask(method, settings, |_, chat, at, reply| {
            if let Err(error) = reply {
                chat.push(at, refused(error));
            }
        });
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

/// The words of Codex for something that it did not do.
fn refused(error: &Value) -> ChatBody {
    let error = words(error, "message").unwrap_or_else(|| text!("That did not work.").to_string());
    failed_note(&error, "")
}

fn starts_review(turn: &Value) -> bool {
    list(turn, "items").any(|item| text(item, "type") == "enteredReviewMode")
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

mod tools;

use std::collections::{HashMap, HashSet, VecDeque};

use serde_json::{Value, json};
use tokio::time::{Duration, Instant};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatBody, ChatCommand, ChatContext, ChatControl, ChatFacts,
    ChatGiven, ChatMode, ChatNote, ChatNow, ChatPicture, ChatQuestion, ChatSetting,
    ChatSettingKind, ChatStep, ChatTool, MOST_CALLS, MOST_CHOICES, MOST_DIALOGUE, MOST_OUTPUT,
    MOST_QUESTIONS, MOST_QUEUED, MOST_TARGET, MOST_TEXT, PlanChoice, ToolDetail, ToolKind,
    ToolState, TurnEnd,
    agent::{
        Agent, Places, answer, answers_all, failed_note, list, mcp, mcp_text, number, person,
        pictured, question, reasoning, sources, text, words,
    },
    asks::{Ask, Fields, Filled, Reply},
    diff,
    mention::with_pictures,
    pictures,
    state::{Chat, Doing, ends_of, joined, start_of},
};
use crate::text::without_escapes;
use tools::{described, fail, finish, is_hidden, kind};

pub(crate) const MODULE: &str = include_str!("../../../links/claude.js");
pub(super) const VERSION: u64 = 1;
const REFUSED_WITH_WORDS: &str = "The user doesn't want to proceed with this tool use. The tool \
    use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). To \
    tell you how to proceed, the user said:\n";
const MOST_ROWS: usize = 4096;
const NO_CONTENT: &str = "(no content)";
const MOST_SAID: usize = 400;
const PROMPT_RECEIPT_LIMIT: Duration = Duration::from_mins(1);
const STOPPED: [&str; 2] = [
    "the prompt was removed from the queue before it ran",
    "the session was stopped and nobody has sent input since",
];

#[derive(Default)]
pub(super) struct Claude {
    calls: HashMap<String, Call>,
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

#[derive(Default, Clone)]
struct Ways {
    bypass: bool,
    bypass_off: bool,
    auto_off: bool,
    before_plan: String,
}

impl Ways {
    fn started(&mut self, arguments: &[&str]) {
        let (mut skip, mut allow, mut mode) = (false, false, None);
        let mut rest = arguments.iter();
        while let Some(argument) = rest.next() {
            match *argument {
                "--dangerously-skip-permissions" => skip = true,
                "--allow-dangerously-skip-permissions" => allow = true,
                "--permission-mode" => mode = rest.next().copied(),
                other => mode = other.strip_prefix("--permission-mode=").or(mode),
            }
        }
        let mode = mode.map(|mode| if mode == "manual" { "default" } else { mode });
        let bypass = !self.bypass_off && (skip || allow || mode == Some("bypassPermissions"));
        self.bypass |= bypass;
        let start = if bypass && skip {
            Some("bypassPermissions")
        } else {
            mode
        };
        if let (true, Some(start)) = (
            self.before_plan.is_empty(),
            start.filter(|start| *start != "plan"),
        ) {
            start.clone_into(&mut self.before_plan);
        }
    }

    fn choices(&self, no_plan: bool) -> Vec<PlanChoice> {
        let was_auto = self.before_plan == "auto";
        if no_plan {
            return vec![if was_auto && !self.auto_off {
                PlanChoice::Auto
            } else {
                PlanChoice::Ask
            }];
        }
        let first = if self.bypass {
            PlanChoice::Alone
        } else if was_auto || !self.auto_off {
            PlanChoice::Auto
        } else {
            PlanChoice::Edits
        };
        vec![first, PlanChoice::Ask]
    }

    /// What Claude hears when a person takes this choice.
    fn approval(&self, choice: PlanChoice, input: &Value) -> Value {
        let mut hears = json!({"behavior": "allow", "updatedInput": input});
        let mode = match choice {
            PlanChoice::Alone => "bypassPermissions",
            // Claude goes back to it by itself.
            PlanChoice::Auto if self.before_plan == "auto" => return hears,
            PlanChoice::Auto => "auto",
            PlanChoice::Edits => "acceptEdits",
            _ => "default",
        };
        hears["updatedPermissions"] =
            json!([{"type": "setMode", "mode": mode, "destination": "session"}]);
        hears
    }

    fn saw(&mut self, mode: &str, from: &str) {
        if mode == "bypassPermissions" || from == "bypassPermissions" {
            self.bypass = true;
        }
        if mode != "plan" && !mode.is_empty() {
            mode.clone_into(&mut self.before_plan);
        } else if mode == "plan" && !from.is_empty() && from != "plan" {
            from.clone_into(&mut self.before_plan);
        }
    }
}

struct Call {
    item: Option<String>,
    helper: Option<String>,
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

    fn item_of(&self, call: &str) -> Option<String> {
        self.calls.get(call)?.item.clone()
    }

    fn helper(&mut self, id: &str) -> &mut Helper {
        self.helpers.entry(id.to_owned()).or_default()
    }

    fn saw_mode(&mut self, chat: &mut Chat, event: &Value) {
        let name = text(event, "mode");
        self.ways.saw(name, text(event, "from"));
        chat.change_facts(|facts| facts.mode = mode(name).or(facts.mode));
    }

    fn forget(&mut self, chat: &Chat) {
        if self.calls.len() <= MOST_CALLS {
            return;
        }
        let shown = chat
            .items()
            .iter()
            .map(|item| item.id.as_str())
            .collect::<HashSet<_>>();
        let helpers = &self.helpers;
        self.calls.retain(|_, call| {
            let of_item = call
                .item
                .as_deref()
                .is_some_and(|item| shown.contains(item));
            let of_helper = call
                .helper
                .as_ref()
                .and_then(|helper| helpers.get(helper))
                .is_some_and(|helper| helper.working);
            of_item || of_helper
        });
        let calls = &self.calls;
        self.helpers.retain(|_, helper| {
            helper.working
                || helper
                    .call
                    .as_ref()
                    .is_some_and(|call| calls.contains_key(call))
        });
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
        self.ways.bypass |= event["bypass"] == true;
        self.ways.bypass_off = event["bypassOff"] == true;
        self.ways.auto_off = event["autoOff"] == true;
        self.ways.started(
            &list(event, "arguments")
                .filter_map(Value::as_str)
                .collect::<Vec<_>>(),
        );
        self.saw_mode(chat, event);
        self.switched(chat, event);
        chat.change_facts(|facts| {
            facts.agent = Some(Self::NAME.to_owned());
            facts.draft_key = super::draft_key(Self::NAME, conversation);
            facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
        });
        if let Some(usage) = event.get("usage") {
            measure(chat, usage);
        }
        self.changing = (event["settings"] == true).then(HashMap::new);
        self.publish_commands(chat, event);
    }

    fn publish_commands(&self, chat: &mut Chat, event: &Value) {
        let offers_settings = self.changing.is_some();
        chat.set_commands(list(event, "commands").filter_map(|command| {
            let name = words(command, "name")?;
            let opens = opens(&name, offers_settings);
            Some(ChatCommand {
                terminal: opens.is_none() && shows_view(&name),
                opens,
                description: start_of(text(command, "description"), MOST_TARGET).to_owned(),
                origin: words(command, "origin").unwrap_or_default(),
                hint: words(command, "hint").unwrap_or_default(),
                name,
            })
        }));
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

    fn history(&mut self, chat: &mut Chat, event: &Value) {
        for row in list(event, "rows") {
            if !self.rows.is_new(text(row, "uuid")) {
                continue;
            }
            let words = text(row, "text");
            if text(row, "role") == "user" {
                if crate::provider::claude_prompt(words) {
                    chat.push(0, person(words, None));
                }
                continue;
            }
            if !words.is_empty() && words != NO_CONTENT {
                chat.push(0, answer(words, false));
            }
            for used in list(row, "toolUses") {
                let (name, input) = (text(used, "tool"), &used["input"]);
                if is_hidden(name, input) {
                    continue;
                }
                let mut tool = described(name, input, &Places::of(chat));
                let pending = text(used, "pending");
                if !pending.is_empty() {
                    self.add_tool(chat, pending, tool, 0);
                    continue;
                }
                if used["isError"] == true {
                    tool.state = if used["interrupted"] == true {
                        ToolState::Stopped
                    } else {
                        ToolState::Failed
                    };
                    fail(&mut tool, text(used, "text"));
                } else {
                    tool.state = ToolState::Done;
                    finish(&mut tool, text(used, "text"));
                }
                tool.pictures = list(used, "pictures")
                    .map(|part| pictures::of(part).unwrap_or_default())
                    .collect();
                let id = chat.push(0, tool);
                if name == "WebSearch" {
                    chat.set_sources(&id, 0, sources(list(used, "sources")));
                }
            }
        }
    }

    fn row(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        if !self.rows.is_new(text(event, "uuid")) {
            return;
        }
        let helper = text(event, "agent");
        let door = text(event, "door");
        if matches!(door, "prompt" | "delivery") && helper.is_empty() {
            self.prompt(chat, event, at);
            return;
        }
        for block in list(event, "content") {
            match (door, text(block, "type")) {
                ("command", "text") if helper.is_empty() => {
                    self.command(chat, event, text(block, "text"), at);
                }
                ("response", "text" | "thinking") if helper.is_empty() => {
                    self.written(chat, block, at)
                }
                ("response", "text") => self.said(chat, helper, text(block, "text")),
                ("response", "tool_use") if helper.is_empty() => self.call(chat, block, at),
                ("response", "tool_use") => self.step(chat, helper, block),
                ("tool-result", "tool_result") => self.result(chat, block),
                _ => {}
            }
        }
    }

    fn prompt(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let origin = &event["origin"];
        let from_chat = text(origin, "kind") == "plugin"
            && text(origin, "name") == crate::agents::PLUGIN_NAME
            && origin["asUser"] == true;
        if !from_chat && (text(event, "door") != "prompt" || text(origin, "kind") != "composer") {
            return;
        }
        let words = joined(
            list(event, "content")
                .filter(|block| text(block, "type") == "text")
                .map(|block| text(block, "text")),
            "\n",
            MOST_TEXT,
        );
        let pictures = list(event, "content")
            .filter(|block| text(block, "type") == "image")
            .map(|block| pictures::of(block).unwrap_or_default())
            .collect::<Vec<_>>();
        if !words.is_empty() || !pictures.is_empty() {
            let handed = if from_chat {
                self.take_prompt(&words)
            } else {
                None
            };
            self.person_said(chat, &words, handed, pictures, at);
        }
    }

    fn command(&mut self, chat: &mut Chat, event: &Value, row: &str, at: u64) {
        if let Some(output) = between(row, "<local-command-stdout>", "</local-command-stdout>") {
            let output = without_escapes(output);
            let output = output.trim();
            if !output.is_empty() && output != NO_CONTENT {
                chat.push(at, answer(output, false));
            }
            return;
        }
        if let Some(error) = between(row, "<local-command-stderr>", "</local-command-stderr>") {
            chat.push(at, failed_note(without_escapes(error).trim(), ""));
            return;
        }
        let Some(name) = between(row, "<command-name>", "</command-name>") else {
            return;
        };
        let arguments = between(row, "<command-args>", "</command-args>").unwrap_or_default();
        let words = format!("{} {}", name.trim(), arguments.trim());
        let words = words.trim_end();
        if self.ran.take_if(|ran| ran == words).is_some() {
            return;
        }
        let origin = &event["origin"];
        let from_chat = (text(origin, "kind") == "plugin"
            && text(origin, "name") == crate::agents::PLUGIN_NAME)
            || (text(origin, "kind") == "engine"
                && self.handed.iter().any(|handed| handed.text == words));
        if !from_chat && text(origin, "kind") != "composer" {
            return;
        }
        if from_chat && self.changes.front().is_some_and(|change| change == words) {
            self.changes.pop_front();
            return;
        }
        let handed = if from_chat {
            self.handed
                .iter()
                .position(|item| item.receipt == Receipt::Command && item.text == words)
                .and_then(|index| self.handed.remove(index))
        } else {
            None
        };
        self.person_said(chat, words, handed, Vec::new(), at);
    }

    fn recap(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        if !self.rows.is_new(text(event, "uuid")) {
            return;
        }
        let words = list(event, "content")
            .filter(|block| text(block, "type") == "text")
            .map(|block| text(block, "text").trim())
            .collect::<Vec<_>>()
            .join("\n");
        if !words.is_empty() {
            chat.push(
                at,
                ChatNote::Recap {
                    text: start_of(&words, MOST_OUTPUT).to_owned(),
                },
            );
        }
    }

    fn waits(&mut self, chat: &mut Chat, event: &Value) {
        let n = event["n"].as_u64();
        if self.turn.is_some() || self.compacting {
            return;
        }
        if let Some(handed) = self.handed.iter().find(|handed| Some(handed.n) == n) {
            chat.queue.in_terminal(&handed.queued);
            chat.give(&handed.queued, ChatGiven::Turn);
            if event["picker"] == true {
                self.picker = n;
            }
        }
    }

    fn take_prompt(&mut self, words: &str) -> Option<Handed> {
        // A hook can rewrite a prompt. A late echo, however, can only claim its exact words.
        let index = self
            .handed
            .iter()
            .position(|item| item.receipt != Receipt::Command && item.text == words)
            .or_else(|| {
                self.handed
                    .iter()
                    .position(|item| matches!(item.receipt, Receipt::Prompt | Receipt::Accepted(_)))
            })?;
        self.handed.remove(index)
    }

    fn person_said(
        &mut self,
        chat: &mut Chat,
        words: &str,
        handed: Option<Handed>,
        pictures: Vec<ChatPicture>,
        at: u64,
    ) {
        self.end_writing(chat);
        if let Some(handed) = handed {
            chat.read(&handed.queued, at, |by| pictured(words, by, pictures));
        } else {
            chat.queue.rests = false;
            chat.push(at, pictured(words, None, pictures));
        }
    }

    fn write(&mut self, chat: &mut Chat, event: &Value, at: u64, thought: bool) {
        let block = number(event, "block");
        let more = text(event, "text");
        self.now = Some(if thought {
            ChatNow::Thinking
        } else {
            ChatNow::Writing
        });
        if more.is_empty() {
            return;
        }
        match self.writing.back() {
            Some(writing) if writing.block == block && writing.thought == thought => {
                chat.grow(&writing.item, more)
            }
            _ => {
                self.end_writing(chat);
                let item = chat.push(
                    at,
                    if thought {
                        reasoning(more, true)
                    } else {
                        answer(more, true)
                    },
                );
                if self.writing.len() >= MOST_DIALOGUE {
                    self.writing.pop_front();
                }
                self.writing.push_back(Writing {
                    block,
                    item,
                    thought,
                });
            }
        }
    }

    fn written(&mut self, chat: &mut Chat, block: &Value, at: u64) {
        let thought = text(block, "type") == "thinking";
        let whole = text(block, "text");
        if thought && whole.is_empty() {
            return;
        }
        let known = self
            .writing
            .iter()
            .position(|writing| writing.thought == thought)
            .and_then(|index| self.writing.remove(index));
        if whole.is_empty() || whole == NO_CONTENT {
            if let Some(known) = known {
                chat.finish_text(&known.item);
            }
            return;
        }
        let body = if thought {
            reasoning(whole, false)
        } else {
            answer(whole, false)
        };
        let id = match known {
            Some(writing) => {
                chat.put(&writing.item, body);
                writing.item
            }
            None => chat.push(at, body),
        };
        if !thought {
            chat.set_sources(&id, at, sources(list(block, "sources")));
        }
    }

    fn end_writing(&self, chat: &mut Chat) {
        if let Some(writing) = self.writing.back() {
            chat.finish_text(&writing.item);
        }
    }

    fn end_step(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        self.end_writing(chat);
        for tool in list(event, "serverTools").take(100) {
            let (id, name) = (text(tool, "id"), text(tool, "name"));
            if id.is_empty() || name.is_empty() || self.calls.contains_key(id) {
                continue;
            }
            let state = if tool["finished"] == true {
                ToolState::Done
            } else {
                ToolState::Stopped
            };
            self.add_tool(chat, id, ChatTool::new(name, kind(name), state), at);
        }
    }

    fn begin(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let (id, name) = (text(event, "id"), text(event, "name"));
        if id.is_empty() || is_hidden(name, &Value::Null) {
            return;
        }
        self.end_writing(chat);
        let tool = described(name, &Value::Null, &Places::of(chat));
        let item = self.add_tool(chat, id, tool, at);
        self.now = Some(ChatNow::Tool { item });
    }

    fn call(&mut self, chat: &mut Chat, block: &Value, at: u64) {
        let (id, name) = (text(block, "id"), text(block, "name"));
        let input = &block["input"];
        let known = self.item_of(id);
        if is_hidden(name, input) {
            self.forget(chat);
            if let Some(item) = known {
                chat.remove(&item);
            }
            self.calls.insert(
                id.to_owned(),
                Call {
                    item: None,
                    helper: None,
                },
            );
            return;
        }
        let tool = described(name, input, &Places::of(chat));
        if let Some(item) = known {
            let state = chat.tool(&item).map_or(tool.state, |tool| tool.state);
            chat.put(&item, ChatTool { state, ..tool });
            return;
        }
        self.add_tool(chat, id, tool, at);
    }

    fn add_tool(&mut self, chat: &mut Chat, id: &str, tool: ChatTool, at: u64) -> String {
        self.forget(chat);
        let item = chat.push(at, tool);
        self.calls.insert(
            id.to_owned(),
            Call {
                item: Some(item.clone()),
                helper: None,
            },
        );
        item
    }

    fn step(&mut self, chat: &mut Chat, helper: &str, block: &Value) {
        self.forget(chat);
        self.calls.insert(
            text(block, "id").to_owned(),
            Call {
                item: None,
                helper: Some(helper.to_owned()),
            },
        );
        let step = described(text(block, "name"), &block["input"], &Places::of(chat));
        self.change_helper(chat, helper, |steps, doing, _| {
            *steps = steps.saturating_add(1);
            *doing = Some(ChatStep {
                kind: step.kind,
                target: step.target,
            });
        });
    }

    fn said(&self, chat: &mut Chat, helper: &str, words: &str) {
        self.change_helper(chat, helper, |_, _, said| {
            start_of(words, MOST_SAID).clone_into(said);
        });
    }

    fn change_helper(
        &self,
        chat: &mut Chat,
        helper: &str,
        change: impl FnOnce(&mut u32, &mut Option<ChatStep>, &mut String),
    ) {
        let call = self
            .helpers
            .get(helper)
            .and_then(|helper| helper.call.as_ref());
        if let Some(item) = call.and_then(|call| self.item_of(call)) {
            chat.change_tool(&item, |tool| {
                if let Some(ToolDetail::Agent {
                    steps, doing, said, ..
                }) = &mut tool.detail
                {
                    change(steps, doing, said);
                }
            });
        }
    }

    fn started_helper(&mut self, chat: &mut Chat, event: &Value) {
        let (id, call) = (text(event, "id"), text(event, "call"));
        if id.is_empty() || call.is_empty() {
            return;
        }
        let task = start_of(text(event, "description"), MOST_TARGET).to_owned();
        let helper = self.helper(id);
        helper.call = Some(call.to_owned());
        helper.task.clone_from(&task);
        helper.working = true;
        if let Some(item) = self.item_of(call) {
            chat.change_tool(&item, |tool| {
                tool.state = ToolState::Running;
                if tool.target.is_empty() {
                    tool.target = task;
                }
            });
        }
    }

    fn end_helper(&mut self, chat: &mut Chat, id: &str, reason: &str) {
        let helper = self.helper(id);
        helper.working = false;
        let call = helper.call.clone();
        if let Some(item) = call.and_then(|call| self.item_of(&call)) {
            chat.change_tool(&item, |tool| {
                if tool.state.is_open() {
                    tool.state = match reason {
                        "aborted" => ToolState::Stopped,
                        "error" | "refusal" => ToolState::Failed,
                        _ => ToolState::Done,
                    };
                }
            });
        }
    }

    fn works(&self, call: &str) -> bool {
        self.helpers
            .values()
            .any(|helper| helper.working && helper.call.as_deref() == Some(call))
    }

    fn result(&self, chat: &mut Chat, block: &Value) {
        let id = text(block, "tool_use_id");
        Self::close(chat, id);
        let Some(item) = self.item_of(id) else {
            return;
        };
        let failed = block["is_error"] == true;
        let output = list(block, "content")
            .filter(|part| text(part, "type") == "text")
            .map(|part| text(part, "text"))
            .collect::<Vec<_>>()
            .join("\n");
        let got = list(block, "content")
            .filter(|part| text(part, "type") == "image")
            .map(|part| pictures::of(part).unwrap_or_default())
            .collect::<Vec<_>>();
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        let works = self.works(id);
        chat.change_tool(&item, |tool| {
            tool.pictures = got;
            if failed {
                tool.state = match tool.state {
                    ToolState::Denied => ToolState::Denied,
                    _ if stopped => ToolState::Stopped,
                    _ => ToolState::Failed,
                };
                if tool.state == ToolState::Failed {
                    fail(tool, &output);
                }
            } else if !works {
                tool.state = ToolState::Done;
                finish(tool, &output);
            }
        });
    }

    fn close(chat: &mut Chat, call: &str) {
        chat.close_asks(|ask| !call.is_empty() && ask.call == call);
    }

    fn ask(&mut self, chat: &mut Chat, event: &Value) {
        let (id, call) = (text(event, "ask"), text(event, "call"));
        if !chat.asks.has_room(id) {
            return;
        }
        self.saw_mode(chat, event);
        let input = &event["input"];
        let asking = described(text(event, "tool"), input, &Places::of(chat));
        let mut yes = Vec::new();
        let mut fields = None;
        let body = match asking.detail {
            Some(ToolDetail::Question { questions, .. }) => {
                fields = Some(Box::new(Questions(input.clone())) as Box<dyn Fields>);
                AskBody::Question { questions }
            }
            Some(ToolDetail::Plan { text }) => {
                let choices = self.ways.choices(text.trim().is_empty());
                yes.extend(choices.iter().map(|&choice| {
                    let hears = self.ways.approval(choice, input);
                    (ChatAnswer::Plan { choice }, Reply::Hears(hears))
                }));
                AskBody::Plan { text, choices }
            }
            _ => {
                yes.push((
                    ChatAnswer::Allow,
                    Reply::Hears(json!({"behavior": "allow"})),
                ));
                let offer = list(event, "suggestions").next();
                let offer = offer.and_then(|offer| Some((offer, always(offer)?)));
                let always = offer.map(|(offer, always)| {
                    let hears = json!({"behavior": "allow", "updatedPermissions": [offer]});
                    yes.push((ChatAnswer::Always, Reply::Hears(hears)));
                    always
                });
                let helper = self.helpers.get(text(event, "agent"));
                let helper = helper.map_or_default(|helper| helper.task.clone());
                let command = (asking.kind == ToolKind::Command).then(|| text(input, "command"));
                let Some(body) = AskBody::permission(asking, command, always, helper) else {
                    // The hook falls back to Claude's own prompt.
                    return;
                };
                body
            }
        };
        let refusal = |words| json!({"behavior": "deny", "message": words, "interrupt": true});
        chat.ask(Ask {
            yes,
            fields,
            no: Some(refusal("The person did not allow this.")),
            no_because: Some(|words| {
                let message = format!("{REFUSED_WITH_WORDS}{words}");
                json!({"behavior": "deny", "message": message})
            }),
            stop: Some(refusal("The person stopped the turn.")),
            ..Ask::new(id, call, self.item_of(call), body)
        });
    }

    fn decided(&mut self, chat: &mut Chat, event: &Value) {
        let id = text(event, "id");
        self.saw_mode(chat, event);
        Self::close(chat, id);
        if let Some(item) = self.item_of(id) {
            let accepted = text(event, "decision") == "accept";
            chat.change_tool(&item, |tool| {
                if tool.state.is_open() {
                    tool.state = if accepted {
                        ToolState::Running
                    } else {
                        ToolState::Denied
                    };
                }
            });
            if accepted {
                self.now = Some(ChatNow::Tool { item });
            }
        }
    }

    fn done(&self, chat: &mut Chat, event: &Value) {
        let id = text(event, "id");
        let Some(item) = self.item_of(id) else {
            return;
        };
        let result = &event["result"];
        let works = self.works(id);
        if chat
            .tool(&item)
            .is_some_and(|tool| tool.name == "WebSearch")
        {
            let at = number(event, "t");
            chat.set_sources(&item, at, sources(list(event, "sources")));
        }
        chat.change_tool(&item, |tool| {
            if tool.state.is_open() && !works {
                tool.state = ToolState::Done;
            }
            match &mut tool.detail {
                Some(ToolDetail::Command {
                    background, output, ..
                }) => {
                    *background = result.get("backgroundTaskId").is_some_and(Value::is_string);
                    if *background {
                        output.clear();
                    }
                }
                Some(ToolDetail::Question { questions, answers }) => {
                    let given = questions
                        .iter()
                        .map(|question| {
                            let given = result
                                .get("answers")
                                .and_then(|answers| answers.get(&question.question));
                            start_of(
                                given.and_then(Value::as_str).unwrap_or_default(),
                                MOST_TARGET,
                            )
                            .to_owned()
                        })
                        .collect::<Vec<_>>();
                    if given.iter().any(|answer| !answer.is_empty()) {
                        *answers = given;
                    }
                }
                _ => {}
            }
        });
    }

    fn end_turn(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
        let works = |item: &str| {
            let mut calls = self.calls.iter();
            calls.any(|(id, call)| call.item.as_deref() == Some(item) && self.works(id))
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
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: number(event, "ms"),
            },
        );
        chat.close_asks(|ask| {
            let call = self.calls.get(&ask.call);
            let helper = call.and_then(|call| self.helpers.get(call.helper.as_ref()?));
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

    /// Claude says what became of a message.
    fn did(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let (error, drop) = (text(event, "error"), text(event, "drop"));
        let n = event["n"].as_u64();
        let Some(index) = self.handed.iter().position(|handed| Some(handed.n) == n) else {
            return;
        };
        let receipt = self.handed[index].receipt;
        if error.is_empty() && drop.is_empty() && receipt != Receipt::Command {
            if receipt == Receipt::Prompt {
                self.handed[index].receipt =
                    Receipt::Accepted(Instant::now() + PROMPT_RECEIPT_LIMIT);
            }
            return;
        }
        let Some(handed) = self.handed.remove(index) else {
            return;
        };
        self.picker.take_if(|picker| *picker == handed.n);
        if receipt == Receipt::Prompt && STOPPED.contains(&drop) {
            chat.queue.take_back(&handed.queued);
            chat.queue.rests = true;
        } else if receipt == Receipt::Command && drop.is_empty() {
            self.ran_command(chat, handed, at);
            if !error.is_empty() {
                chat.push(at, failed_note(error, ""));
            }
        } else {
            let reason = if drop.is_empty() { error } else { drop };
            let reason = start_of(reason, MOST_TARGET).to_owned();
            chat.queue.give_back(&handed.queued, reason);
        }
    }

    fn ran_command(&mut self, chat: &mut Chat, handed: Handed, at: u64) {
        self.end_writing(chat);
        chat.read(&handed.queued, at, |by| person(&handed.text, by));
        self.ran = Some(handed.text);
    }

    fn was_set(&mut self, chat: &mut Chat, event: &Value) {
        let key = text(event, "key");
        let changing = self.changing.as_mut();
        let before = changing.and_then(|changing| changing.remove(key));
        let Some(setting) = chat.settings.iter_mut().find(|setting| setting.key == key) else {
            return;
        };
        if let Some(refusal) = words(event, "deny") {
            setting.refusal = Some(refusal);
            if let Some(before) = before {
                setting.value = before;
            }
        } else if let Some(value) = event.get("value").and_then(setting_words) {
            setting.value = value;
        }
    }

    fn halted(&self, chat: &mut Chat, event: &Value) {
        if event["ok"] != true {
            return;
        }
        if let Some(item) = self.item_of(text(event, "id")) {
            chat.change_tool(&item, |tool| {
                tool.state = ToolState::Stopped;
                if let Some(ToolDetail::Command { background, .. }) = &mut tool.detail {
                    *background = false;
                }
            });
        }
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
        if helper.is_empty() && matches!(kind, "step" | "think" | "text" | "tool") {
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
            "step" if helper.is_empty() => {
                self.end_writing(chat);
                self.writing.clear();
                chat.change_facts(|facts| {
                    facts.model = words(event, "model").or_else(|| facts.model.take());
                    facts.effort = words(event, "effort").or_else(|| facts.effort.take());
                });
            }
            "think" if helper.is_empty() => self.write(chat, event, at, true),
            "text" if helper.is_empty() => self.write(chat, event, at, false),
            "tool" if helper.is_empty() => self.begin(chat, event, at),
            "stepEnd" if helper.is_empty() => self.end_step(chat, event, at),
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
                chat.push(
                    at,
                    ChatNote::Failed {
                        error: start_of(text(event, "error"), MOST_TARGET).to_owned(),
                        text: ends_of(text(event, "details"), MOST_OUTPUT),
                    },
                );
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

fn opens(name: &str, offers_settings: bool) -> Option<ChatControl> {
    match name {
        "model" | "effort" => Some(ChatControl::Model),
        "usage" | "context" => Some(ChatControl::Usage),
        "config" | "settings" if offers_settings => Some(ChatControl::Settings),
        _ => None,
    }
}

fn setting(row: &Value) -> Option<ChatSetting> {
    let key = words(row, "key")?;
    let kind = match text(row, "kind") {
        "boolean" => ChatSettingKind::Toggle,
        "choice" => ChatSettingKind::Choice,
        "text" => ChatSettingKind::Text,
        "number" => ChatSettingKind::Number,
        _ => return None,
    };
    Some(ChatSetting {
        label: words(row, "label").unwrap_or_else(|| key.clone()),
        description: start_of(text(row, "description"), MOST_TARGET).to_owned(),
        kind,
        value: setting_words(row.get("value")?)?,
        options: list(row, "options")
            .filter_map(Value::as_str)
            .take(MOST_CHOICES)
            .map(|option| start_of(option, MOST_TARGET).to_owned())
            .collect(),
        locked: row["isLocked"] == true,
        refusal: None,
        key,
    })
}

fn setting_words(value: &Value) -> Option<String> {
    let words = match value {
        Value::Bool(on) => on.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(words) => start_of(words, MOST_TARGET).to_owned(),
        _ => return None,
    };
    Some(words)
}

fn setting_value(setting: &ChatSetting, words: &str) -> Option<Value> {
    match setting.kind {
        ChatSettingKind::Toggle => words.parse::<bool>().ok().map(Value::Bool),
        ChatSettingKind::Number => {
            let words = words.trim();
            words
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| words.parse::<f64>().map(Value::from))
                .ok()
                .filter(Value::is_number)
        }
        ChatSettingKind::Choice => setting
            .options
            .iter()
            .any(|option| option == words)
            .then(|| Value::from(words)),
        ChatSettingKind::Text => Some(Value::from(words)),
    }
}

fn shows_view(name: &str) -> bool {
    matches!(
        name,
        "add-dir"
            | "config"
            | "doctor"
            | "export"
            | "help"
            | "hooks"
            | "ide"
            | "login"
            | "logout"
            | "mcp"
            | "memory"
            | "permissions"
            | "plugin"
            | "privacy-settings"
            | "resume"
            | "rewind"
            | "skills"
            | "status"
            | "tasks"
            | "theme"
    )
}

fn between<'a>(row: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let after = &row[row.find(start)? + start.len()..];
    Some(&after[..after.find(end)?])
}

/// The questions as Claude asked them. It gets them back with the answers.
struct Questions(Value);

impl Fields for Questions {
    fn fill(&self, answer: &ChatAnswer) -> Filled {
        let ChatAnswer::Answers { answers } = answer else {
            return Filled::Not;
        };
        let questions = list(&self.0, "questions").collect::<Vec<_>>();
        if !answers_all(answers, questions.len()) {
            return Filled::Wrong;
        }
        let mut input = self.0.clone();
        input["answers"] = json!({});
        for (question, answer) in questions.into_iter().zip(answers) {
            input["answers"][text(question, "question")] = answer.join(", ").into();
        }
        Filled::Hears(json!({"behavior": "allow", "updatedInput": input}))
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

fn mode(name: &str) -> Option<ChatMode> {
    Some(match name {
        "default" => ChatMode::Ask,
        "acceptEdits" => ChatMode::Edits,
        "plan" => ChatMode::Plan,
        "auto" => ChatMode::Auto,
        "dontAsk" => ChatMode::Rules,
        "bypassPermissions" => ChatMode::Unrestricted,
        _ => return None,
    })
}

fn always(suggestion: &Value) -> Option<AskAlways> {
    let session = match text(suggestion, "destination") {
        "session" => true,
        "userSettings" | "projectSettings" | "localSettings" => false,
        _ => return None,
    };
    // A single suggestion can grant multiple rules. Only return an update
    // when its complete scope fits the offer a person sees.
    let label = match text(suggestion, "type") {
        "addRules" if text(suggestion, "behavior") == "allow" => {
            let [rule] = suggestion.get("rules")?.as_array()?.as_slice() else {
                return None;
            };
            let tool = rule.get("toolName")?.as_str()?;
            let content = rule.get("ruleContent")?.as_str()?;
            if tool.is_empty() || content.is_empty() {
                return None;
            }
            format!("{tool}({content})")
        }
        "setMode" => {
            return Some(AskAlways::Mode {
                mode: mode(text(suggestion, "mode"))?,
                session,
            });
        }
        "addDirectories" => {
            let [folder] = suggestion.get("directories")?.as_array()?.as_slice() else {
                return None;
            };
            folder.as_str()?.to_owned()
        }
        _ => return None,
    };
    AskAlways::rule(label, session)
}

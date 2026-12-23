mod tools;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use base64::Engine as _;
use serde_json::{Value, json};

use super::{
    AskAlways, AskBody, ChatAnswer, ChatBody, ChatCommand, ChatContext, ChatControl, ChatFacts,
    ChatGiven, ChatMode, ChatNote, ChatNow, ChatPicture, ChatTask, ChatTool, MOST_OPTIONS,
    MOST_OUTPUT, MOST_TARGET, MOST_TEXT, TaskState, ToolDetail, ToolKind, ToolState, TurnEnd,
    agent::{
        Agent, Places, Route, answer, ask_name, failed_note, list, native_command, number,
        pictured, reasoning, remember, slash, text, visible_content, words,
    },
    asks::{Ask, Reply},
    calls::{Calls, outcome},
    diff,
    form::Form,
    mention::{picture, with_pictures},
    pictures,
    state::{Chat, Doing, ends_of, start_of},
};
use crate::{
    agents::GroupedPlan,
    terminal::{Picture, TerminalFace},
    text::Text,
};
use tools::{ASK_QUESTION, command_line, content_text, described, news, pictures_of};

const SIGNED_OUT: i64 = -32000;
pub(super) const SIGN_IN: &str = "kodosi/signIn";
pub(super) const FORM: &str = "elicitation/create";
const SET_OPTION: &str = "session/set_config_option";
const MOST_SHOWN: usize = 1024;

#[derive(Default)]
pub(super) struct Antigravity {
    calls: Calls<Self>,
    offers: Offers,
    folder: String,
    start: Value,
    conversation: Option<String>,
    starting: bool,
    turn: Option<Turn>,
    items: HashMap<String, String>,
    writing: Option<String>,
    told: Option<String>,
    options: Vec<Value>,
    advertised: Vec<ChatCommand>,
    modes: Vec<String>,
    models: Vec<String>,
    plan: Option<Arc<GroupedPlan>>,
    now: Option<ChatNow>,
    shown: HashSet<String>,
}

#[derive(Default, Clone, Copy)]
struct Offers {
    unrestricted: bool,
    pictures: bool,
}

struct Turn {
    at: u64,
    stopped: bool,
    /// The message that it answers. The one before has no end of its own then.
    prompt: String,
    /// That message, until the first word about it.
    handed: Option<Handed>,
}

struct Handed {
    text: String,
    pictures: Vec<ChatPicture>,
}

impl Antigravity {
    pub(super) const NAME: &'static str = "antigravity";

    fn session_params(&self, mut params: Value) -> Value {
        params["cwd"] = json!(self.folder);
        params["mcpServers"] = json!([]);
        params
    }

    fn hello(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let resume = words(&event["start"], "resume");
        chat.queue.lose();
        if resume.is_none() || resume != self.conversation {
            chat.return_messages();
        }
        chat.reset();
        chat.linked = true;
        chat.set_commands([]);
        let started = &event["started"];
        let capabilities = &started["agentCapabilities"];
        *self = Self {
            offers: Offers {
                unrestricted: list(event, "arguments")
                    .any(|argument| argument == "--dangerously-skip-permissions"),
                pictures: capabilities
                    .pointer("/promptCapabilities/image")
                    .and_then(Value::as_bool)
                    == Some(true),
            },
            folder: text(event, "folder").to_owned(),
            start: event.get("start").cloned().unwrap_or(Value::Null),
            starting: true,
            ..Self::default()
        };
        let folder = Some(self.folder.clone()).filter(|folder| !folder.is_empty());
        chat.change_facts(|facts| {
            *facts = ChatFacts {
                agent: Some(Self::NAME.to_owned()),
                draft_key: resume
                    .as_deref()
                    .and_then(|id| super::draft_key(Self::NAME, id)),
                folder,
                ..ChatFacts::default()
            };
        });
        if !can_reopen(event) {
            self.fail_restore(chat, at, "");
        } else if let Some(conversation) = resume {
            let params = self.session_params(json!({"sessionId": conversation}));
            self.conversation = Some(conversation);
            self.calls
                .ask("session/load", params, |agent, chat, at, loaded| {
                    let other = loaded.is_ok_and(|loaded| {
                        let id = loaded.get("sessionId");
                        id.is_some_and(|id| id.as_str() != agent.conversation.as_deref())
                    });
                    match loaded {
                        _ if other => agent.fail_restore(chat, at, ""),
                        Ok(loaded) => agent.opened(chat, loaded),
                        Err(error) if is_signed_out(error) => agent.sign_in(chat, at),
                        Err(error) => agent.fail_restore(chat, at, text(error, "message")),
                    }
                });
        } else {
            let params = self.session_params(json!({}));
            self.calls
                .ask("session/new", params, |agent, chat, at, made| match made {
                    Ok(made) => {
                        agent.conversation = words(made, "sessionId");
                        agent.opened(chat, made);
                        agent.say_first(chat);
                    }
                    Err(error) if is_signed_out(error) => agent.sign_in(chat, at),
                    Err(error) => {
                        failed(chat, error, at);
                        agent.starting = false;
                        agent.conversation = None;
                    }
                });
        }
    }

    /// The conversation is there. It starts once it works as the person chose.
    fn opened(&mut self, chat: &mut Chat, result: &Value) {
        chat.change_facts(|facts| {
            let conversation = self.conversation.as_deref();
            facts.draft_key = conversation.and_then(|id| super::draft_key(Self::NAME, id));
        });
        self.finish_writing(chat);
        self.took(chat, result);
        self.starting = self.choose(result);
    }

    /// Has the agent start with the words that it was started with.
    fn say_first(&self, chat: &mut Chat) {
        let first = text(&self.start, "prompt").trim();
        if first.is_empty() {
            return;
        }
        let first = chat.enqueue(first.to_owned().into(), None, Vec::new(), false);
        if self.starting
            && let Some(first) = first
        {
            chat.give(&first, ChatGiven::Turn);
        }
    }

    fn sign_in(&mut self, chat: &mut Chat, at: u64) {
        self.starting = false;
        chat.push(at, ChatNote::SignedOut);
        self.conversation = None;
        self.clear_plan(chat);
        self.calls.tell(SIGN_IN, Value::Null);
    }

    fn fail_restore(&mut self, chat: &mut Chat, at: u64, reason: &str) {
        chat.linked = false;
        self.starting = false;
        self.conversation = None;
        let error = cannot_reopen().in_language(crate::text::language());
        chat.push(at, failed_note(&error, reason));
    }

    fn choose(&mut self, result: &Value) -> bool {
        let Some(conversation) = self.conversation.clone() else {
            return false;
        };
        if let Some(mode) = self.start["mode"].as_str() {
            let mode = if mode.is_empty() { "default" } else { mode };
            if result.pointer("/modes/currentModeId") != Some(&json!(mode))
                && self.modes.iter().any(|offered| offered == mode)
            {
                let params = json!({"sessionId": conversation, "modeId": mode});
                self.adjust("session/set_mode", params);
            }
        }
        if let (Some(model), Some(option)) = (words(&self.start, "model"), self.model_option())
            && text(option, "currentValue") != model
            && (offers(option, &model) || self.models.contains(&model))
        {
            let params = option_params(&conversation, option, &model);
            self.calls
                .ask(SET_OPTION, params, |agent, chat, at, chosen| {
                    agent.starting = false;
                    match chosen {
                        Ok(chosen) => {
                            agent.took(chat, chosen);
                            agent.choose_effort();
                        }
                        Err(error) => failed(chat, error, at),
                    }
                });
            return true;
        }
        self.choose_effort();
        false
    }

    fn choose_effort(&mut self) {
        if let (Some(conversation), Some(effort), Some(option)) = (
            self.conversation.as_deref(),
            words(&self.start, "effort"),
            self.effort_option(),
        ) && text(option, "currentValue") != effort
            && offers(option, &effort)
        {
            let params = option_params(conversation, option, &effort);
            self.adjust(SET_OPTION, params);
        }
    }

    /// Changes how the agent works, and shows what came of it.
    fn adjust(&mut self, method: &str, params: Value) {
        self.calls
            .ask(method, params, |agent, chat, at, set| match set {
                Ok(set) => agent.took(chat, set),
                Err(error) => failed(chat, error, at),
            });
    }

    fn model_option(&self) -> Option<&Value> {
        self.options
            .iter()
            .find(|option| text(option, "id") == "model" || text(option, "category") == "model")
    }

    fn effort_option(&self) -> Option<&Value> {
        self.options
            .iter()
            .find(|option| text(option, "category") == "thought_level")
    }

    fn option(&self, command: &str) -> Option<&Value> {
        match command {
            "model" => self.model_option(),
            "effort" => self.effort_option(),
            "mode" if !self.offers.unrestricted => self
                .options
                .iter()
                .find(|option| text(option, "category") == "mode"),
            _ => None,
        }
    }

    fn publish_commands(&self, chat: &mut Chat) {
        let controls = ["model", "effort", "mode"].into_iter().filter_map(|name| {
            let values = if let Some(option) = self.option(name) {
                choices(option)
                    .filter_map(|entry| words(entry, "value"))
                    .take(super::MOST_CHOICES)
                    .collect::<Vec<_>>()
            } else if name == "mode" && !self.offers.unrestricted {
                self.modes.clone()
            } else {
                return None;
            };
            if values.is_empty() {
                return None;
            }
            let mut command = native_command(name);
            command.opens = (name != "mode").then_some(ChatControl::Model);
            command.hint = start_of(&values.join(" | "), MOST_TARGET).to_owned();
            Some(command)
        });
        chat.set_commands(self.advertised.iter().cloned().chain(controls));
    }

    /// The call that runs this command, if it is one that Kodosi offers for the agent.
    fn configuration(&self, line: &str, literal: bool) -> Result<Option<Change>, Text> {
        let Some((name, value)) = slash(line) else {
            return Ok(None);
        };
        if literal {
            return Err(text!(
                "This agent can't send a slash command as plain text."
            ));
        }
        if !matches!(name, "model" | "mode" | "effort")
            || self.advertised.iter().any(|command| command.name == name)
        {
            return Ok(None);
        }
        let session = self.conversation.as_deref().ok_or_else(invalid_choice)?;
        if let Some(option) = self.option(name) {
            if offers(option, value) {
                return Ok(Some((SET_OPTION, option_params(session, option, value))));
            }
        } else if name == "mode"
            && !self.offers.unrestricted
            && self.modes.iter().any(|mode| mode == value)
        {
            let params = json!({"sessionId": session, "modeId": value});
            return Ok(Some(("session/set_mode", params)));
        }
        Err(invalid_choice())
    }

    fn took(&mut self, chat: &mut Chat, result: &Value) {
        if let Some(modes) = result.pointer("/modes/availableModes") {
            self.modes = list_of(modes, "id");
        }
        if let Some(models) = result.pointer("/models/availableModels") {
            self.models = list_of(models, "modelId");
        }
        if let Some(options) = result["configOptions"].as_array() {
            self.options.clone_from(options);
            self.show_options(chat);
            if let Some(option) = self.option("mode") {
                self.show_mode(chat, text(option, "currentValue"));
            }
        }
        if let Some(mode) = result
            .pointer("/modes/currentModeId")
            .and_then(Value::as_str)
        {
            self.show_mode(chat, mode);
        }
        self.publish_commands(chat);
    }

    fn show_options(&self, chat: &mut Chat) {
        let model = self.model_option();
        let effort = self.effort_option();
        let limits = self
            .plan
            .as_ref()
            .zip(model)
            .and_then(|(plan, option)| {
                let current = text(option, "currentValue");
                let choice = choices(option).find(|choice| text(choice, "value") == current)?;
                let name = choice.get("name")?.as_str()?;
                Some(plan.for_model(name, crate::identity::now_ms()))
            })
            .unwrap_or_default();
        chat.change_facts(|facts| {
            if let Some(model) = model.and_then(|option| words(option, "currentValue")) {
                facts.model = Some(model);
            }
            if let Some(effort) = effort.and_then(|option| words(option, "currentValue")) {
                facts.effort = Some(effort);
            }
            facts.limits = limits;
        });
    }

    fn clear_plan(&mut self, chat: &mut Chat) {
        if self.plan.take().is_some() {
            chat.change_facts(|facts| facts.limits.clear());
        }
    }

    fn show_mode(&self, chat: &mut Chat, mode: &str) {
        let mode = match mode {
            _ if self.offers.unrestricted => Some(ChatMode::Unrestricted),
            "default" => Some(ChatMode::Ask),
            "accept-edits" => Some(ChatMode::Edits),
            "plan" => Some(ChatMode::Plan),
            "auto" => Some(ChatMode::Auto),
            _ => None,
        };
        chat.change_facts(|facts| facts.mode = mode.or(facts.mode));
    }

    /// The agent has something to say about the message that it got last, so it read it.
    fn begin(&mut self, chat: &mut Chat, at: u64) {
        let Some(turn) = &mut self.turn else { return };
        let Some(Handed { text, pictures }) = turn.handed.take() else {
            return;
        };
        let prompt = turn.prompt.clone();
        self.told = None;
        self.finish_writing(chat);
        chat.read(&prompt, at, |by| pictured(&text, by, pictures));
    }

    fn cancel(&mut self, chat: &mut Chat) {
        let (Some(conversation), Some(turn)) = (&self.conversation, &mut self.turn) else {
            return;
        };
        if !turn.stopped {
            turn.stopped = true;
            self.now = None;
            chat.finish_open(false, |_, tool| !tool.in_background());
            self.calls
                .tell("session/cancel", json!({"sessionId": conversation}));
        }
    }

    fn prompt(&self, said: String, paths: &[String]) -> (String, Vec<Value>, Vec<ChatPicture>) {
        if !self.offers.pictures {
            let text = with_pictures(&said, paths);
            let prompt = vec![json!({"type": "text", "text": text})];
            return (text, prompt, Vec::new());
        }
        let (pictures, images): (Vec<_>, Vec<_>) = paths
            .iter()
            .filter_map(|path| Some((picture(path), image(path)?)))
            .unzip();
        let prompt = (!said.is_empty() || images.is_empty())
            .then(|| json!({"type": "text", "text": said}))
            .into_iter()
            .chain(images)
            .collect();
        (said, prompt, pictures)
    }

    fn note(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let params = &event["p"];
        if text(event, "m") != "session/update"
            || self
                .conversation
                .as_deref()
                .is_some_and(|conversation| text(params, "sessionId") != conversation)
        {
            return;
        }
        let update = &params["update"];
        let kind = text(update, "sessionUpdate");
        if matches!(
            kind,
            "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" | "tool_call"
        ) {
            self.begin(chat, at);
        }
        match kind {
            "user_message_chunk" => self.told(chat, update, at),
            "agent_message_chunk" => self.write(chat, update, at, false),
            "agent_thought_chunk" => self.write(chat, update, at, true),
            "tool_call" | "tool_call_update" => self.tool(chat, update, at),
            "plan" => chat.set_tasks(list(update, "entries").map(|entry| ChatTask {
                text: text(entry, "content").to_owned(),
                state: match text(entry, "status") {
                    "completed" => TaskState::Done,
                    "in_progress" => TaskState::Working,
                    _ => TaskState::Pending,
                },
            })),
            "current_mode_update" => self.show_mode(chat, text(update, "currentModeId")),
            "config_option_update" => self.took(chat, update),
            "available_commands_update" => {
                self.advertised =
                    ChatCommand::catalog(list(update, "availableCommands").filter_map(|command| {
                        Some(ChatCommand {
                            name: words(command, "name")?,
                            description: start_of(text(command, "description"), MOST_TARGET)
                                .to_owned(),
                            origin: words(command, "origin")
                                .or_else(|| words(command, "source"))
                                .unwrap_or_default(),
                            hint: words(&command["input"], "hint").unwrap_or_default(),
                            opens: None,
                            terminal: false,
                        })
                    }));
                self.publish_commands(chat);
            }
            "usage_update" => {
                if let (Some(tokens), Some(window)) =
                    (update["used"].as_u64(), update["size"].as_u64())
                {
                    chat.change_facts(|facts| {
                        facts.context = Some(ChatContext::of(tokens, window));
                    });
                }
            }
            _ => {}
        }
    }

    fn told(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        if self.turn.is_some() {
            return;
        }
        let content = &update["content"];
        let (more, image) = match text(content, "type") {
            "text" => (text(content, "text"), None),
            "image" => ("", Some(pictures::of(content).unwrap_or_default())),
            _ => return,
        };
        self.finish_writing(chat);
        if let Some(item) = self.told.clone()
            && let Some(ChatBody::Person { text, pictures, .. }) = chat.body(&item)
        {
            let words = format!("{text}{more}");
            let pictures = pictures.iter().cloned().chain(image).collect();
            chat.put(&item, pictured(&words, None, pictures));
        } else {
            self.told = Some(chat.push(at, pictured(more, None, image.into_iter().collect())));
        }
    }

    fn write(&mut self, chat: &mut Chat, update: &Value, at: u64, thought: bool) {
        let content = &update["content"];
        if thought && !visible_content(content) {
            return;
        }
        if !thought && text(content, "type") == "image" {
            self.told = None;
            self.finish_writing(chat);
            self.show_pictures(chat, at, vec![pictures::of(content).unwrap_or_default()]);
            return;
        }
        let Some(more) = content_text(update).filter(|more| !more.is_empty()) else {
            return;
        };
        self.told = None;
        if self.turn.is_some() {
            self.now = Some(if thought {
                ChatNow::Thinking
            } else {
                ChatNow::Writing
            });
        }
        if let Some(item) = &self.writing
            && chat
                .body(item)
                .is_some_and(|body| matches!(body, ChatBody::Reasoning { .. }) == thought)
        {
            chat.grow(item, more);
        } else {
            self.finish_writing(chat);
            let body = if thought {
                reasoning(more, self.turn.is_some())
            } else {
                answer(more, self.turn.is_some())
            };
            self.writing = Some(chat.push(at, body));
        }
    }

    fn finish_writing(&mut self, chat: &mut Chat) {
        if let Some(item) = self.writing.take() {
            chat.finish_text(&item);
        }
    }

    fn show_pictures(&mut self, chat: &mut Chat, at: u64, pictures: Vec<ChatPicture>) {
        if self.shown.len() >= MOST_SHOWN {
            self.shown.clear();
        }
        let pictures = pictures
            .into_iter()
            .filter(|picture| picture.name.is_empty() || self.shown.insert(picture.name.clone()))
            .collect::<Vec<_>>();
        if !pictures.is_empty() {
            chat.push(
                at,
                ChatBody::Pictures {
                    pictures,
                    text: String::new(),
                },
            );
        }
    }

    fn tool(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        let Some(id) = words(update, "toolCallId") else {
            return;
        };
        let item = self.item_of(chat, &id, update, at);
        let (looked_at, for_person) = pictures_of(update);
        self.show_pictures(chat, at, for_person);
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        let asking = chat.asks.iter().any(|ask| ask.item.as_ref() == Some(&item));
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, update, &places);
            if let Some(looked_at) = looked_at {
                tool.pictures = looked_at;
            }
            if stopped
                && (tool.state.is_open() || tool.state == ToolState::Failed)
                && !tool.in_background()
            {
                tool.state = ToolState::Stopped;
            } else if asking && tool.state.is_open() {
                tool.state = ToolState::Asking;
            }
        });
        let Some(tool) = chat.tool(&item) else {
            return;
        };
        if self.turn.is_some() && !stopped && !tool.in_background() {
            if tool.state.is_open() && self.writing.is_none() {
                self.now = Some(ChatNow::Tool { item });
            } else if matches!(&self.now, Some(ChatNow::Tool { item: active }) if active == &item) {
                self.now = Some(ChatNow::Thinking);
            }
        }
    }

    fn item_of(&mut self, chat: &mut Chat, id: &str, update: &Value, at: u64) -> String {
        if let Some(item) = self.items.get(id) {
            return item.clone();
        }
        self.told = None;
        self.finish_writing(chat);
        let item = chat.push(at, described(update));
        remember(&mut self.items, chat, id, item.clone());
        item
    }

    fn request(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let Some(ask) = event
            .get("id")
            .and_then(ask_name)
            .filter(|id| chat.asks.has_room(id))
        else {
            return;
        };
        let params = &event["p"];
        let form = text(event, "m") == FORM;
        // ACP scopes permissions to a session. MCP elicitation can omit
        // the session ID, but still belongs to the active turn only.
        if self.turn.as_ref().is_none_or(|turn| turn.stopped)
            || match params.get("sessionId") {
                Some(id) => id.as_str() != self.conversation.as_deref(),
                None => !form,
            }
        {
            return;
        }
        self.begin(chat, at);
        self.finish_writing(chat);
        if form {
            self.form(chat, &ask, params, at);
        } else {
            self.permission(chat, &ask, params, at);
        }
    }

    fn permission(&mut self, chat: &mut Chat, ask: &str, params: &Value, at: u64) {
        let call = &params["toolCall"];
        let options = list(params, "options")
            .take(MOST_OPTIONS)
            .collect::<Vec<_>>();
        let item = self.item_of(chat, text(call, "toolCallId"), call, at);
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, call, &places);
        });
        let Some(tool) = chat.tool(&item).cloned() else {
            return;
        };
        let hears = |kind: &str| {
            let option = options.iter().find(|option| text(option, "kind") == kind)?;
            let chosen = json!({"outcome": "selected", "optionId": option.get("optionId")?});
            Some(json!({"outcome": chosen}))
        };
        let always = hears("allow_always").zip(AskAlways::rule(tool.target.clone(), false));
        let (hears_always, always) = always.unzip();
        let yes = [
            (ChatAnswer::Allow, hears("allow_once")),
            (ChatAnswer::Always, hears_always),
        ];
        let yes = yes
            .into_iter()
            .filter_map(|(answer, hears)| Some((answer, Reply::Hears(hears?))));
        let Some(body) = AskBody::permission(tool, command_line(call), always, String::new())
        else {
            // ACP cancels a request when the link has no decision for it.
            chat.change_tool(&item, |tool| tool.state = ToolState::Denied);
            return;
        };
        let stop = unanswered("session/request_permission");
        chat.ask(Ask {
            yes: yes.collect(),
            no: Some(hears("reject_once").unwrap_or_else(|| stop.clone())),
            stop: Some(stop),
            ..Ask::new(ask, "", Some(item), body)
        });
    }

    fn form(&self, chat: &mut Chat, ask: &str, params: &Value, at: u64) {
        let Some((questions, form)) = Form::antigravity(params) else {
            return;
        };
        let item = self
            .items
            .get(text(params, "toolCallId"))
            .cloned()
            .unwrap_or_else(|| {
                chat.push(
                    at,
                    ChatTool::new(ASK_QUESTION, ToolKind::Question, ToolState::Asking),
                )
            });
        chat.change_tool(&item, |tool| {
            tool.kind = ToolKind::Question;
            tool.target.clone_from(&questions[0].question);
        });
        let body = AskBody::Question { questions };
        chat.ask(Ask {
            fields: Some(Box::new(form)),
            no: Some(json!({"action": "decline"})),
            stop: Some(unanswered(FORM)),
            then: [ToolState::Running, ToolState::Stopped],
            ..Ask::new(ask, "", Some(item), body)
        });
    }

    /// The agent has answered this message.
    fn end_turn(&mut self, chat: &mut Chat, prompt: &str, result: Result<&Value, &Value>, at: u64) {
        if self.turn.as_ref().is_none_or(|turn| turn.prompt != prompt) {
            return;
        }
        if result.is_ok_and(|result| text(result, "stopReason") != "cancelled") {
            self.begin(chat, at);
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        if turn.handed.is_some() {
            chat.queue.take_back(prompt);
        }
        self.now = None;
        self.finish_writing(chat);
        let end = match result.map(|result| text(result, "stopReason")) {
            Ok("end_turn") => TurnEnd::Done,
            Ok("cancelled") => TurnEnd::Stopped,
            Ok("refusal") => TurnEnd::Refused,
            Ok(_) => TurnEnd::Failed,
            Err(_) if turn.stopped => TurnEnd::Stopped,
            Err(error) => {
                failed(chat, error, at);
                TurnEnd::Failed
            }
        };
        chat.finish_open(end == TurnEnd::Done, |_, tool| !tool.in_background());
        chat.push(
            at,
            ChatBody::Turn {
                end,
                ms: at.saturating_sub(turn.at),
            },
        );
        chat.close_asks(|_| true);
    }

    /// Changes a setting as this line says, whatever the agent offers.
    fn setting(&mut self, line: &str) -> bool {
        let (Some(conversation), Some((command, value))) =
            (self.conversation.as_deref(), changes(line))
        else {
            return false;
        };
        let option = match command {
            "/mode" if self.offers.unrestricted => return false,
            "/mode" => {
                let params = json!({"sessionId": conversation, "modeId": value});
                self.adjust("session/set_mode", params);
                return true;
            }
            "/model" => self.model_option(),
            _ => self.effort_option(),
        };
        let Some(option) = option else {
            return false;
        };
        let params = option_params(conversation, option, value);
        self.adjust(SET_OPTION, params);
        true
    }

    /// Hands the next message over, or runs the command that it is.
    fn send(&mut self, chat: &mut Chat) {
        while let (Some(conversation), Some(next)) = (self.conversation.clone(), chat.queue.next())
        {
            if self.turn.is_some() && slash(&next.said).is_some() {
                return;
            }
            let queued = next.shown.id.clone();
            match self.configuration(&next.said, next.literal) {
                Ok(None) => {
                    let (text, prompt, pictures) = self.prompt(next.said.clone(), &next.pictured);
                    let params = json!({"sessionId": conversation, "prompt": prompt});
                    self.prompted(chat, &queued, Handed { text, pictures });
                    self.calls
                        .ask("session/prompt", params, move |agent, chat, at, result| {
                            agent.end_turn(chat, &queued, result, at);
                        });
                    return;
                }
                Ok(Some((method, params))) => {
                    chat.queue.goes_out(&queued);
                    chat.give(&queued, ChatGiven::Turn);
                    self.calls
                        .ask(method, params, move |agent, chat, at, set| match set {
                            _ if !chat.queue.is_out(&queued) => {}
                            Ok(set) => {
                                agent.took(chat, set);
                                chat.ran(&queued, at);
                            }
                            Err(error) => {
                                let reason = words(error, "message")
                                    .unwrap_or_else(|| invalid_choice().to_string());
                                chat.queue.give_back(&queued, reason);
                            }
                        });
                    return;
                }
                Err(error) => chat.queue.give_back(&queued, error.to_string()),
            }
        }
    }

    /// The agent gets this message now. In a running turn it reads it at its next step.
    fn prompted(&mut self, chat: &mut Chat, queued: &str, handed: Handed) {
        if let Some(turn) = &mut self.turn {
            queued.clone_into(&mut turn.prompt);
            turn.handed = Some(handed);
            chat.queue.goes_out(queued);
            chat.give(queued, ChatGiven::Step);
        } else {
            let at = crate::identity::now_ms();
            self.turn = Some(Turn {
                at,
                stopped: false,
                prompt: queued.to_owned(),
                handed: Some(handed),
            });
            self.now = Some(ChatNow::Thinking);
            self.begin(chat, at);
        }
    }

    /// The person wrote in the terminal.
    fn typed(&mut self, chat: &mut Chat, line: &str) {
        if !line.is_empty() && changes(line).is_none() {
            chat.enqueue(line.to_owned().into(), None, Vec::new(), false);
        } else {
            self.setting(line);
        }
    }
}

impl Agent for Antigravity {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn apply(&mut self, chat: &mut Chat, event: &Value) {
        let at = number(event, "t");
        let kind = text(event, "k");
        if !chat.linked && !matches!(kind, "hello" | "end") {
            return;
        }
        match kind {
            "hello" => self.hello(chat, event, at),
            "note" => self.note(chat, event, at),
            "request" => self.request(chat, event, at),
            "reply" => {
                if let Some(then) = self.calls.answered(event) {
                    then(self, chat, at, outcome(event));
                }
            }
            "typed" => self.typed(chat, text(event, "text").trim()),
            "usage" if self.conversation.is_some() => {
                let now = crate::identity::now_ms();
                let plan = crate::agents::antigravity_plan(&event["usage"], at, now);
                self.plan = plan.map(Arc::new);
                self.show_options(chat);
            }
            "interrupt" => {
                self.cancel(chat);
                chat.close_asks(|_| true);
            }
            "end" => self.lost(chat),
            _ => {}
        }
    }

    fn lost(&mut self, chat: &mut Chat) {
        self.calls.clear();
        self.clear_plan(chat);
        self.turn = None;
        self.now = None;
        self.writing = None;
        self.told = None;
        chat.leave();
    }

    fn does(&self) -> Doing {
        if self.turn.is_some() {
            Doing::Works(self.now.clone())
        } else {
            Doing::Rests
        }
    }

    fn conversation(&self) -> Option<&str> {
        self.conversation.as_deref()
    }

    fn works_in(&self) -> TerminalFace {
        TerminalFace::Chat
    }

    fn plan(&self) -> Option<Arc<GroupedPlan>> {
        self.plan.clone()
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, Text> {
        self.configuration(text, literal)?;
        Ok(if slash(text).is_some() {
            Route::Command
        } else {
            Route::Message
        })
    }

    fn commands(&mut self, chat: &mut Chat) -> Vec<Value> {
        let steers = self.turn.as_ref().is_none_or(|turn| !turn.stopped);
        if steers && !self.starting && chat.asks.is_empty() && !chat.queue.any_out() {
            self.send(chat);
        }
        self.calls.take()
    }

    fn stop(&mut self, chat: &mut Chat) -> Option<Value> {
        self.cancel(chat);
        chat.refuse_asks();
        None
    }

    fn change(&mut self, line: &str) -> Vec<Value> {
        if self.setting(line) {
            self.calls.take()
        } else {
            Vec::new()
        }
    }
}

/// A call that changes how the agent works.
type Change = (&'static str, Value);

fn option_params(conversation: &str, option: &Value, value: &str) -> Value {
    json!({"sessionId": conversation, "configId": text(option, "id"), "value": value})
}

fn invalid_choice() -> Text {
    text!("Choose one of the values offered by this agent.")
}

/// Whether the agent can open the conversation again that it was started with, if any.
pub(super) fn can_reopen(hello: &Value) -> bool {
    text(&hello["start"], "resume").is_empty()
        || hello.pointer("/started/agentCapabilities/loadSession") == Some(&json!(true))
}

pub(super) fn cannot_reopen() -> Text {
    text!("Antigravity CLI could not reopen this conversation.")
}

pub(super) fn is_signed_out(error: &Value) -> bool {
    error["code"] == SIGNED_OUT
}

fn failed(chat: &mut Chat, error: &Value, at: u64) {
    let detail = error.pointer("/data/message").unwrap_or(&error["data"]);
    let note = failed_note(text(error, "message"), detail.as_str().unwrap_or_default());
    chat.push(at, note);
}

fn list_of(entries: &Value, key: &str) -> Vec<String> {
    entries
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(|entry| {
            if key.is_empty() {
                entry
                    .as_str()
                    .map(|text| start_of(text, MOST_TARGET).to_owned())
            } else {
                words(entry, key)
            }
        })
        .collect()
}

fn changes(line: &str) -> Option<(&str, &str)> {
    let (command, value) = line.trim().split_once(' ')?;
    let value = value.trim();
    (matches!(command, "/model" | "/effort" | "/mode") && !value.is_empty())
        .then_some((command, value))
}

fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    list(option, "options").flat_map(|entry| {
        if entry.get("value").is_some() {
            std::slice::from_ref(entry)
        } else {
            entry["options"].as_array().map_or(&[][..], Vec::as_slice)
        }
    })
}

fn offers(option: &Value, value: &str) -> bool {
    choices(option).any(|entry| text(entry, "value") == value)
}

pub(super) fn unanswered(method: &str) -> Value {
    if method == FORM {
        json!({"action": "cancel"})
    } else {
        json!({"outcome": {"outcome": "cancelled"}})
    }
}

fn image(file: &str) -> Option<Value> {
    let picture = Picture::new(std::fs::read(file).ok()?.into()).ok()?;
    Some(json!({
        "type": "image",
        "mimeType": picture.format.media_type(),
        "data": crate::canvas::BASE64.encode(&picture.bytes),
    }))
}

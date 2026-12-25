//! What every agent's translation can do, and the small pieces that all of them use.

use std::sync::Arc;

use serde_json::Value;

use super::{
    MOST_OPTIONS, MOST_OUTPUT, MOST_TARGET, MOST_TASKS, MOST_TEXT,
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    cut::{ends_of, start_of},
    mention::Message,
    state::{Chat, Doing},
};
use crate::{
    agents::{AgentSettings, GroupedPlan, SessionFace},
    chat::{
        MOST_MESSAGE,
        facts::{ChatCommand, ChatControl, ChatFacts},
        items::{ChatBody, ChatNote, ChatPerson, ChatPicture, ChatSource},
        questions::{ChatAnswer, ChatOption, ChatQuestion},
        steps::{ChatTask, TaskState, ToolDetail},
    },
    files::MOST_MESSAGE_FILES,
};

const MOST_VALUES: usize = 16;
const MOST_VALUE: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Message,
    Command,
    Terminal,
}

/// What the session hears of the agent in its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatAgent {
    pub face: SessionFace,
    pub helpers: u8,
    pub runs: Option<AgentRuns>,
    pub plan: Option<Arc<GroupedPlan>>,
    /// It rests, and its chat shows a question that its program does not report.
    pub asks: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentRuns {
    pub agent: crate::agents::Agent,
    pub settings: AgentSettings,
}

/// The translation of an agent's words into its chat, and of what people do there into words for it.
pub(super) trait Agent: Send {
    fn name(&self) -> &'static str;

    /// Takes what the link of the agent reports.
    fn apply(&mut self, chat: &mut Chat, event: &Value);

    /// The agent is gone, for now or for good.
    fn lost(&mut self, chat: &mut Chat);

    /// The link is heard again.
    fn back(&mut self, _chat: &mut Chat) {}

    /// Another link reports for the agent from here on.
    fn relinked(&mut self) {}

    fn does(&self) -> Doing;

    fn can_show_chat(&self) -> bool {
        true
    }

    fn route(&self, text: &str, literal: bool) -> Result<Route, crate::text::Text> {
        Ok(if !literal && is_command(text) {
            Route::Command
        } else {
            Route::Message
        })
    }

    /// What goes to the agent now.
    fn commands(&mut self, chat: &mut Chat) -> Vec<Value>;

    /// Stops the turn. Gives the command for it, unless the answer to a question does it.
    fn stop(&mut self, chat: &mut Chat) -> Option<Value>;

    /// Whether an Escape in the terminal closes what this command opened there.
    fn closes(&mut self, _chat: &mut Chat, _queued: &str) -> bool {
        false
    }

    /// Whether its terminal still shows a question that got its answer in the chat.
    fn leaves_question(&mut self, _chat: &Chat) -> bool {
        false
    }

    /// What goes to the agent for a line that changes how it works. Nothing when only its terminal
    /// takes that line.
    fn change(&mut self, _line: &str) -> Vec<Value> {
        Vec::new()
    }

    fn settings(&mut self, _chat: &mut Chat) -> Option<Value> {
        None
    }

    fn set(&mut self, _chat: &mut Chat, _key: &str, _value: &str) -> Option<Value> {
        None
    }

    fn conversation(&self) -> Option<&str> {
        None
    }

    fn works_in(&self) -> SessionFace {
        SessionFace::Terminal
    }

    /// The model, the effort, the size of the context and the permissions that it runs with, as far
    /// as it says so.
    fn runs(&self, _facts: &ChatFacts) -> AgentSettings {
        AgentSettings::default()
    }

    fn plan(&self) -> Option<std::sync::Arc<crate::agents::GroupedPlan>> {
        None
    }
}

pub(super) fn named(name: &str) -> Option<Box<dyn Agent>> {
    match name {
        Claude::NAME => Some(Box::new(Claude::default())),
        Codex::NAME => Some(Box::new(Codex::default())),
        Copilot::NAME => Some(Box::new(Copilot::default())),
        Antigravity::NAME => Some(Box::new(Antigravity::default())),
        _ => None,
    }
}

/// The words that a person gave with a refusal.
pub(super) fn refusal_words(answer: &ChatAnswer) -> Option<&str> {
    match answer {
        ChatAnswer::Deny { text } => text
            .as_deref()
            .map(str::trim)
            .filter(|words| !words.is_empty()),
        _ => None,
    }
}

pub(super) fn answers_all(answers: &[Vec<String>], questions: usize) -> bool {
    answers.len() == questions
        && answers
            .iter()
            .all(|answer| answer.iter().any(|part| !part.trim().is_empty()))
}

pub(super) fn ask_name(request: &Value) -> Option<String> {
    match request {
        Value::Number(number) => Some(format!("r{number}")),
        Value::String(name) if !name.is_empty() => Some(format!("s{name}")),
        _ => None,
    }
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub(super) fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or_default()
}

pub(super) fn words(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key))
        .filter(|words| !words.is_empty())
        .map(|words| start_of(words, MOST_TARGET).to_owned())
}

pub(super) fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    value[key].as_array().into_iter().flatten()
}

/// The parts of a list that are of one type.
pub(super) fn parts<'a>(
    value: &'a Value,
    key: &str,
    kind: &'static str,
) -> impl Iterator<Item = &'a Value> + use<'a> {
    list(value, key).filter(move |part| text(part, "type") == kind)
}

/// What the texts among these parts say.
pub(super) fn said_in(value: &Value, key: &str) -> String {
    let said = parts(value, key, "text").map(|part| text(part, "text"));
    said.collect::<Vec<_>>().join("\n")
}

/// The steps of a plan.
pub(super) fn tasks<'a>(steps: impl Iterator<Item = &'a Value>, key: &str) -> Vec<ChatTask> {
    let steps = steps.take(MOST_TASKS).map(|step| ChatTask {
        text: start_of(text(step, key), MOST_TARGET).to_owned(),
        state: match text(step, "status") {
            "completed" | "done" => TaskState::Done,
            "inProgress" | "in_progress" => TaskState::Working,
            _ => TaskState::Pending,
        },
    });
    steps.collect()
}

pub(super) fn person(said: &str, by: Option<ChatPerson>) -> ChatBody {
    pictured(said, by, Vec::new())
}

pub(super) fn pictured(said: &str, by: Option<ChatPerson>, pictures: Vec<ChatPicture>) -> ChatBody {
    let heard = Message::heard(said, by.is_none());
    ChatBody::Person {
        text: ends_of(&heard.words, MOST_MESSAGE),
        by,
        relay: heard.relay,
        mentions: heard.mentions,
        handoff: heard.handoff,
        pictures: heard
            .pictures
            .into_iter()
            .chain(pictures)
            .take(MOST_MESSAGE_FILES)
            .collect(),
        files: heard.files.into_iter().take(MOST_MESSAGE_FILES).collect(),
    }
}

pub(super) fn answer(words: &str, live: bool) -> ChatBody {
    ChatBody::Text {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

pub(super) fn reasoning(words: &str, live: bool) -> ChatBody {
    ChatBody::Reasoning {
        text: start_of(words, MOST_TEXT).to_owned(),
        live,
    }
}

pub(super) fn failed_note(error: &str, text: &str) -> ChatBody {
    let note = ChatNote::Failed {
        error: start_of(error, MOST_TARGET).to_owned(),
        text: start_of(text, MOST_TARGET).to_owned(),
    };
    note.into()
}

pub(super) fn native_command(name: &str) -> ChatCommand {
    ChatCommand {
        name: name.to_owned(),
        description: String::new(),
        origin: "builtin".to_owned(),
        hint: String::new(),
        opens: None,
        terminal: false,
    }
}

/// A command that the agent offers.
pub(super) fn offered(command: &Value) -> Option<ChatCommand> {
    let name = words(command, "name")?;
    Some(ChatCommand {
        opens: match name.as_str() {
            "model" | "effort" => Some(ChatControl::Model),
            "usage" | "context" => Some(ChatControl::Usage),
            _ => None,
        },
        description: start_of(text(command, "description"), MOST_TARGET).to_owned(),
        origin: words(command, "origin").unwrap_or_default(),
        hint: words(command, "hint").unwrap_or_default(),
        ..native_command(&name)
    })
}

pub(super) fn sources<'a>(entries: impl Iterator<Item = &'a Value>) -> Vec<ChatSource> {
    let mut sources = Vec::new();
    for entry in entries.take(64).filter(|entry| visible_content(entry)) {
        let address = text(entry, "url");
        let Some(url) = web_source(address) else {
            continue;
        };
        if sources
            .iter()
            .any(|known: &ChatSource| known.url == address)
        {
            continue;
        }
        let title = text(entry, "title").trim();
        let label = if title.is_empty() || title.chars().any(crate::text::is_hidden) {
            url.host_str().unwrap_or_default()
        } else {
            title
        };
        sources.push(ChatSource {
            label: start_of(label, MOST_TARGET).to_owned(),
            url: address.to_owned(),
        });
        if sources.len() == 16 {
            break;
        }
    }
    sources
}

pub(super) fn visible_content(block: &Value) -> bool {
    block
        .pointer("/annotations/audience")
        .is_none_or(|audience| {
            audience
                .as_array()
                .is_some_and(|roles| roles.iter().any(|role| role == "user"))
        })
}

/// Whether only the person is to see it, and not the agent.
pub(super) fn for_person(block: &Value) -> bool {
    let sees = |who: &str| list(&block["annotations"], "audience").any(|role| role == who);
    sees("user") && !sees("assistant")
}

/// Whether an address carries a secret.
fn private_address(url: &url::Url) -> bool {
    url.password().is_some()
        || url.query_pairs().any(|(key, _)| private_key(&key))
        || url.fragment().is_some_and(|fragment| {
            url::form_urlencoded::parse(fragment.as_bytes()).any(|(key, _)| private_key(&key))
        })
}

fn web_source(address: &str) -> Option<url::Url> {
    if address.len() > 2048 || address.contains(char::is_whitespace) || address.contains('\\') {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    (!private_address(&url)
        && crate::links::decide(address, Some("session host")).action
            == crate::links::LinkAction::Open)
        .then_some(url)
}

fn private_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "cookie",
        "private_key",
        "signature",
        "credential",
        "session",
        "authorization",
        "api_key",
        "apikey",
        "api-key",
    ]
    .iter()
    .any(|part| key.contains(part))
        || matches!(key.as_str(), "key" | "sig" | "auth" | "code")
}

/// Whether a text looks like it holds a secret or data. `address` says so of a web address in it.
fn private_text(text: &str, address: impl Fn(&str) -> bool) -> bool {
    text.lines().any(|line| {
        line.contains("-----BEGIN ")
            || line
                .split_once([':', '='])
                .is_some_and(|(key, _)| private_key(key.trim()))
    }) || text.split_whitespace().any(|word| {
        word.eq_ignore_ascii_case("bearer")
            || word.split_once(':').is_some_and(|(scheme, rest)| {
                scheme.eq_ignore_ascii_case("data") && rest.contains(',')
                    || (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                        && address(word)
            })
            || word.len() > 160
                && word
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(&c))
    })
}

pub(super) fn mcp_text(value: &str) -> &str {
    let text = start_of(value.trim(), MOST_OUTPUT);
    let data = |line: &str| line.trim_start().starts_with(['{', '[']);
    if text.lines().any(data) || private_text(text, |address| web_source(address).is_none()) {
        return "";
    }
    text
}

/// What a tool is called with, for the person who decides about it: a line for each value. The
/// values can be anything. So a long one is cut, one of several lines becomes one line, because it
/// would look like more values, and a secret only shows that it is there.
pub(super) fn called_with(arguments: &Value) -> String {
    let mut lines = Vec::new();
    values(arguments, "", &mut lines);
    let mut shown = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index == MOST_VALUES || shown.len() + line.len() > MOST_OUTPUT - 4 {
            shown.push('…');
            break;
        }
        shown.push_str(line);
        shown.push('\n');
    }
    shown.trim_end().to_owned()
}

fn values(value: &Value, name: &str, lines: &mut Vec<String>) {
    let within = |part: &str| {
        let part = one_line(part);
        if name.is_empty() {
            part
        } else {
            format!("{name}.{part}")
        }
    };
    let plain = |value: &Value| match value {
        Value::Null | Value::Object(_) | Value::Array(_) => None,
        Value::String(text) => Some(one_line(text)),
        number => Some(number.to_string()),
    };
    match value {
        _ if lines.len() > MOST_VALUES => {}
        Value::Object(fields) => {
            for (key, value) in fields {
                if private_key(key) {
                    lines.push(format!("{}: …", within(key)));
                } else {
                    values(value, &within(key), lines);
                }
            }
        }
        Value::Array(entries) if entries.iter().any(|entry| plain(entry).is_none()) => {
            for (index, entry) in entries.iter().enumerate() {
                values(entry, &within(&(index + 1).to_string()), lines);
            }
        }
        value => {
            let entries = value
                .as_array()
                .map_or(std::slice::from_ref(value), Vec::as_slice);
            let shown = entries.iter().filter_map(plain).collect::<Vec<_>>();
            if !shown.is_empty() {
                let shown = one_line(&shown.join(", "));
                lines.push(if name.is_empty() {
                    shown
                } else {
                    format!("{name}: {shown}")
                });
            }
        }
    }
}

fn one_line(text: &str) -> String {
    let private = |address: &str| url::Url::parse(address).is_ok_and(|url| private_address(&url));
    if private_text(text, private) {
        return "…".to_owned();
    }
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = words.replace(crate::text::is_hidden, "");
    match start_of(&line, MOST_VALUE) {
        cut if cut.len() < line.len() => format!("{cut}…"),
        _ => line,
    }
}

pub(super) fn mcp(server: &str, tool: &str, arguments: &Value) -> ToolDetail {
    // Arguments and results are arbitrary MCP payloads. Only project readable fields, never serialize them.
    let input = [
        "query", "pattern", "path", "filename", "owner", "repo", "name", "title", "url",
    ]
    .into_iter()
    .filter_map(|key| {
        let value = mcp_text(text(arguments, key));
        (!value.is_empty() && (key != "url" || web_source(value).is_some()))
            .then(|| format!("{key}: {}", start_of(value, MOST_TARGET)))
    })
    .collect::<Vec<_>>()
    .join("\n");
    ToolDetail::Mcp {
        server: start_of(mcp_text(server), MOST_TARGET).to_owned(),
        tool: start_of(mcp_text(tool), MOST_TARGET).to_owned(),
        input,
        output: String::new(),
        error: String::new(),
        ms: None,
    }
}

pub(super) fn writing(chat: &Chat) -> bool {
    let mut items = chat.this_turn();
    items.any(|item| matches!(item.body, ChatBody::Text { live: true, .. }))
}

pub(super) fn question(question: &Value, multiple: bool) -> ChatQuestion {
    ChatQuestion {
        question: start_of(text(question, "question"), MOST_TARGET * 2).to_owned(),
        header: start_of(text(question, "header"), MOST_TARGET).to_owned(),
        options: list(question, "options")
            .take(MOST_OPTIONS)
            .map(|option| ChatOption {
                label: start_of(text(option, "label"), MOST_TARGET).to_owned(),
                description: start_of(text(option, "description"), MOST_TARGET * 2).to_owned(),
            })
            .collect(),
        multiple,
        optional: false,
    }
}

pub(super) fn slash(text: &str) -> Option<(&str, &str)> {
    let line = text.trim().strip_prefix('/')?;
    let (name, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (!name.is_empty() && !name.contains(['/', '\\'])).then(|| (name, args.trim_start()))
}

pub(super) fn is_command(text: &str) -> bool {
    slash(text).is_some()
}

pub(super) fn plan_command(text: &str) -> Option<&str> {
    let ("plan", args) = slash(text)? else {
        return None;
    };
    Some(args)
}

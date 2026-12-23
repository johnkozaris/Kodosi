use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{
    ChatAnswer, ChatBody, ChatCommand, ChatControl, ChatFacts, ChatNote, ChatOption, ChatPerson,
    ChatPicture, ChatQuestion, ChatSource, ChatTask, MOST_CALLS, MOST_OPTIONS, MOST_OUTPUT,
    MOST_TARGET, MOST_TASKS, MOST_TEXT, TaskState, ToolDetail,
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    mention::Message,
    state::{Chat, Doing, ends_of, start_of},
};
use crate::terminal::{MOST_MESSAGE_FILES, TerminalFace};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Message,
    Command,
    Terminal,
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

    fn works_in(&self) -> TerminalFace {
        TerminalFace::Terminal
    }

    fn runs<'a>(&'a self, _facts: &'a ChatFacts) -> Option<(&'a str, Option<&'a str>)> {
        None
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
        text: ends_of(&heard.words, MOST_TEXT),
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
        let label = if title.is_empty() || title.chars().any(crate::links::is_hidden) {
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

fn web_source(address: &str) -> Option<url::Url> {
    if address.len() > 2048 || address.contains(char::is_whitespace) || address.contains('\\') {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let private = url.query_pairs().any(|(key, _)| private_key(&key))
        || url.fragment().is_some_and(|fragment| {
            url::form_urlencoded::parse(fragment.as_bytes()).any(|(key, _)| private_key(&key))
        });
    (!private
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

pub(super) fn mcp_text(value: &str) -> &str {
    let text = start_of(value.trim(), MOST_OUTPUT);
    if text.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with(['{', '['])
            || line.contains("-----BEGIN ")
            || line
                .split_once([':', '='])
                .is_some_and(|(key, _)| private_key(key.trim()))
    }) || text.split_whitespace().any(|word| {
        word.eq_ignore_ascii_case("bearer")
            || word.split_once(':').is_some_and(|(scheme, rest)| {
                scheme.eq_ignore_ascii_case("data") && rest.contains(',')
                    || (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
                        && web_source(word).is_none()
            })
            || word.len() > 160
                && word
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(&c))
    }) {
        return "";
    }
    text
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

/// The items that show what an agent has a name for, such as a message, a thought or a call.
#[derive(Default)]
pub(super) struct Items(HashMap<String, String>);

impl Items {
    pub(super) fn get(&self, name: &str) -> Option<&String> {
        self.0.get(name)
    }

    pub(super) fn knows(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }

    pub(super) fn name_of(&self, item: &str) -> Option<&String> {
        let mut names = self.iter();
        names
            .find(|(_, shown)| *shown == item)
            .map(|(name, _)| name)
    }

    pub(super) fn remember(&mut self, chat: &Chat, name: &str, item: String) {
        if !is_name(name) {
            return;
        }
        if self.0.len() >= MOST_CALLS {
            let shown = chat.items().iter().map(|item| item.id.as_str());
            let shown = shown.collect::<HashSet<_>>();
            self.0.retain(|_, item| shown.contains(item.as_str()));
        }
        self.0.insert(name.to_owned(), item);
    }

    pub(super) fn adopt(&mut self, chat: &Chat, earlier: Self) {
        for (name, item) in earlier.0 {
            self.remember(chat, &name, item);
        }
    }

    pub(super) fn show(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        body: impl Into<ChatBody>,
    ) -> String {
        let item = chat.push(at, body);
        self.remember(chat, name, item.clone());
        item
    }

    /// Shows more words of a text. `false` when it is over.
    pub(super) fn grow(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        more: &str,
        body: fn(&str, bool) -> ChatBody,
    ) -> bool {
        let Some(item) = self.get(name) else {
            let new = is_name(name);
            if new {
                self.show(chat, name, at, body(more, true));
            }
            return new;
        };
        let grows = matches!(
            chat.body(item),
            Some(ChatBody::Text { live: true, .. } | ChatBody::Reasoning { live: true, .. })
        );
        if grows {
            chat.grow(item, more);
        }
        grows
    }

    /// Ends a text. The agent can say it once more as a whole.
    pub(super) fn finish(
        &mut self,
        chat: &mut Chat,
        name: &str,
        at: u64,
        whole: &str,
        body: fn(&str, bool) -> ChatBody,
    ) {
        match self.get(name) {
            Some(item) if whole.is_empty() => chat.finish_text(item),
            Some(item) => chat.put(item, body(whole, false)),
            None if whole.is_empty() => {}
            None => {
                self.show(chat, name, at, body(whole, false));
            }
        }
    }

    /// Takes a text back, also when it comes later.
    pub(super) fn retract(&mut self, chat: &mut Chat, name: &str) {
        let Some(item) = self.get(name) else {
            return self.remember(chat, name, String::new());
        };
        if matches!(
            chat.body(item),
            Some(ChatBody::Text { .. } | ChatBody::Reasoning { .. })
        ) {
            chat.remove(item);
        }
    }
}

pub(super) fn is_name(name: &str) -> bool {
    (1..=MOST_TARGET).contains(&name.len())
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

const SEPARATORS: [char; 2] = ['/', '\\'];

pub(super) struct Places {
    folder: Option<String>,
    home: Option<String>,
}

impl Places {
    pub(super) fn of(chat: &Chat) -> Self {
        Self {
            folder: chat.facts().folder.clone(),
            home: chat.home().map(str::to_owned),
        }
    }

    fn folder(&self) -> Option<Place<'_>> {
        self.place(self.folder.as_deref()?, None)
    }

    pub(super) fn display_path(&self, path: &str) -> Option<String> {
        let folder = self.folder();
        if let Some(base) = &folder
            && let Some(file) = self.place(path, None)
            && file.is_in(base)
            && file.names.len() > base.names.len()
        {
            return Some(file.names[base.names.len()..].join("/"));
        }
        let windows = rooted(path)
            .map(|(root, _)| root != "/")
            .unwrap_or_else(|| folder.is_some_and(|base| base.start != "/"));
        (windows && path.contains('\\')).then(|| path.replace('\\', "/"))
    }

    pub(super) fn file(&self, path: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        let folder = self.folder();
        let Some(file) = self.place(path, folder.clone()) else {
            return path.to_owned();
        };
        if folder.is_some_and(|folder| file.is_in(&folder)) {
            return file
                .names
                .last()
                .map_or_else(|| path.to_owned(), |name| (*name).to_owned());
        }
        let separator = if path.contains('\\') { "\\" } else { "/" };
        match self.home().filter(|home| file.is_in(home)) {
            Some(home) => std::iter::once("~")
                .chain(file.names[home.names.len()..].iter().copied())
                .collect::<Vec<_>>()
                .join(separator),
            None => file.shown(separator),
        }
    }

    fn home(&self) -> Option<Place<'_>> {
        let (start, rest) = rooted(self.home.as_deref()?)?;
        Some(Place::at(start).along(rest))
    }

    fn place<'a>(&'a self, path: &'a str, from: Option<Place<'a>>) -> Option<Place<'a>> {
        if is_home(path) {
            return Some(self.home()?.along(&path[1..]));
        }
        match rooted(path) {
            Some((start, rest)) => Some(Place::at(start).along(rest)),
            None => Some(from?.along(path)),
        }
    }
}

fn is_home(path: &str) -> bool {
    path.strip_prefix('~')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(SEPARATORS))
}

fn rooted(path: &str) -> Option<(&str, &str)> {
    let bytes = path.as_bytes();
    if path.starts_with(r"\\") {
        Some(path.split_at(2))
    } else if path.starts_with(SEPARATORS) {
        Some(path.split_at(1))
    } else if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(path.split_at(2))
    } else {
        None
    }
}

#[derive(Clone)]
struct Place<'a> {
    start: &'a str,
    names: Vec<&'a str>,
}

impl<'a> Place<'a> {
    const fn at(start: &'a str) -> Self {
        Self {
            start,
            names: Vec::new(),
        }
    }

    fn along(mut self, path: &'a str) -> Self {
        for name in path.split(SEPARATORS) {
            match name {
                "" | "." => {}
                ".." => {
                    self.names.pop();
                }
                name => self.names.push(name),
            }
        }
        self
    }

    fn is_in(&self, folder: &Place<'_>) -> bool {
        let windows = self.start != "/";
        let same = |one: &str, other: &str| {
            if windows {
                one.to_lowercase() == other.to_lowercase()
            } else {
                one == other
            }
        };
        same(self.start, folder.start)
            && self.names.len() >= folder.names.len()
            && self
                .names
                .iter()
                .zip(&folder.names)
                .all(|(name, folder)| same(name, folder))
    }

    fn shown(&self, separator: &str) -> String {
        let names = self.names.join(separator);
        if self.start.ends_with(SEPARATORS) {
            format!("{}{names}", self.start)
        } else {
            format!("{}{separator}{names}", self.start)
        }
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

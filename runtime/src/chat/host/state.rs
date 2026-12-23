//! What the chat of a session shows, and what its viewers know of it.

mod history;
mod news;
mod retention;

use std::collections::{HashMap, HashSet};

use super::{
    ChatBody, ChatChild, ChatClip, ChatCommand, ChatFacts, ChatGiven, ChatHelper, ChatItem,
    ChatNote, ChatNow, ChatPeer, ChatPerson, ChatPicture, ChatSetting, ChatSnapshot, ChatSource,
    ChatState, ChatTask, ChatTool, FileChange, MOST_COMMANDS, MOST_MESSAGE, MOST_OUTPUT,
    MOST_SETTINGS, MOST_TARGET, MOST_TASKS, MOST_TEXT, ToolDetail, ToolKind, ToolState,
    agent::Places,
    asks::Asks,
    mention::{Message, picture},
    queue::{Queue, Waiting},
};
use news::News;

const MOST_SIZES: usize = 1024;

/// What an agent does, as far as its chat shows it.
#[derive(Default)]
pub(super) enum Doing {
    #[default]
    Away,
    Rests,
    Works(Option<ChatNow>),
}

#[derive(Default)]
pub(super) struct Chat {
    destination: String,
    /// Another conversation has another number. The same one can get another destination.
    pub(super) conversation: u64,
    /// The agent is there.
    pub(super) linked: bool,
    doing: Doing,
    /// The first revision that shows this turn.
    turn_since: u64,
    facts: ChatFacts,
    items: Vec<ChatItem>,
    pub(super) asks: Asks,
    pub(super) queue: Queue,
    tasks: Vec<ChatTask>,
    commands: Vec<ChatCommand>,
    pub(super) settings: Vec<ChatSetting>,
    pub(super) peers: Vec<ChatPeer>,
    /// Words left the chat because it is full, so older ones have no room either.
    pub(super) dialogue_full: bool,
    // Only used while projecting history: (position among retained rows, position in the live chat).
    gaps: Vec<(usize, usize)>,
    made: u64,
    home: Option<String>,
    sizes: HashMap<String, (u32, u32)>,
    /// The chat as its viewers know it. Of the items it only knows what is new to them.
    told: ChatSnapshot,
    news: HashMap<String, News>,
    gone: Vec<String>,
}

impl ChatBody {
    fn pictures_mut(&mut self) -> Option<&mut Vec<ChatPicture>> {
        match self {
            Self::Person { pictures, .. } | Self::Pictures { pictures, .. } => Some(pictures),
            Self::Tool { tool } => Some(&mut tool.pictures),
            _ => None,
        }
    }
}

impl From<ChatTool> for ChatBody {
    fn from(tool: ChatTool) -> Self {
        let tool = Box::new(tool);
        Self::Tool { tool }
    }
}

impl From<ChatNote> for ChatBody {
    fn from(note: ChatNote) -> Self {
        Self::Note { note }
    }
}

impl ChatTool {
    pub(super) fn new(name: &str, kind: ToolKind, state: ToolState) -> Self {
        Self {
            name: start_of(name, MOST_TARGET).to_owned(),
            kind,
            state,
            target: String::new(),
            detail: None,
            pictures: Vec::new(),
            picture_target: String::new(),
            words: None,
            caption: None,
        }
    }

    pub(super) fn in_background(&self) -> bool {
        matches!(
            self.detail,
            Some(ToolDetail::Command {
                background: true,
                ..
            })
        )
    }

    fn end_turn(&mut self, commands_continue: bool) {
        if let Some(ToolDetail::Command { background, .. }) = &mut self.detail {
            *background = commands_continue && self.state == ToolState::Running;
            if *background {
                return;
            }
        }
        self.state = ToolState::Stopped;
    }
}

impl Chat {
    pub(super) fn at_home(home: Option<String>) -> Self {
        let destination = uuid::Uuid::now_v7().to_string();
        Self {
            told: ChatSnapshot {
                destination: destination.clone(),
                ..ChatSnapshot::default()
            },
            destination,
            home,
            ..Self::default()
        }
    }

    pub(super) fn home(&self) -> Option<&str> {
        self.home.as_deref()
    }

    pub(super) fn destination(&self) -> &str {
        &self.destination
    }

    pub(super) fn items(&self) -> &[ChatItem] {
        &self.items
    }

    /// The items of the turn that runs, or that ran last, from its end.
    pub(super) fn this_turn(&self) -> impl Iterator<Item = &ChatItem> {
        let items = self.items.iter().rev();
        items.take_while(|item| !matches!(item.body, ChatBody::Turn { .. }))
    }

    /// The items for which `is` holds, by their names.
    pub(super) fn those(&self, mut is: impl FnMut(&ChatItem) -> bool) -> Vec<String> {
        let those = self.items.iter().filter(|item| is(item));
        those.map(|item| item.id.clone()).collect()
    }

    pub(super) fn body(&self, id: &str) -> Option<&ChatBody> {
        let item = self.items.iter().rev().find(|item| item.id == id);
        item.map(|item| &item.body)
    }

    pub(super) fn tool(&self, id: &str) -> Option<&ChatTool> {
        match self.body(id)? {
            ChatBody::Tool { tool } => Some(tool),
            _ => None,
        }
    }

    pub(super) fn push(&mut self, at: u64, body: impl Into<ChatBody>) -> String {
        self.made += 1;
        let id = format!("i{}", self.made);
        self.push_named(id.clone(), at, body.into());
        id
    }

    fn push_named(&mut self, id: String, at: u64, body: ChatBody) {
        if matches!(body, ChatBody::Turn { .. }) {
            self.turn_since = self.told.revision + 1;
        }
        let body = self.sized(body);
        self.news.insert(id.clone(), News::New);
        self.items.push(ChatItem { id, at, body });
    }

    pub(super) fn put(&mut self, id: &str, body: impl Into<ChatBody>) {
        let body = self.sized(body.into());
        let item = self.items.iter_mut().rev().find(|item| item.id == id);
        if let Some(item) = item.filter(|item| item.body != body) {
            item.body = body;
            self.changed(id);
        }
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut ChatBody)) {
        if let Some(mut body) = self.body(id).cloned() {
            change(&mut body);
            self.put(id, body);
        }
    }

    pub(super) fn change_tool(&mut self, id: &str, change: impl FnOnce(&mut ChatTool)) {
        self.change(id, |body| {
            if let ChatBody::Tool { tool } = body {
                change(tool);
            }
        });
    }

    pub(super) fn change_children(&mut self, change: impl Fn(&mut ChatChild)) {
        let parents = self.those(|item| match &item.body {
            ChatBody::Tool { tool } => matches!(tool.detail, Some(ToolDetail::Agent { .. })),
            _ => false,
        });
        for parent in parents {
            self.change_tool(&parent, |tool| {
                if let Some(ToolDetail::Agent { children, .. }) = &mut tool.detail {
                    children.iter_mut().for_each(&change);
                }
            });
        }
    }

    pub(super) fn mcp_progress(&mut self, id: &str, message: &str) {
        let progress = super::agent::mcp_text(message);
        self.change_tool(id, |tool| {
            if tool.state.is_open()
                && !progress.is_empty()
                && let Some(ToolDetail::Mcp { output, .. }) = &mut tool.detail
            {
                progress.clone_into(output);
            }
        });
    }

    pub(super) fn fill_picture(&mut self, id: &str, index: usize, picture: &ChatPicture) {
        self.change(id, |body| {
            let slot = body
                .pictures_mut()
                .and_then(|pictures| pictures.get_mut(index));
            if let Some(slot) = slot.filter(|slot| slot.name.is_empty()) {
                slot.clone_from(picture);
            }
        });
    }

    /// Adds words to a text, or to a plan or what a command prints while they are open.
    pub(super) fn grow(&mut self, id: &str, more: &str) {
        let Some(item) = self.items.iter_mut().rev().find(|item| item.id == id) else {
            return;
        };
        let (more, cut) = match &mut item.body {
            ChatBody::Text { text, .. } | ChatBody::Reasoning { text, .. } => {
                (append(text, more), None)
            }
            ChatBody::Tool { tool } if tool.state.is_open() => match &mut tool.detail {
                Some(ToolDetail::Plan { text }) => (append(text, more), None),
                Some(ToolDetail::Command { output, .. }) if !more.is_empty() => {
                    let clip = append_output(output, more);
                    (more, Some((output.as_str(), clip)))
                }
                _ => return,
            },
            _ => return,
        };
        if !more.is_empty() {
            News::grow(&mut self.news, id, more, cut);
        }
    }

    pub(super) fn finish_text(&mut self, id: &str) {
        self.change(id, |body| {
            if let ChatBody::Text { live, .. } | ChatBody::Reasoning { live, .. } = body {
                *live = false;
            }
        });
    }

    /// Ends the words that still grow, and the open steps that `ends` picks. A command can go on
    /// in the background.
    pub(super) fn finish_open(
        &mut self,
        commands_continue: bool,
        mut ends: impl FnMut(&str, &ChatTool) -> bool,
    ) {
        let open = self.those(|item| match &item.body {
            ChatBody::Text { live, .. } | ChatBody::Reasoning { live, .. } => *live,
            ChatBody::Tool { tool } => tool.state.is_open() && ends(&item.id, tool),
            _ => false,
        });
        for id in open {
            self.finish_text(&id);
            self.change_tool(&id, |tool| tool.end_turn(commands_continue));
        }
    }

    fn sources_id(parent: &str) -> String {
        format!("{parent}:sources")
    }

    pub(super) fn set_sources(&mut self, parent: &str, at: u64, sources: Vec<ChatSource>) {
        let Some(index) = self.items.iter().rposition(|item| item.id == parent) else {
            return;
        };
        if sources.is_empty() {
            return;
        }
        let id = Self::sources_id(parent);
        let body = ChatBody::Sources { sources };
        let next = index + 1;
        if self.items.get(next).is_some_and(|item| item.id == id) {
            self.put(&id, body);
            return;
        }
        for (start, _) in &mut self.gaps {
            *start += usize::from(*start > index);
        }
        self.news.insert(id.clone(), News::New);
        self.items.insert(next, ChatItem { id, at, body });
    }

    pub(super) fn remove(&mut self, id: &str) {
        let sources = Self::sources_id(id);
        let items = self.items.iter().enumerate();
        let gone = items.filter(|(_, item)| item.id == id || item.id == sources);
        let gone = gone.map(|(index, _)| index).collect::<Vec<_>>();
        self.drop_items(&gone);
    }

    /// Shows another conversation, or the same one from its start.
    pub(super) fn reset(&mut self) {
        self.destination = uuid::Uuid::now_v7().to_string();
        self.turn_since = self.told.revision + 1;
        self.items.clear();
        self.gaps.clear();
        self.news.clear();
        self.gone.clear();
        self.dialogue_full = false;
        self.asks = Asks::default();
        self.tasks.clear();
        self.queue.take_back_all();
    }

    /// Another conversation takes the place of this one, and what waits is not for it.
    pub(super) fn return_messages(&mut self) {
        self.conversation += 1;
        self.queue.give_back_all();
    }

    /// The agent is gone, and with it everything that ran.
    pub(super) fn leave(&mut self) {
        self.linked = false;
        self.queue.lose();
        self.change_children(|child| {
            if child.state.is_open() {
                child.state = ToolState::Stopped;
            }
        });
        self.finish_open(false, |_, _| true);
        self.close_asks(|_| true);
    }

    pub(super) fn enqueue(
        &mut self,
        message: Message,
        by: Option<ChatPerson>,
        pictured: Vec<String>,
        literal: bool,
    ) -> Option<String> {
        let mut waiting = Waiting::new(message, by, literal);
        let pictures = pictured.iter();
        waiting.shown.pictures = pictures
            .map(|path| self.sized_picture(picture(path)))
            .collect();
        waiting.pictured = pictured;
        self.queue.add(waiting)
    }

    /// Has the agent hear these words of a person as the next message.
    pub(super) fn say_next(&mut self, words: &str, by: &ChatPerson) -> bool {
        let fits = !words.trim().is_empty() && words.len() <= MOST_MESSAGE;
        if fits {
            let message = words.to_owned().into();
            self.queue
                .add_first(Waiting::new(message, Some(by.clone()), true));
        }
        fits
    }

    /// The agent has a message, and reads it at its next step or in the next turn.
    pub(super) fn give(&mut self, id: &str, given: ChatGiven) {
        let starts = given == ChatGiven::Turn && self.state() == ChatState::Idle;
        self.queue.give(id, given, starts);
    }

    /// The agent read a message, which becomes part of the conversation under its own name.
    pub(super) fn read(
        &mut self,
        id: &str,
        at: u64,
        body: impl FnOnce(Option<ChatPerson>) -> ChatBody,
    ) {
        let message = self.queue.remove(id);
        let body = body(message.and_then(|message| message.shown.by));
        self.push_named(id.to_owned(), at, body);
    }

    /// The agent ran a command, which becomes part of the conversation as it was written.
    pub(super) fn ran(&mut self, id: &str, at: u64) {
        if let Some(command) = self.queue.remove(id) {
            let body = super::agent::person(&command.said, command.shown.by);
            self.push_named(command.shown.id, at, body);
        }
    }

    /// Remembers the size of a picture that a person sent. The agent only tells its name.
    pub(super) fn know_size(&mut self, name: String, size: (u32, u32)) {
        if self.sizes.len() >= MOST_SIZES {
            self.sizes.clear();
        }
        self.sizes.insert(name, size);
    }

    fn sized_picture(&self, picture: ChatPicture) -> ChatPicture {
        match self.sizes.get(&picture.name) {
            Some(&(width, height)) if picture.width == 0 && picture.height == 0 => ChatPicture {
                width,
                height,
                ..picture
            },
            _ => picture,
        }
    }

    /// Adds what only this computer can say about an item: its words, the sizes of its pictures
    /// and where its files are.
    fn sized(&self, mut body: ChatBody) -> ChatBody {
        if let ChatBody::Tool { tool } = &mut body {
            let same =
                |file: &FileChange| file.added == 0 && file.removed == 0 && file.lines.is_empty();
            if let Some(ToolDetail::Change { files }) = &mut tool.detail {
                if tool.state == ToolState::Done
                    && !tool.picture_target.is_empty()
                    && matches!(files.as_slice(), [file] if same(file))
                {
                    tool.detail = None;
                } else {
                    let places = Places::of(self);
                    for file in files {
                        file.display = places.display_path(&file.path);
                    }
                }
            }
            tool.say();
        }
        for picture in body.pictures_mut().into_iter().flatten() {
            *picture = self.sized_picture(std::mem::take(picture));
        }
        body
    }

    pub(super) fn set_tasks(&mut self, tasks: impl Iterator<Item = ChatTask>) {
        let tasks = tasks.take(MOST_TASKS).map(|task| ChatTask {
            text: start_of(&task.text, MOST_TARGET).to_owned(),
            ..task
        });
        self.tasks = tasks.collect();
    }

    pub(super) fn set_commands(&mut self, commands: impl IntoIterator<Item = ChatCommand>) {
        self.commands = ChatCommand::catalog(commands);
    }

    pub(super) fn set_settings(&mut self, settings: impl IntoIterator<Item = ChatSetting>) {
        let known = std::mem::take(&mut self.settings);
        let settings = settings.into_iter().take(MOST_SETTINGS).map(|setting| {
            let known = known.iter().find(|known| known.key == setting.key);
            ChatSetting {
                refusal: known.and_then(|known| known.refusal.clone()),
                ..setting
            }
        });
        self.settings = settings.collect();
    }

    pub(super) fn facts(&self) -> &ChatFacts {
        &self.facts
    }

    pub(super) fn change_facts(&mut self, change: impl FnOnce(&mut ChatFacts)) {
        let folder = self.facts.folder.clone();
        change(&mut self.facts);
        if folder != self.facts.folder {
            // The files of a step show from the folder.
            let changes = self.those(|item| match &item.body {
                ChatBody::Tool { tool } => matches!(tool.detail, Some(ToolDetail::Change { .. })),
                _ => false,
            });
            for id in changes {
                self.change(&id, |_| {});
            }
        }
    }

    /// Whether a stop is for the turn that runs, and not for one before it.
    pub(super) fn can_stop(&self, revision: u64) -> bool {
        matches!(self.state(), ChatState::Working | ChatState::Asking)
            && (self.turn_since..=self.told.revision).contains(&revision)
    }

    pub(super) fn does(&mut self, doing: Doing) {
        if matches!(self.state(), ChatState::Idle | ChatState::Away) {
            self.turn_since = self.told.revision + 1;
        }
        self.doing = doing;
    }

    fn state(&self) -> ChatState {
        match self.doing {
            _ if !self.linked => ChatState::Away,
            Doing::Away => ChatState::Away,
            _ if !self.asks.is_empty() => ChatState::Asking,
            Doing::Works(_) => ChatState::Working,
            Doing::Rests => ChatState::Idle,
        }
    }

    /// What the agent does right now, unless its words show it already.
    fn now(&self) -> Option<&ChatNow> {
        let now = match (self.state(), &self.doing) {
            (ChatState::Idle, _) if self.queue.starts_a_turn() => return Some(&ChatNow::Waiting),
            (ChatState::Working, Doing::Works(now)) => now.as_ref(),
            _ => return None,
        };
        let now = now.filter(|now| match now {
            ChatNow::Tool { item } => self.tool(item).is_some_and(|tool| tool.state.is_open()),
            _ => true,
        });
        if matches!(
            now,
            Some(ChatNow::Retrying | ChatNow::Waiting | ChatNow::Compacting)
        ) {
            return now;
        }
        if let Some(ChatItem {
            id,
            body: ChatBody::Tool { tool },
            ..
        }) = self.items.last()
            && tool.state.is_open()
            && tool.state != ToolState::Asking
            && matches!(&tool.detail, Some(ToolDetail::Plan { text }) if !text.is_empty())
            && (now.is_none() || matches!(now, Some(ChatNow::Tool { item }) if item == id))
        {
            return None;
        }
        if matches!(now, Some(ChatNow::Tool { .. })) {
            return now;
        }
        for item in self.items.iter().rev() {
            match &item.body {
                ChatBody::Person { .. } | ChatBody::Turn { .. } | ChatBody::Note { .. } => break,
                ChatBody::Text { live: true, .. }
                    if matches!(now, None | Some(ChatNow::Writing)) =>
                {
                    return None;
                }
                ChatBody::Reasoning { text, live: true }
                    if !text.is_empty() && matches!(now, None | Some(ChatNow::Thinking)) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        now.or(Some(&ChatNow::Thinking))
    }

    /// The helpers that work now, and how many commands run in the background.
    pub(super) fn helpers(&self) -> (Vec<ChatHelper>, u32) {
        let mut helpers = Vec::<ChatHelper>::new();
        let mut background = 0;
        for item in &self.items {
            let ChatBody::Tool { tool } = &item.body else {
                continue;
            };
            background += u32::from(tool.state.is_open() && tool.in_background());
            let Some(ToolDetail::Agent {
                name,
                steps,
                doing,
                said,
                children,
            }) = &tool.detail
            else {
                continue;
            };
            for child in children {
                let id = format!("child:{}", child.id);
                if child.state != ToolState::Running || helpers.iter().any(|known| known.id == id) {
                    continue;
                }
                let name = Some(&child.name).filter(|name| !name.is_empty());
                helpers.push(ChatHelper {
                    id,
                    name: name.unwrap_or(&child.id).clone(),
                    task: child.model.clone(),
                    steps: 0,
                    doing: None,
                    said: child.text.clone(),
                });
            }
            if children.is_empty()
                && tool.state == ToolState::Running
                && tool.name != super::codex::DELEGATION
            {
                helpers.push(ChatHelper {
                    id: item.id.clone(),
                    name: name.clone(),
                    task: tool.target.clone(),
                    steps: *steps,
                    doing: doing.clone(),
                    said: said.clone(),
                });
            }
        }
        (helpers, background)
    }
}

impl ChatCommand {
    pub(super) fn catalog(commands: impl IntoIterator<Item = Self>) -> Vec<Self> {
        let mut names = HashSet::new();
        commands
            .into_iter()
            .filter(|command| !command.name.is_empty() && names.insert(command.name.clone()))
            .take(MOST_COMMANDS)
            .collect()
    }
}

pub(super) fn start_of(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

pub(super) fn joined<'a>(
    parts: impl Iterator<Item = &'a str>,
    separator: &str,
    most: usize,
) -> String {
    let mut result = String::new();
    for part in parts.filter(|part| !part.is_empty()) {
        if !result.is_empty() {
            result.push_str(start_of(separator, most - result.len()));
        }
        let room = most - result.len();
        result.push_str(start_of(part, room));
        if part.len() >= room {
            break;
        }
    }
    result
}

/// Adds what has room, and says what that is.
fn append<'a>(text: &mut String, more: &'a str) -> &'a str {
    let more = start_of(more, MOST_TEXT.saturating_sub(text.len()));
    text.push_str(more);
    more
}

const BREAK: &str = "\n…\n";

fn ends(text: &str, budget: usize) -> (&str, &str) {
    let head = start_of(text, budget * 3 / 5);
    let tail = text.ceil_char_boundary(text.len() - (budget - head.len()));
    (head, &text[tail..])
}

fn append_output(output: &mut String, more: &str) -> Option<ChatClip> {
    if more.len() > 2 * MOST_OUTPUT {
        output.push_str(start_of(more, MOST_OUTPUT));
        output.push_str(&more[more.ceil_char_boundary(more.len() - MOST_OUTPUT)..]);
    } else {
        output.push_str(more);
    }
    if output.len() <= MOST_OUTPUT {
        return None;
    }
    let (head, tail) = ends(output, MOST_OUTPUT - BREAK.len());
    let clip = ChatClip {
        head: news::units(head),
        tail: news::units(tail),
        separator: BREAK.to_owned(),
    };
    output.replace_range(head.len()..output.len() - tail.len(), BREAK);
    Some(clip)
}

pub(super) fn ends_of(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let Some(budget) = most.checked_sub(BREAK.len()) else {
        return start_of(text, most).to_owned();
    };
    let (head, tail) = ends(text, budget);
    format!("{head}{BREAK}{tail}")
}

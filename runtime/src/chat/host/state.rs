//! What the chat of a session shows, and what its viewers know of it.

mod history;
mod news;
mod retention;
mod rows;
mod said;
mod status;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use super::{
    MOST_COMMANDS, MOST_OUTPUT,
    asks::Asks,
    cut::{append, append_output},
    mention::{Message, picture},
    places::Places,
    queue::{Queue, Waiting},
    senders::Senders,
};
use crate::{
    chat::{
        MOST_MESSAGE,
        facts::{ChatCommand, ChatFacts, ChatPeer, ChatSetting, ChatState},
        frames::{ChatClip, ChatSnapshot},
        items::{ChatBody, ChatGiven, ChatItem, ChatNote, ChatPerson, ChatPicture, ChatSource},
        steps::{
            ChatChild, ChatStep, ChatTask, ChatTool, FileChange, ToolDetail, ToolKind, ToolState,
        },
    },
    files::{is_picture_name, picture_size},
};

use news::News;

pub(super) use history::History;
#[cfg(test)]
pub(super) use rows::rows;
pub(super) use status::Doing;

const MOST_SETTINGS: usize = 256;
const MOST_SHOWS: usize = 64;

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
    pub(super) senders: Arc<Senders>,
    pub(super) tasks: Vec<ChatTask>,
    commands: Vec<ChatCommand>,
    pub(super) settings: Vec<ChatSetting>,
    pub(super) peers: Vec<ChatPeer>,
    /// Words left the chat because it is full, so older ones have no room either.
    pub(super) dialogue_full: bool,
    // Only used while projecting history: (position among retained rows, position in the live chat).
    gaps: Vec<(usize, usize)>,
    made: u64,
    home: Option<String>,
    /// Where the files that people sent are kept.
    pub(super) files: Option<PathBuf>,
    /// Each time that a file was shown on the canvas: the last item then, and the key of the file.
    shows: VecDeque<(String, String)>,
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

impl Chat {
    pub(super) fn at_home(
        home: Option<String>,
        files: Option<PathBuf>,
        senders: Arc<Senders>,
    ) -> Self {
        let destination = uuid::Uuid::now_v7().to_string();
        Self {
            told: ChatSnapshot {
                destination: destination.clone(),
                ..ChatSnapshot::default()
            },
            destination,
            home,
            files,
            senders,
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

    /// Whether nobody has said anything in it.
    pub(super) fn is_silent(&self) -> bool {
        let mut items = self.items.iter();
        items.all(|item| matches!(item.body, ChatBody::Note { .. }))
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

    /// How long ago it came, when that is known.
    pub(super) fn age(&self, id: &str, at: u64) -> Option<u64> {
        let item = self.items.iter().rev().find(|item| item.id == id)?;
        at.checked_sub(item.at).filter(|_| item.at != 0)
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

    /// Says how a step went on, unless it is over.
    pub(super) fn go_on(&mut self, id: &str, state: ToolState) {
        self.change_tool(id, |tool| {
            if tool.state.is_open() {
                tool.state = state;
            }
        });
    }

    /// Changes how much a helper did, what it does and what it says, in the step that shows it.
    pub(super) fn change_helper(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut u32, &mut Option<ChatStep>, &mut String),
    ) {
        self.change_tool(id, |tool| {
            if let Some(ToolDetail::Agent {
                steps, doing, said, ..
            }) = &mut tool.detail
            {
                change(steps, doing, said);
            }
        });
    }

    pub(super) fn mcp_progress(&mut self, id: &str, message: &str) {
        let progress = super::mcp::mcp_text(message);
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

    /// Ends the thoughts that still grow.
    pub(super) fn finish_thoughts(&mut self) {
        let open = self.those(|item| matches!(item.body, ChatBody::Reasoning { live: true, .. }));
        for id in open {
            self.finish_text(&id);
        }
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

    /// An agent is there, with this conversation from its start. What waits is for the same one only.
    pub(super) fn greeted(&mut self, same: bool, facts: ChatFacts) {
        self.queue.lose();
        if !same {
            self.return_messages();
        }
        self.reset();
        self.linked = true;
        self.change_facts(|known| *known = facts);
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
    pub(super) fn say_next(&mut self, words: &str, by: Option<&ChatPerson>) -> bool {
        let fits = !words.trim().is_empty() && words.len() <= MOST_MESSAGE;
        if fits {
            let message = words.to_owned().into();
            self.queue
                .add_first(Waiting::new(message, by.cloned(), true));
        }
        fits
    }

    /// The agent has a message, and reads it at its next step or in the next turn.
    pub(super) fn give(&mut self, id: &str, given: ChatGiven) {
        let starts = given == ChatGiven::Turn && self.state() == ChatState::Idle;
        self.queue.give(id, given, starts);
    }

    /// A person said this. The agent calls it `id`, also in its record of the conversation, or has no name for it.
    /// The chat knows who wrote a message that waited here, and keeps its name for it.
    pub(super) fn said(
        &mut self,
        id: &str,
        queued: Option<String>,
        at: u64,
        body: impl FnOnce(Option<ChatPerson>) -> ChatBody,
    ) -> String {
        let Some(queued) = queued else {
            self.queue.rests = false;
            let by = self.senders.who(id);
            return self.push(at, body(by));
        };
        let message = self.queue.remove(&queued);
        let by = message.and_then(|message| message.shown.by);
        self.senders.note(id, by.as_ref());
        self.push_named(queued.clone(), at, body(by));
        queued
    }

    /// The agent ran a command, which becomes part of the conversation as it was written.
    pub(super) fn ran(&mut self, id: &str, at: u64) {
        if let Some(command) = self.queue.remove(id) {
            let body = super::mention::person(&command.said, command.shown.by);
            self.push_named(command.shown.id, at, body);
        }
    }

    /// An agent only tells the name of a picture that a person sent, so its size comes from the kept file.
    fn sized_picture(&self, picture: ChatPicture) -> ChatPicture {
        let files = self.files.as_ref().filter(|_| picture.width == 0);
        let size = files
            .filter(|_| is_picture_name(&picture.name))
            .and_then(|files| picture_size(&files.join(&picture.name)));
        let (width, height) = size.unwrap_or((picture.width, picture.height));
        ChatPicture {
            width,
            height,
            ..picture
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
}

impl ChatCommand {
    /// By name, and those that need the terminal after the others.
    pub(super) fn catalog(commands: impl IntoIterator<Item = Self>) -> Vec<Self> {
        let mut names = HashSet::new();
        let mut commands = commands
            .into_iter()
            .filter(|command| !command.name.is_empty() && names.insert(command.name.clone()))
            .take(MOST_COMMANDS)
            .collect::<Vec<_>>();
        commands.sort_by(|a, b| (a.terminal, &a.name).cmp(&(b.terminal, &b.name)));
        commands
    }
}

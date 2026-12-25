//! What Copilot does, step by step.

use serde_json::Value;

use super::{
    Copilot,
    asks::{NOT_APPROVED, answered},
    tools::{DRAWS, described, reads_shell, saved_pictures},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        MOST_CALLS, MOST_OUTPUT,
        agents::{bodies::sources, diff},
        cut::ends_of,
        json::{list, text, words},
        mcp::mcp_text,
        pictures,
        places::Places,
        state::Chat,
    },
    items::{ChatBody, ChatPicture},
    steps::{ChatTool, ToolDetail, ToolKind, ToolState},
};

pub(crate) fn tool_succeeded(data: &Value) -> bool {
    data["success"] == true
        && data["shellExecution"]["exitCode"]
            .as_i64()
            .is_none_or(|code| code == 0)
}

/// What a command printed, without the line about it that Copilot adds for its model.
fn printed(shown: &str) -> &str {
    let (before, last) = shown.rsplit_once('\n').unwrap_or(("", shown));
    let tells = [
        "<shellId: ",
        "<command with shellId: ",
        "<command started in background with shellId: ",
        "<detached command with shellId: ",
    ];
    if tells.iter().any(|start| last.starts_with(start)) && last.ends_with('>') {
        before
    } else {
        shown
    }
}

/// What a call says when it is over.
struct Ended<'a> {
    data: &'a Value,
    /// Its words for the person, or those for the model when it has no others.
    said: &'a str,
    succeeded: bool,
    /// Its command goes on without the agent.
    runs_on: bool,
    /// What it was told to draw, when it drew a picture.
    drew: Option<String>,
}

impl<'a> Ended<'a> {
    fn of(tool: &ChatTool, data: &'a Value) -> Self {
        let result = &data["result"];
        let said = Some(text(result, "detailedContent")).filter(|said| !said.is_empty());
        let succeeded = tool_succeeded(data);
        let is_mcp = matches!(tool.detail, Some(ToolDetail::Mcp { .. }));
        Self {
            data,
            said: said.unwrap_or_else(|| text(result, "content")),
            succeeded,
            runs_on: tool.kind == ToolKind::Command
                && succeeded
                && data["shellExecution"].is_null()
                && !text(data, "shell").is_empty(),
            drew: (tool.name == DRAWS && !is_mcp).then(|| tool.target.clone()),
        }
    }

    /// Those that the person sees as pictures of the chat, and those that the agent looked at.
    fn pictures(&self, tool: &ChatTool) -> (Vec<ChatPicture>, Vec<ChatPicture>) {
        pictures::split(list(self.data, "pictures").map(|got| {
            let picture = pictures::of(got).unwrap_or_default();
            let shown = got["shown"] == true && !is_of_file(tool);
            (self.drew.is_some() || shown, picture)
        }))
    }

    /// The agent reads more of what a command in the background printed. A command that is new has said it
    /// already, one from the record has not.
    fn goes_on(&self, command: &mut ChatTool) {
        let read = printed(self.said);
        if let Some(ToolDetail::Command { output, .. }) = &mut command.detail
            && !output.contains(read.trim())
        {
            *output = ends_of(&format!("{output}{read}"), MOST_OUTPUT);
        }
    }

    fn closes(&self, tool: &mut ChatTool, ms: Option<u64>) {
        let refused = self.is_refused(tool);
        if tool.state.is_open() && !self.runs_on {
            tool.state = if refused {
                ToolState::Denied
            } else if self.succeeded {
                ToolState::Done
            } else {
                ToolState::Failed
            };
        }
        match &mut tool.detail {
            Some(ToolDetail::Mcp {
                output,
                error,
                ms: took,
                ..
            }) => {
                *output = mcp_text(self.said).to_owned();
                *error = mcp_text(text(&self.data["error"], "message")).to_owned();
                *took = ms;
            }
            Some(ToolDetail::Command {
                output, background, ..
            }) => {
                *background = self.runs_on;
                if output.is_empty() && tool.state != ToolState::Denied {
                    *output = ends_of(printed(self.said), MOST_OUTPUT);
                }
            }
            None if matches!(tool.kind, ToolKind::Edit | ToolKind::Write) => {
                tool.detail = diff::unified(self.said, "");
            }
            _ => {}
        }
    }

    /// Copilot calls a question and a plan done also when the person said no. An answer goes into the question.
    fn is_refused(&self, tool: &mut ChatTool) -> bool {
        match &mut tool.detail {
            Some(ToolDetail::Question { questions, answers }) if answers.is_empty() => {
                let given = answered(questions, self.said);
                let refused = given.is_none();
                *answers = given.unwrap_or_default();
                refused
            }
            Some(ToolDetail::Plan { .. }) => {
                let told = [
                    text(&self.data["result"], "content"),
                    text(&self.data["error"], "message"),
                ];
                told.iter().any(|told| told.starts_with(NOT_APPROVED))
            }
            _ => false,
        }
    }

    /// The files of the pictures that the call wrote.
    fn names_files(&self, tool: &mut ChatTool) {
        if !self.succeeded || !(is_of_file(tool) || self.drew.is_some()) {
            return;
        }
        let Some(files) = saved_pictures(self.data, self.drew.is_some()) else {
            return;
        };
        if self.drew.is_some() || tool.target.is_empty() {
            tool.target.clone_from(&files);
        }
        tool.picture_target = files;
        if let Some(prompt) = &self.drew {
            tool.kind = ToolKind::Write;
            if !prompt.is_empty() {
                tool.detail = Some(ToolDetail::output(prompt));
            }
        }
    }
}

const fn is_of_file(tool: &ChatTool) -> bool {
    matches!(tool.kind, ToolKind::Read | ToolKind::Write | ToolKind::Edit)
}

impl Copilot {
    pub(super) fn tool(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        if call.is_empty() || self.items.knows(call) {
            return;
        }
        let mut tool = described(data, &Places::of(chat));
        if let Some(command) = self.command(chat, text(&data["arguments"], "shellId")) {
            tool.target.clone_from(&command.target);
        }
        let item = self.items.show(chat, call, at, tool);
        self.now = Some(ChatNow::Tool { item });
    }

    /// The step of the command that went on in this shell.
    fn command<'a>(&self, chat: &'a Chat, shell: &str) -> Option<&'a ChatTool> {
        chat.tool(self.shells.get(shell)?)
    }

    pub(super) fn printed_more(&self, chat: &mut Chat, data: &Value) {
        if let Some(item) = self.items.get(text(data, "toolCallId")) {
            chat.grow(item, text(data, "text"));
        }
    }

    pub(super) fn progressed(&self, chat: &mut Chat, data: &Value) {
        if let Some(item) = self.items.get(text(data, "toolCallId")) {
            chat.mcp_progress(item, text(data, "progressMessage"));
        }
    }

    pub(super) fn complete(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        let Some(item) = self.items.get(call).cloned() else {
            return;
        };
        self.now
            .take_if(|now| matches!(now, ChatNow::Tool { item: shown } if *shown == item));
        let Some(tool) = chat.tool(&item) else {
            return self.close_finished(chat, Some(call));
        };
        let ended = Ended::of(tool, data);
        let (for_person, looked_at) = ended.pictures(tool);
        let shell = words(data, "shell");
        if reads_shell(&tool.name) {
            let command = shell.as_ref().and_then(|shell| self.shells.get(shell));
            if let Some(command) = command {
                chat.change_tool(command, |tool| ended.goes_on(tool));
            }
        }
        if !ended.succeeded {
            self.helpers.retain(|_, helper| helper.item != item);
        }
        let ms = chat.age(&item, at);
        if !self.helpers.values().any(|helper| helper.item == item) {
            chat.change_tool(&item, |tool| {
                ended.closes(tool, ms);
                tool.pictures = looked_at;
                if for_person.is_empty() || ended.drew.is_none() {
                    ended.names_files(tool);
                }
            });
        }
        if let Some(shell) = shell.filter(|_| ended.runs_on)
            && self.shells.len() < MOST_CALLS
        {
            self.shells.insert(shell, item.clone());
        }
        chat.set_sources(&item, at, sources(list(data, "sources")));
        if !for_person.is_empty() {
            let shown = ChatBody::Pictures {
                pictures: for_person,
                text: ended.drew.unwrap_or_default(),
            };
            self.picture_rows.show(chat, call, at, shown);
        }
        self.close_finished(chat, Some(call));
    }

    /// A command that went on without the agent is over. The agent reads what it printed after that.
    pub(super) fn shell_ended(&self, chat: &mut Chat, told: &Value) {
        let Some(item) = self.shells.get(text(told, "shellId")) else {
            return;
        };
        let Some(code) = told["exitCode"].as_i64() else {
            return;
        };
        chat.change_tool(item, |tool| {
            tool.state = if code == 0 {
                ToolState::Done
            } else {
                ToolState::Failed
            };
            if let Some(ToolDetail::Command { background, .. }) = &mut tool.detail {
                *background = false;
            }
        });
    }

    pub(super) fn picture(&self, chat: &mut Chat, event: &Value) {
        let Some(picture) = pictures::of(event).filter(|picture| !picture.name.is_empty()) else {
            return;
        };
        for slot in list(event, "slots") {
            let call = text(slot, "call");
            if let Some(item) = self.picture_rows.get(call).or_else(|| self.items.get(call))
                && let Some(index) = slot["index"].as_u64().and_then(|n| usize::try_from(n).ok())
            {
                chat.fill_picture(item, index, &picture);
            }
        }
    }

    pub(super) fn search(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let (Some(turn), Some(index)) = (&mut self.turn, data["outputIndex"].as_u64()) else {
            return;
        };
        if turn.round.is_none() || text(data, "kind") != "web_search" {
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
        chat.go_on(item, state);
    }

    pub(super) fn end_searches(&mut self, chat: &mut Chat) {
        if let Some(turn) = &mut self.turn {
            for (_, item) in turn.searches.drain() {
                Self::finish_search(chat, &mut self.now, &item, ToolState::Stopped);
            }
        }
    }
}

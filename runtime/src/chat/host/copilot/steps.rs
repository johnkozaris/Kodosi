//! What Copilot and its helpers do, step by step.

use serde_json::Value;

use super::{
    Copilot, Helper, MOST_HELPERS,
    asks::{NOT_APPROVED, answered},
    tools::{DRAWS, change, described, saved_pictures},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        MOST_CALLS, MOST_OUTPUT, MOST_TARGET,
        agent::{list, mcp_text, sources, text, words},
        cut::{ends_of, start_of},
        pictures,
        places::Places,
        state::Chat,
    },
    items::ChatBody,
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

impl Copilot {
    pub(super) fn tool(&mut self, chat: &mut Chat, data: &Value, at: u64) {
        let call = text(data, "toolCallId");
        if call.is_empty() || self.items.knows(call) {
            return;
        }
        let tool = described(data, &Places::of(chat));
        let item = self.items.show(chat, call, at, tool);
        self.now = Some(ChatNow::Tool { item });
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
        if matches!(&self.now, Some(ChatNow::Tool { item: shown }) if *shown == item) {
            self.now = None;
        }
        let result = &data["result"];
        let shown = Some(text(result, "detailedContent"))
            .filter(|shown| !shown.is_empty())
            .unwrap_or_else(|| text(result, "content"));
        let Some(tool) = chat.tool(&item) else {
            return self.close_finished(chat, Some(call));
        };
        let drew = tool.name == DRAWS && !matches!(tool.detail, Some(ToolDetail::Mcp { .. }));
        let file_step = matches!(tool.kind, ToolKind::Read | ToolKind::Write | ToolKind::Edit);
        let (for_person, looked_at) = pictures::split(list(data, "pictures").map(|got| {
            let picture = pictures::of(got).unwrap_or_default();
            (drew || (!file_step && got["shown"] == true), picture)
        }));
        let prompt = if drew {
            tool.target.clone()
        } else {
            String::new()
        };
        let elapsed = chat
            .items()
            .iter()
            .rev()
            .find(|shown| shown.id == item)
            .filter(|shown| shown.at != 0)
            .and_then(|shown| at.checked_sub(shown.at));
        let success = tool_succeeded(data);
        if !success {
            self.helpers.retain(|_, helper| helper.item != item);
        }
        let shell = words(data, "shell");
        let runs_on = tool.kind == ToolKind::Command && success && data["shellExecution"].is_null();
        let runs_on = shell.clone().filter(|_| runs_on);
        let reads = tool.name == "read_bash" || tool.name == "read_powershell";
        if let Some(command) = shell
            .filter(|_| reads)
            .and_then(|shell| self.shells.get(&shell))
        {
            // A command that is new has said this already, one from the record has not.
            let read = printed(shown);
            chat.change_tool(command, |tool| {
                if let Some(ToolDetail::Command { output, .. }) = &mut tool.detail
                    && !output.contains(read.trim())
                {
                    *output = ends_of(&format!("{output}{read}"), MOST_OUTPUT);
                }
            });
        }
        chat.change_tool(&item, |tool| {
            if tool.kind == ToolKind::Agent
                && self.helpers.values().any(|helper| helper.item == item)
            {
                return;
            }
            // Copilot calls these done also when the person said no.
            let refused = match &mut tool.detail {
                Some(ToolDetail::Question { questions, answers }) if answers.is_empty() => {
                    let given = answered(questions, shown);
                    *answers = given.clone().unwrap_or_default();
                    given.is_none()
                }
                Some(ToolDetail::Plan { .. }) => {
                    let told = [text(result, "content"), text(&data["error"], "message")];
                    told.iter().any(|told| told.starts_with(NOT_APPROVED))
                }
                _ => false,
            };
            if tool.state.is_open() && runs_on.is_none() {
                tool.state = if refused {
                    ToolState::Denied
                } else if success {
                    ToolState::Done
                } else {
                    ToolState::Failed
                };
            }
            match &mut tool.detail {
                Some(ToolDetail::Mcp {
                    output, error, ms, ..
                }) => {
                    *output = mcp_text(shown).to_owned();
                    *error = mcp_text(text(&data["error"], "message")).to_owned();
                    *ms = elapsed;
                }
                Some(ToolDetail::Command {
                    output, background, ..
                }) => {
                    *background = runs_on.is_some();
                    if output.is_empty() && tool.state != ToolState::Denied {
                        *output = ends_of(printed(shown), MOST_OUTPUT);
                    }
                }
                None if matches!(tool.kind, ToolKind::Edit | ToolKind::Write) => {
                    tool.detail = change(shown, "");
                }
                _ => {}
            }
            tool.pictures = looked_at;
            if success
                && (file_step || drew && for_person.is_empty())
                && let Some(files) = saved_pictures(data, drew)
            {
                if drew || tool.target.is_empty() {
                    tool.target.clone_from(&files);
                }
                tool.picture_target = files;
                if drew {
                    tool.kind = ToolKind::Write;
                    if !prompt.is_empty() {
                        tool.detail = Some(ToolDetail::output(&prompt));
                    }
                }
            }
        });
        if let Some(shell) = runs_on.filter(|_| self.shells.len() < MOST_CALLS) {
            self.shells.insert(shell, item.clone());
        }
        chat.set_sources(&item, at, sources(list(data, "sources")));
        if !for_person.is_empty() {
            let shown = ChatBody::Pictures {
                pictures: for_person,
                text: prompt,
            };
            self.picture_rows.show(chat, call, at, shown);
        }
        self.close_finished(chat, Some(call))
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

    pub(super) fn helper_event(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        self.of_helper(chat, id, event);
        if matches!(
            text(event, "type"),
            "subagent.completed" | "subagent.failed" | "tool.execution_complete"
        ) {
            self.close_finished(chat, None);
        }
    }

    fn of_helper(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        let data = &event["data"];
        let kind = text(event, "type");
        let call = text(data, "toolCallId");
        if kind == "subagent.started" {
            let Some(item) = self.items.get(call) else {
                return;
            };
            if self.helpers.contains_key(id)
                || self.helpers.len() >= MOST_HELPERS
                || !chat
                    .tool(item)
                    .is_some_and(|tool| tool.kind == ToolKind::Agent)
            {
                return;
            }
            self.helpers.insert(
                id.to_owned(),
                Helper {
                    item: item.clone(),
                    call: call.to_owned(),
                    background: text(data, "executionMode") == "background",
                    calls: Vec::new(),
                },
            );
            chat.change_tool(item, |tool| {
                if let Some(ToolDetail::Agent { name, .. }) = &mut tool.detail
                    && let Some(label) =
                        words(data, "agentDisplayName").or_else(|| words(data, "agentName"))
                {
                    *name = label;
                }
            });
            return;
        }
        if kind == "tool.execution_start"
            && self.helpers.values().map(|h| h.calls.len()).sum::<usize>() >= MOST_CALLS
        {
            return;
        }
        let Some(helper) = self.helpers.get_mut(id) else {
            return;
        };
        match kind {
            "tool.execution_start" | "tool.execution_complete" => {
                let started = kind == "tool.execution_start";
                let known = helper.calls.iter().position(|(key, _)| key == call);
                if started {
                    if call.is_empty() || known.is_some() {
                        return;
                    }
                    helper
                        .calls
                        .push((call.to_owned(), described(data, &Places::of(chat))));
                } else if let Some(index) = known {
                    helper.calls.remove(index);
                    if index < helper.calls.len() {
                        return;
                    }
                } else {
                    return;
                }
                chat.change_helper(&helper.item, |steps, doing, _| {
                    *steps = steps.saturating_add(u32::from(started));
                    *doing = helper.calls.last().map(|(_, next)| next.doing());
                });
            }
            "assistant.message" => {
                let content = text(data, "content");
                if !content.is_empty() {
                    chat.change_helper(&helper.item, |_, _, said| {
                        start_of(content, MOST_TARGET).clone_into(said);
                    });
                }
            }
            "subagent.completed" | "subagent.failed" if call.is_empty() || call == helper.call => {
                let state = if data["cancelled"] == true {
                    ToolState::Stopped
                } else if kind == "subagent.failed" {
                    ToolState::Failed
                } else {
                    ToolState::Done
                };
                chat.go_on(&helper.item, state);
                chat.change_helper(&helper.item, |_, doing, _| *doing = None);
                self.helpers.remove(id);
            }
            _ => {}
        }
    }
}

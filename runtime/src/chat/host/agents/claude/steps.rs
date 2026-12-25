//! What Claude and its helpers do, step by step.

use serde_json::Value;

use super::{
    Claude, REFUSED_WITH_WORDS,
    tools::{described, fail, finish, is_hidden, kind},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        MOST_TARGET,
        agents::{bodies::sources, diff},
        cut::start_of,
        json::{list, number, parts, said_in, text},
        mention::person,
        pictures,
        places::Places,
        state::Chat,
    },
    items::ChatBody,
    steps::{ChatTool, ToolDetail, ToolState},
};

impl Claude {
    pub(super) fn begin(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let (id, name) = (text(event, "id"), text(event, "name"));
        if id.is_empty() || is_hidden(name, &Value::Null) {
            return;
        }
        self.end_writing(chat);
        let tool = described(name, &Value::Null, &Places::of(chat));
        let item = self.calls.show(chat, id, at, tool);
        self.now = Some(ChatNow::Tool { item });
    }

    pub(super) fn call(&mut self, chat: &mut Chat, block: &Value, at: u64) {
        let (id, name) = (text(block, "id"), text(block, "name"));
        let input = &block["input"];
        let known = self.item_of(id);
        if is_hidden(name, input) {
            if let Some(item) = known {
                chat.remove(item);
            }
            self.calls.remember(chat, id, String::new());
            return;
        }
        let tool = described(name, input, &Places::of(chat));
        if let Some(item) = known {
            let state = chat.tool(item).map_or(tool.state, |tool| tool.state);
            chat.put(item, ChatTool { state, ..tool });
        } else {
            self.calls.show(chat, id, at, tool);
        }
    }

    pub(super) fn end_step(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        self.end_writing(chat);
        for tool in list(event, "serverTools").take(100) {
            let (id, name) = (text(tool, "id"), text(tool, "name"));
            if id.is_empty() || name.is_empty() || self.calls.knows(id) {
                continue;
            }
            let state = if tool["finished"] == true {
                ToolState::Done
            } else {
                ToolState::Stopped
            };
            self.calls
                .show(chat, id, at, ChatTool::new(name, kind(name), state));
        }
    }

    pub(super) fn result(&self, chat: &mut Chat, block: &Value, at: u64) {
        let id = text(block, "tool_use_id");
        Self::close(chat, id);
        let Some(item) = self.item_of(id) else {
            return;
        };
        let failed = block["is_error"] == true;
        let output = said_in(block, "content");
        let got = pictures::all(parts(block, "content", "image"));
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        let works = self.works(id);
        chat.change_tool(item, |tool| {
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
        if let Some(words) = output.strip_prefix(REFUSED_WITH_WORDS) {
            Self::refused(chat, words, at);
        }
    }

    /// What a person said with a no. From the chat it is there already.
    fn refused(chat: &mut Chat, words: &str, at: u64) {
        let said = person(words, None);
        let ChatBody::Person { text: words, .. } = &said else {
            return;
        };
        let there = chat
            .this_turn()
            .any(|item| matches!(&item.body, ChatBody::Person { text, .. } if text == words));
        if !there {
            chat.push(at, said);
        }
    }

    pub(super) fn done(&self, chat: &mut Chat, event: &Value) {
        let id = text(event, "id");
        let Some(item) = self.item_of(id) else {
            return;
        };
        let result = &event["result"];
        let works = self.works(id);
        if chat.tool(item).is_some_and(|tool| tool.name == "WebSearch") {
            let at = number(event, "t");
            chat.set_sources(item, at, sources(list(event, "sources")));
        }
        chat.change_tool(item, |tool| {
            if tool.state.is_open() && !works {
                tool.state = ToolState::Done;
            }
            if tool.name == "NotebookEdit"
                && let Some(ToolDetail::Change { files }) = &tool.detail
                && let [file] = files.as_slice()
            {
                // Only the result has the words before.
                let change = diff::between(text(result, "old_source"), text(result, "new_source"));
                tool.detail = Some(change.detail(file.path.clone()));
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

    pub(super) fn halted(&self, chat: &mut Chat, event: &Value) {
        if event["ok"] != true {
            return;
        }
        if let Some(item) = self.item_of(text(event, "id")) {
            chat.change_tool(item, |tool| {
                tool.state = ToolState::Stopped;
                if let Some(ToolDetail::Command { background, .. }) = &mut tool.detail {
                    *background = false;
                }
            });
        }
    }

    /// The step that shows this helper.
    fn row_of(&self, helper: &str) -> Option<&String> {
        self.item_of(self.helpers.get(helper)?.call.as_ref()?)
    }

    pub(super) fn step(&self, chat: &mut Chat, helper: &str, block: &Value) {
        let Some(row) = self.row_of(helper) else {
            return;
        };
        let step = described(text(block, "name"), &block["input"], &Places::of(chat));
        chat.change_helper(row, |steps, doing, _| {
            *steps = steps.saturating_add(1);
            *doing = Some(step.doing());
        });
    }

    pub(super) fn said(&self, chat: &mut Chat, helper: &str, words: &str) {
        if let Some(row) = self.row_of(helper) {
            chat.change_helper(row, |_, _, said| {
                start_of(words, MOST_TARGET).clone_into(said);
            });
        }
    }

    pub(super) fn started_helper(&mut self, chat: &mut Chat, event: &Value) {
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
            chat.change_tool(item, |tool| {
                tool.state = ToolState::Running;
                if tool.target.is_empty() {
                    tool.target = task;
                }
            });
        }
    }

    /// A helper is done. The record says what it did in all, and a new helper step by step.
    pub(super) fn end_helper(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        self.helper(id).working = false;
        let Some(row) = self.row_of(id) else {
            return;
        };
        chat.change_helper(row, |steps, _, said| {
            if let Some(all) = event["steps"].as_u64() {
                *steps = u32::try_from(all).unwrap_or(u32::MAX);
            }
            if let Some(last) = event["said"].as_str() {
                start_of(last.trim(), MOST_TARGET).clone_into(said);
            }
        });
        let state = match text(event, "reason") {
            "aborted" => ToolState::Stopped,
            "error" | "refusal" => ToolState::Failed,
            _ => ToolState::Done,
        };
        chat.go_on(row, state);
    }

    pub(super) fn works(&self, call: &str) -> bool {
        self.helpers
            .values()
            .any(|helper| helper.working && helper.call.as_deref() == Some(call))
    }
}

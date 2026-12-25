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
}

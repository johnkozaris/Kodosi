//! What the helpers of Copilot do, in the step that shows each.

use std::collections::HashMap;

use serde_json::Value;

use super::{Copilot, tools::described};
use crate::chat::{
    host::{
        MOST_CALLS, MOST_TARGET,
        agent::{text, words},
        cut::start_of,
        places::Places,
        state::Chat,
    },
    steps::{ChatTool, ToolDetail, ToolKind, ToolState},
};

const MOST_HELPERS: usize = 256;

pub(super) struct Helper {
    pub(super) item: String,
    pub(super) call: String,
    pub(super) background: bool,
    /// What it does now.
    pub(super) calls: Vec<(String, ChatTool)>,
}

/// The call of a helper, and whose it is.
pub(super) fn helper_call<'a>(
    helpers: &'a HashMap<String, Helper>,
    call: &str,
) -> Option<(&'a Helper, &'a ChatTool)> {
    helpers.values().find_map(|helper| {
        let mut calls = helper.calls.iter();
        let (_, tool) = calls.find(|(key, _)| key == call)?;
        Some((helper, tool))
    })
}

impl Copilot {
    pub(super) fn helper_event(&mut self, chat: &mut Chat, id: &str, event: &Value) {
        let data = &event["data"];
        match text(event, "type") {
            "subagent.started" => self.helper_starts(chat, id, data),
            "tool.execution_start" => self.helper_calls(chat, id, data),
            "assistant.message" => {
                let said = text(data, "content");
                if let Some(helper) = self.helpers.get(id).filter(|_| !said.is_empty()) {
                    chat.change_helper(&helper.item, |_, _, shown| {
                        start_of(said, MOST_TARGET).clone_into(shown);
                    });
                }
            }
            "tool.execution_complete" => {
                self.helper_called(chat, id, text(data, "toolCallId"));
                self.close_finished(chat, None);
            }
            end @ ("subagent.completed" | "subagent.failed") => {
                self.helper_ends(chat, id, data, end == "subagent.failed");
                self.close_finished(chat, None);
            }
            _ => {}
        }
    }

    fn helper_starts(&mut self, chat: &mut Chat, id: &str, data: &Value) {
        let call = text(data, "toolCallId");
        let is_agent = |item: &&String| {
            let tool = chat.tool(item);
            tool.is_some_and(|tool| tool.kind == ToolKind::Agent)
        };
        let Some(item) = self.items.get(call).filter(is_agent) else {
            return;
        };
        if self.helpers.contains_key(id) || self.helpers.len() >= MOST_HELPERS {
            return;
        }
        let helper = Helper {
            item: item.clone(),
            call: call.to_owned(),
            background: text(data, "executionMode") == "background",
            calls: Vec::new(),
        };
        self.helpers.insert(id.to_owned(), helper);
        let label = words(data, "agentDisplayName").or_else(|| words(data, "agentName"));
        chat.change_tool(item, |tool| {
            if let (Some(ToolDetail::Agent { name, .. }), Some(label)) = (&mut tool.detail, label) {
                *name = label;
            }
        });
    }

    fn helper_calls(&mut self, chat: &mut Chat, id: &str, data: &Value) {
        let call = text(data, "toolCallId");
        let running = self.helpers.values().map(|helper| helper.calls.len());
        if call.is_empty() || running.sum::<usize>() >= MOST_CALLS {
            return;
        }
        let Some(helper) = self.helpers.get_mut(id) else {
            return;
        };
        if helper.calls.iter().any(|(key, _)| key == call) {
            return;
        }
        let tool = described(data, &Places::of(chat));
        let doing = tool.doing();
        helper.calls.push((call.to_owned(), tool));
        chat.change_helper(&helper.item, |steps, now, _| {
            *steps = steps.saturating_add(1);
            *now = Some(doing);
        });
    }

    fn helper_called(&mut self, chat: &mut Chat, id: &str, call: &str) {
        let Some(helper) = self.helpers.get_mut(id) else {
            return;
        };
        let before = helper.calls.last().map(|(key, _)| key.clone());
        helper.calls.retain(|(key, _)| key != call);
        // The step shows the newest call that runs.
        if before.as_deref() == Some(call) {
            let doing = helper.calls.last().map(|(_, next)| next.doing());
            chat.change_helper(&helper.item, |_, now, _| *now = doing);
        }
    }

    fn helper_ends(&mut self, chat: &mut Chat, id: &str, data: &Value, failed: bool) {
        let call = text(data, "toolCallId");
        let is_own = |helper: &&Helper| call.is_empty() || call == helper.call;
        let Some(helper) = self.helpers.get(id).filter(is_own) else {
            return;
        };
        let state = if data["cancelled"] == true {
            ToolState::Stopped
        } else if failed {
            ToolState::Failed
        } else {
            ToolState::Done
        };
        chat.go_on(&helper.item, state);
        chat.change_helper(&helper.item, |_, doing, _| *doing = None);
        self.helpers.remove(id);
    }
}

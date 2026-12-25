//! The helpers of Claude, each shown in the step that began it.

use serde_json::Value;

use super::{Claude, tools::described};
use crate::chat::{
    host::{MOST_CALLS, MOST_TARGET, cut::start_of, json::text, places::Places, state::Chat},
    steps::ToolState,
};

#[derive(Default)]
pub(super) struct Helper {
    pub(super) call: Option<String>,
    pub(super) task: String,
    pub(super) working: bool,
}

impl Claude {
    pub(super) fn helper(&mut self, id: &str) -> &mut Helper {
        if self.helpers.len() >= MOST_CALLS {
            let shown = |call: &String| self.calls.knows(call);
            self.helpers
                .retain(|_, helper| helper.working || helper.call.as_ref().is_some_and(shown));
        }
        self.helpers.entry(id.to_owned()).or_default()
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

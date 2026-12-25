//! The helpers of Codex. Each works in a thread of its own.

use std::collections::VecDeque;

use serde_json::Value;

use super::{Codex, DELEGATION, threads::MOST_THREADS};
use crate::chat::{
    host::{
        MOST_TARGET,
        agents::items::is_name,
        cut::start_of,
        json::{list, text, words},
        state::Chat,
    },
    steps::{ChatChild, ChatTool, ToolDetail, ToolKind, ToolState},
};

const MOST_CHILDREN: usize = 16;

#[derive(Default)]
pub(super) struct Child {
    pub(super) name: String,
    pub(super) model: String,
    pub(super) state: Option<ToolState>,
    pub(super) text: String,
}

impl Child {
    pub(super) fn update(&mut self, state: ToolState) {
        if state.is_open() && self.state != Some(state) {
            self.text.clear();
        }
        self.state = Some(state);
    }

    pub(super) fn shown(&self, id: &str) -> Option<ChatChild> {
        Some(ChatChild {
            id: id.to_owned(),
            name: self.name.clone(),
            model: self.model.clone(),
            state: self.state?,
            text: self.text.clone(),
        })
    }
}

impl Codex {
    pub(super) fn background_completion(&self, chat: &Chat, item: &Value) -> bool {
        match text(item, "type") {
            "subAgentActivity" => self
                .children
                .iter()
                .any(|(id, _)| id == text(item, "agentThreadId")),
            "commandExecution" => self
                .items
                .get(text(item, "id"))
                .and_then(|id| chat.tool(id))
                .is_some_and(|tool| {
                    tool.in_background()
                        || (tool.state == ToolState::Stopped && tool.kind == ToolKind::Command)
                }),
            DELEGATION => self
                .items
                .get(text(item, "id"))
                .and_then(|id| chat.tool(id))
                .is_some_and(|tool| matches!(tool.detail, Some(ToolDetail::Agent { .. }))),
            _ => false,
        }
    }

    pub(super) fn child(&mut self, id: &str) -> &mut Child {
        if let Some(index) = self.children.iter().position(|(known, _)| known == id) {
            return &mut self.children[index].1;
        }
        if self.children.len() >= MOST_THREADS {
            self.children.pop_front();
        }
        &mut self
            .children
            .push_back_mut((id.to_owned(), Child::default()))
            .1
    }

    pub(super) fn activity(&mut self, chat: &mut Chat, item: &Value, at: u64) {
        let id = text(item, "agentThreadId");
        if !is_name(id) {
            return;
        }
        let state = match text(item, "kind") {
            "started" => ToolState::Running,
            "completed" => ToolState::Done,
            "interrupted" => ToolState::Stopped,
            _ => return,
        };
        let child = self.child(id);
        let launch = state == ToolState::Running && child.state.is_none();
        if child.name.is_empty() {
            let path = text(item, "agentPath");
            let name = path.strip_prefix("/root/").unwrap_or(path);
            start_of(name, MOST_TARGET).clone_into(&mut child.name);
        }
        if let Some(model) = words(item, "model") {
            child.model = model;
        }
        if state.is_open() || child.state.is_none_or(ToolState::is_open) {
            child.update(state);
        }
        let Some(shown) = child.shown(id) else {
            return;
        };
        if launch {
            let tool = ChatTool {
                target: shown.name.clone(),
                detail: Some(delegation("", vec![shown])),
                ..ChatTool::new("subAgentActivity", ToolKind::Agent, ToolState::Done)
            };
            self.items.show(chat, text(item, "id"), at, tool);
        } else {
            refresh_children(chat, &[shown]);
        }
    }

    pub(super) fn restore_children(&mut self, chat: &mut Chat, prior: VecDeque<(String, Child)>) {
        if self.children.is_empty() {
            self.children = prior;
            return;
        }
        let mut latest = Vec::new();
        for (id, older) in prior.into_iter().rev() {
            if let Some((_, current)) = self.children.iter_mut().find(|(known, _)| known == &id) {
                if current.name.is_empty() {
                    current.name = older.name;
                }
                if current.model.is_empty() {
                    current.model = older.model;
                }
                if current.state.is_none() {
                    current.state = older.state;
                }
                if current.state == older.state && current.text.is_empty() {
                    current.text = older.text;
                }
                if let Some(shown) = current.shown(&id) {
                    latest.push(shown);
                }
            } else if self.children.len() < MOST_THREADS {
                self.children.push_front((id, older));
            }
        }
        refresh_children(chat, &latest);
    }

    pub(super) fn collab(&mut self, chat: &mut Chat, item: &Value) -> ToolDetail {
        let states = &item["agentsStates"];
        let previous = self
            .items
            .get(text(item, "id"))
            .and_then(|id| chat.tool(id))
            .and_then(|tool| match &tool.detail {
                Some(ToolDetail::Agent { children, .. }) => Some(children.as_slice()),
                _ => None,
            })
            .unwrap_or_default();
        let mut children = Vec::new();
        let mut ids = Vec::new();
        for id in list(item, "receiverThreadIds")
            .filter_map(Value::as_str)
            .chain(
                states
                    .as_object()
                    .into_iter()
                    .flat_map(|states| states.keys().map(String::as_str)),
            )
            .chain(previous.iter().map(|child| child.id.as_str()))
        {
            if !is_name(id) || ids.contains(&id) {
                continue;
            }
            ids.push(id);
            let child = self.child(id);
            if text(item, "tool") == "spawnAgent"
                && child.model.is_empty()
                && let Some(model) = words(item, "model")
            {
                child.model = model;
            }
            let reported = &states[id];
            match text(reported, "status") {
                "pendingInit" => child.update(ToolState::Preparing),
                "running" => child.update(ToolState::Running),
                "completed" => child.update(ToolState::Done),
                "errored" | "notFound" => child.update(ToolState::Failed),
                "interrupted" | "shutdown" => child.update(ToolState::Stopped),
                _ => {}
            }
            if let Some(message) = reported["message"].as_str().filter(|s| !s.is_empty()) {
                start_of(message, MOST_TARGET * 2).clone_into(&mut child.text);
            }
            if let Some(shown) = child.shown(id) {
                children.push(shown);
            }
            if ids.len() == MOST_CHILDREN {
                break;
            }
        }
        refresh_children(chat, &children);
        delegation(text(item, "tool"), children)
    }
}

fn delegation(name: &str, latest: Vec<ChatChild>) -> ToolDetail {
    let mut detail = ToolDetail::helper(name);
    if let ToolDetail::Agent { children, .. } = &mut detail {
        *children = latest;
    }
    detail
}

pub(super) fn refresh_children(chat: &mut Chat, latest: &[ChatChild]) {
    if latest.is_empty() {
        return;
    }
    chat.change_children(|child| {
        if let Some(new) = latest.iter().find(|new| new.id == child.id) {
            child.clone_from(new);
        }
    });
}

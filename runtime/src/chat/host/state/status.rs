//! What the agent does right now, and its helpers.

use super::Chat;
use crate::chat::{
    facts::{ChatNow, ChatState},
    host::agents::codex,
    items::{ChatBody, ChatItem},
    steps::{ChatHelper, ToolDetail, ToolState},
};

/// What an agent does, as far as its chat shows it.
#[derive(Default)]
pub(in crate::chat::host) enum Doing {
    #[default]
    Away,
    Rests,
    Works(Option<ChatNow>),
}

impl Chat {
    pub(in crate::chat::host) fn works(&self) -> bool {
        matches!(self.state(), ChatState::Working | ChatState::Asking)
    }

    /// Whether a stop is for the turn that runs, and not for one before it.
    pub(in crate::chat::host) fn can_stop(&self, revision: u64) -> bool {
        self.works() && (self.turn_since..=self.told.revision).contains(&revision)
    }

    /// Whether the turn that runs, or that begins now, is about this message and nothing else that a person wrote.
    pub(in crate::chat::host) fn is_about(&self, message: &str) -> bool {
        let Some(read) = self.items.iter().rposition(|item| item.id == message) else {
            return self.queue.out().eq([message]);
        };
        let more =
            |item: &ChatItem| matches!(item.body, ChatBody::Person { .. } | ChatBody::Turn { .. });
        !self.queue.any_out() && !self.items[read + 1..].iter().any(more)
    }

    pub(in crate::chat::host) fn does(&mut self, doing: Doing) {
        if matches!(self.state(), ChatState::Idle | ChatState::Away) {
            self.turn_since = self.told.revision + 1;
        }
        self.doing = doing;
    }

    pub(super) fn state(&self) -> ChatState {
        match self.doing {
            _ if !self.linked => ChatState::Away,
            Doing::Away => ChatState::Away,
            _ if !self.asks.is_empty() => ChatState::Asking,
            Doing::Works(_) => ChatState::Working,
            Doing::Rests => ChatState::Idle,
        }
    }

    /// What the agent does right now, unless its words show it already.
    pub(super) fn now(&self) -> Option<&ChatNow> {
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
    pub(in crate::chat::host) fn helpers(&self) -> (Vec<ChatHelper>, u32) {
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
                && tool.name != codex::DELEGATION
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

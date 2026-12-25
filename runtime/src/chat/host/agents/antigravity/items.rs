//! What Antigravity says and does.

use serde_json::Value;

use super::{
    Antigravity, MOST_SHOWN,
    tools::{content_text, described, news, pictures_of},
};
use crate::chat::{
    facts::ChatNow,
    host::{
        agents::bodies::{answer, reasoning},
        json::{text, words},
        mcp::visible_content,
        mention::pictured,
        pictures,
        places::Places,
        state::Chat,
    },
    items::{ChatBody, ChatPicture},
    steps::ToolState,
};

impl Antigravity {
    pub(super) fn told(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        if self.turn.is_some() {
            return;
        }
        let content = &update["content"];
        let (more, image) = match text(content, "type") {
            "text" => (text(content, "text"), None),
            "image" => ("", Some(pictures::of(content).unwrap_or_default())),
            _ => return,
        };
        self.finish_writing(chat);
        if let Some(item) = self.told.clone()
            && let Some(ChatBody::Person { text, pictures, .. }) = chat.body(&item)
        {
            let words = format!("{text}{more}");
            let pictures = pictures.iter().cloned().chain(image).collect();
            chat.put(&item, pictured(&words, None, pictures));
        } else {
            self.told = Some(chat.push(at, pictured(more, None, image.into_iter().collect())));
        }
    }

    pub(super) fn write(&mut self, chat: &mut Chat, update: &Value, at: u64, thought: bool) {
        let content = &update["content"];
        if thought && !visible_content(content) {
            return;
        }
        if !thought && text(content, "type") == "image" {
            self.told = None;
            self.finish_writing(chat);
            self.show_pictures(chat, at, vec![pictures::of(content).unwrap_or_default()]);
            return;
        }
        let Some(more) = content_text(update).filter(|more| !more.is_empty()) else {
            return;
        };
        self.told = None;
        if self.turn.is_some() {
            self.now = Some(if thought {
                ChatNow::Thinking
            } else {
                ChatNow::Writing
            });
        }
        if let Some(item) = &self.writing
            && chat
                .body(item)
                .is_some_and(|body| matches!(body, ChatBody::Reasoning { .. }) == thought)
        {
            chat.grow(item, more);
        } else {
            self.finish_writing(chat);
            let body = if thought {
                reasoning(more, self.turn.is_some())
            } else {
                answer(more, self.turn.is_some())
            };
            self.writing = Some(chat.push(at, body));
        }
    }

    pub(super) fn finish_writing(&mut self, chat: &mut Chat) {
        if let Some(item) = self.writing.take() {
            chat.finish_text(&item);
        }
    }

    fn show_pictures(&mut self, chat: &mut Chat, at: u64, pictures: Vec<ChatPicture>) {
        if self.shown.len() >= MOST_SHOWN {
            self.shown.clear();
        }
        let new = pictures
            .into_iter()
            .filter(|picture| picture.name.is_empty() || self.shown.insert(picture.name.clone()));
        let (pictures, text) = (new.collect::<Vec<_>>(), String::new());
        if !pictures.is_empty() {
            chat.push(at, ChatBody::Pictures { pictures, text });
        }
    }

    pub(super) fn tool(&mut self, chat: &mut Chat, update: &Value, at: u64) {
        let Some(id) = words(update, "toolCallId") else {
            return;
        };
        let item = self.item_of(chat, &id, update, at);
        let (looked_at, for_person) = pictures_of(update);
        self.show_pictures(chat, at, for_person);
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        let asking = chat.asks.iter().any(|ask| ask.item.as_ref() == Some(&item));
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, update, &places);
            if let Some(looked_at) = looked_at {
                tool.pictures = looked_at;
            }
            if stopped
                && (tool.state.is_open() || tool.state == ToolState::Failed)
                && !tool.in_background()
            {
                tool.state = ToolState::Stopped;
            } else if asking && tool.state.is_open() {
                tool.state = ToolState::Asking;
            }
        });
        let Some(tool) = chat.tool(&item) else {
            return;
        };
        if self.turn.is_some() && !stopped && !tool.in_background() {
            if tool.state.is_open() && self.writing.is_none() {
                self.now = Some(ChatNow::Tool { item });
            } else if matches!(&self.now, Some(ChatNow::Tool { item: active }) if active == &item) {
                self.now = Some(ChatNow::Thinking);
            }
        }
    }

    pub(super) fn item_of(&mut self, chat: &mut Chat, id: &str, update: &Value, at: u64) -> String {
        if let Some(item) = self.items.get(id) {
            return item.clone();
        }
        self.told = None;
        self.finish_writing(chat);
        self.items.show(chat, id, at, described(update))
    }
}

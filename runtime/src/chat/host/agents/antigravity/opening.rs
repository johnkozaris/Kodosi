//! How a conversation of Antigravity begins, or goes on where it was, and what stands in the way.

use serde_json::{Value, json};

use super::{Antigravity, Offers, SIGN_IN, failed};
use crate::{
    chat::{
        facts::ChatFacts,
        host::{
            agents::bodies::failed_note,
            json::{list, text, words},
            state::Chat,
        },
        items::{ChatGiven, ChatNote},
    },
    text::Text,
};

const SIGNED_OUT: i64 = -32000;

impl Antigravity {
    fn session_params(&self, mut params: Value) -> Value {
        params["cwd"] = json!(self.folder);
        params["mcpServers"] = json!([]);
        params
    }

    pub(super) fn hello(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let resume = words(&event["start"], "resume");
        let same = resume.is_some() && resume == self.conversation;
        let started = &event["started"];
        let capabilities = &started["agentCapabilities"];
        *self = Self {
            offers: Offers {
                unrestricted: list(event, "arguments")
                    .any(|argument| argument == "--dangerously-skip-permissions"),
                pictures: capabilities
                    .pointer("/promptCapabilities/image")
                    .and_then(Value::as_bool)
                    == Some(true),
            },
            folder: text(event, "folder").to_owned(),
            start: event.get("start").cloned().unwrap_or(Value::Null),
            starting: true,
            ..Self::default()
        };
        let facts = ChatFacts {
            agent: Some(Self::NAME.to_owned()),
            draft_key: crate::chat::facts::draft_key(Self::NAME, resume.as_deref()),
            folder: Some(self.folder.clone()).filter(|folder| !folder.is_empty()),
            ..ChatFacts::default()
        };
        chat.greeted(same, facts);
        chat.set_commands([]);
        if !can_reopen(event) {
            self.fail_restore(chat, at, "");
        } else if let Some(conversation) = resume {
            let params = self.session_params(json!({"sessionId": conversation}));
            self.conversation = Some(conversation);
            self.calls
                .ask("session/load", params, |agent, chat, at, loaded| {
                    let other = loaded.is_ok_and(|loaded| {
                        let id = loaded.get("sessionId");
                        id.is_some_and(|id| id.as_str() != agent.conversation.as_deref())
                    });
                    match loaded {
                        _ if other => agent.fail_restore(chat, at, ""),
                        Ok(loaded) => agent.opened(chat, loaded),
                        Err(error) if is_signed_out(error) => agent.sign_in(chat, at),
                        Err(error) => agent.fail_restore(chat, at, text(error, "message")),
                    }
                });
        } else {
            let params = self.session_params(json!({}));
            self.calls
                .ask("session/new", params, |agent, chat, at, made| match made {
                    Ok(made) => {
                        agent.conversation = words(made, "sessionId");
                        agent.opened(chat, made);
                        agent.say_first(chat);
                    }
                    Err(error) if is_signed_out(error) => agent.sign_in(chat, at),
                    Err(error) => {
                        failed(chat, error, at);
                        agent.starting = false;
                        agent.conversation = None;
                    }
                });
        }
    }

    /// The conversation is there. It starts once it works as the person chose.
    fn opened(&mut self, chat: &mut Chat, result: &Value) {
        let key = crate::chat::facts::draft_key(Self::NAME, self.conversation.as_deref());
        chat.change_facts(|facts| facts.draft_key = key);
        self.finish_writing(chat);
        self.took(chat, result);
        self.starting = self.choose(result);
    }

    /// Has the agent start with the words that it was started with.
    fn say_first(&self, chat: &mut Chat) {
        let first = text(&self.start, "prompt").trim();
        if first.is_empty() {
            return;
        }
        let first = chat.enqueue(first.to_owned().into(), None, Vec::new(), false);
        if self.starting
            && let Some(first) = first
        {
            chat.give(&first, ChatGiven::Turn);
        }
    }

    fn sign_in(&mut self, chat: &mut Chat, at: u64) {
        self.starting = false;
        chat.push(at, ChatNote::SignedOut);
        self.conversation = None;
        self.clear_plan(chat);
        self.calls.tell(SIGN_IN, Value::Null);
    }

    fn fail_restore(&mut self, chat: &mut Chat, at: u64, reason: &str) {
        chat.linked = false;
        self.starting = false;
        self.conversation = None;
        let error = cannot_reopen().in_language(crate::text::language());
        chat.push(at, failed_note(&error, reason));
    }
}

/// Whether the agent can open the conversation again that it was started with, if any.
pub(in crate::chat::host) fn can_reopen(hello: &Value) -> bool {
    text(&hello["start"], "resume").is_empty()
        || hello.pointer("/started/agentCapabilities/loadSession") == Some(&json!(true))
}

pub(in crate::chat::host) fn cannot_reopen() -> Text {
    text!("Antigravity CLI could not reopen this conversation.")
}

pub(in crate::chat::host) fn is_signed_out(error: &Value) -> bool {
    error["code"] == SIGNED_OUT
}

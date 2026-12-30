//! The messages of people to Codex.

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Codex, IMPLEMENT, commands::Input, threads::Follows};
use crate::chat::{
    facts::ChatMode,
    host::{
        MOST_TEXT,
        agents::bodies::own_words,
        json::{list, said_in, text, words},
        mention::pictured,
        pictures,
        queue::Waiting,
        state::Chat,
    },
    items::{ChatBody, ChatGiven},
    steps::ToolState,
};
use crate::text::Text;

/// The message that Codex has.
pub(super) struct Handed {
    pub(super) queued: String,
    pub(super) text: String,
    /// It was for the turn that runs, and nobody knows yet whether that took it.
    pub(super) asks: bool,
}

/// Why Codex did not take a message.
pub(super) fn refusal(error: &Value) -> Text {
    let error = words(error, "message").map(|words| own_words(&words));
    error.unwrap_or_else(crate::network::not_sent)
}

fn question_reply(said: &str) -> Option<String> {
    let mut message = said.trim();
    if message.starts_with("# Context from my IDE setup:\n") {
        message = message
            .rsplit_once("\n## My request for Codex:\n")?
            .1
            .trim();
    }
    let json = message
        .strip_prefix("<send_user_message_question_reply>")?
        .strip_suffix("</send_user_message_question_reply>")?;
    if json.len() > MOST_TEXT {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let replies = value
        .as_array()
        .map_or(std::slice::from_ref(&value), Vec::as_slice);
    let mut display = String::new();
    for reply in replies {
        let question = reply["question"].as_str()?;
        let answer = reply["answer"].as_str()?;
        if text(reply, "questionItemId").is_empty() || question.is_empty() {
            return None;
        }
        if !display.is_empty() {
            display.push_str("\n\n");
        }
        display.push_str(question);
        display.push('\n');
        display.push_str(answer);
    }
    (!display.is_empty()).then_some(display)
}

fn input(text: &str, pictures: &[String]) -> Value {
    let words = (!text.is_empty() || pictures.is_empty())
        .then(|| json!({"type": "text", "text": text, "text_elements": []}));
    words
        .into_iter()
        .chain(
            pictures
                .iter()
                .map(|path| json!({"type": "localImage", "path": path})),
        )
        .collect()
}

impl Codex {
    fn refused(&mut self, chat: &mut Chat, queued: &str, error: &Value) {
        if self
            .handed
            .take_if(|handed| handed.queued == queued)
            .is_some()
        {
            chat.queue.refuse(queued, refusal(error));
        }
    }

    /// Sends the next message into the turn that runs.
    pub(super) fn steer(&mut self, chat: &mut Chat, thread: &str) {
        let turn = self.turn.as_ref();
        let turn = turn.filter(|turn| !turn.stopped && !turn.refuses_messages);
        let Some(turn) = turn.and_then(|turn| turn.id.clone()) else {
            return;
        };
        // A turn ends with the step that the person refused.
        let refused = matches!(
            chat.items().last().map(|item| &item.body),
            Some(ChatBody::Tool { tool }) if tool.state == ToolState::Denied
        );
        let Some(next) = chat.queue.next(true).filter(|next| {
            !refused && (next.literal || !next.said.trim_start().starts_with(['/', '!']))
        }) else {
            return;
        };
        let handed = Handed {
            queued: next.shown.id.clone(),
            text: next.said.clone(),
            asks: true,
        };
        let params = json!({
            "threadId": thread,
            "expectedTurnId": turn,
            "clientUserMessageId": Uuid::now_v7(),
            "input": input(&next.said, &next.pictured),
        });
        let queued = handed.queued.clone();
        chat.queue.goes_out(&queued);
        self.handed = Some(handed);
        self.calls
            .ask("turn/steer", params, move |codex, chat, _, reply| {
                codex.steered(chat, &queued, &turn, reply.is_ok());
            });
    }

    fn steered(&mut self, chat: &mut Chat, queued: &str, turn: &str, accepted: bool) {
        let handed = self.handed.as_mut();
        let Some(handed) = handed.filter(|handed| handed.queued == queued) else {
            return;
        };
        let known = self.turn.as_mut();
        let known = known.filter(|known| known.id.as_deref() == Some(turn));
        if accepted && known.is_some() {
            handed.asks = false;
            chat.give(queued, ChatGiven::Step);
            return;
        }
        self.handed = None;
        if accepted {
            chat.queue.remove(queued);
        } else {
            chat.queue.take_back(queued);
            if let Some(turn) = known {
                turn.refuses_messages = true;
            }
        }
    }

    /// Starts a turn with the next message, or runs the command that it is.
    pub(super) fn start(&mut self, chat: &mut Chat, thread: &str) {
        while let Some(next) = chat.queue.next(false).cloned() {
            if self.takes(chat, thread, &next) {
                return;
            }
        }
    }

    /// `false` when Codex gets nothing of this message, so the next one has its turn.
    fn takes(&mut self, chat: &mut Chat, thread: &str, next: &Waiting) -> bool {
        let queued = &next.shown.id;
        let plan = match Input::parse(&next.said, next.literal) {
            Ok(Input::Message) => None,
            Ok(Input::Plan(words)) => Some(words),
            Ok(Input::Goal(goal)) => {
                self.begin(chat, thread, queued, goal);
                return true;
            }
            Ok(Input::Settings(settings)) => {
                self.pick(chat, queued, settings);
                return true;
            }
            Ok(Input::Call(method, params)) if self.run(chat, thread, queued, method, &params) => {
                return true;
            }
            Ok(Input::Call(..) | Input::Terminal) => {
                chat.queue.in_terminal(queued);
                return false;
            }
            Err(error) => {
                chat.queue.give_back(queued, error);
                return false;
            }
        };
        let implements = next.literal && next.said == IMPLEMENT;
        let mode = if plan.is_some() {
            self.plan_settings(chat)
        } else {
            implements.then(|| self.default_settings(chat)).flatten()
        };
        if plan.is_some() && mode.is_none() {
            // The message waits while Codex still tells of its modes.
            let waits = self.loading_modes
                || matches!(self.follows, Follows::Asked | Follows::RetryAfterReply);
            if !waits {
                let reason = text!("Codex needs a model to start a plan.");
                chat.queue.give_back(queued, reason);
            }
            return waits;
        }
        let text = plan.unwrap_or(&next.said);
        chat.queue.goes_out(queued);
        self.handed = Some(Handed {
            queued: queued.clone(),
            text: text.to_owned(),
            asks: false,
        });
        if plan == Some("") && next.pictured.is_empty() {
            let params = json!({"threadId": thread, "collaborationMode": mode});
            self.only_plan(queued.clone(), params);
            return true;
        }
        let mut params = json!({
            "threadId": thread,
            "clientUserMessageId": Uuid::now_v7(),
            "input": input(text, &next.pictured),
        });
        if let Some(mode) = mode {
            params["collaborationMode"] = mode;
        }
        chat.give(queued, ChatGiven::Turn);
        let queued = queued.clone();
        self.calls
            .ask("turn/start", params, move |codex, chat, _, reply| {
                if let Err(error) = reply {
                    codex.refused(chat, &queued, error);
                }
            });
        true
    }

    /// `/plan` without words changes the mode, and no turn starts.
    fn only_plan(&mut self, queued: String, params: Value) {
        self.calls.ask(
            "thread/settings/update",
            params,
            move |codex, chat, at, reply| match reply {
                Ok(_) => {
                    codex.handed.take_if(|handed| handed.queued == queued);
                    chat.ran(&queued, at);
                    codex.command_tail = Some(queued);
                    // Codex itself tells of it only with the first turn.
                    chat.change_facts(|facts| facts.mode = Some(ChatMode::Plan));
                }
                Err(error) => codex.refused(chat, &queued, error),
            },
        );
    }

    pub(super) fn said_by_person(
        &mut self,
        chat: &mut Chat,
        item: &Value,
        at: u64,
    ) -> Option<String> {
        let said = said_in(item);
        let pictures = list(item, "content")
            .filter_map(|part| match text(part, "type") {
                "localImage" => Some(pictures::sent(part)),
                "image" => Some(pictures::of(part).unwrap_or_default()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if said.is_empty() && pictures.is_empty() {
            return None;
        }
        let body = |by| {
            let mut body = pictured(&said, by, pictures);
            let mut parts = list(item, "content")
                .filter(|part| !matches!(text(part, "type"), "skill" | "mention"));
            if let ChatBody::Person { text: display, .. } = &mut body
                && let Some(answer) = question_reply(&said)
                && parts.next().is_some()
                && parts.next().is_none()
            {
                *display = answer;
            }
            body
        };
        let handed = self.handed.take_if(|handed| handed.text == said);
        let queued = handed.map(|handed| handed.queued);
        // Codex counts the items of an old thread anew each time, but keeps the name that a message came with.
        let id = words(item, "clientId").unwrap_or_else(|| text(item, "id").to_owned());
        Some(chat.said(&id, queued, at, body))
    }
}

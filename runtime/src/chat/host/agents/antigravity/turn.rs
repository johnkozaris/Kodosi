//! A turn of Antigravity: the message that it gets, what it does with it, and how it ends.

use base64::Engine as _;
use serde_json::{Value, json};

use super::{Antigravity, failed, settings::invalid_choice};
use crate::{
    chat::{
        facts::ChatNow,
        host::{
            agents::bodies::own_words,
            command::slash,
            json::{text, words},
            mention::{picture, pictured, with_pictures},
            state::Chat,
        },
        items::{ChatBody, ChatGiven, ChatPicture, TurnEnd},
    },
    files::Picture,
};

pub(super) struct Turn {
    at: u64,
    pub(super) stopped: bool,
    /// The message that it answers. The one before has no end of its own then.
    prompt: String,
    /// That message, until the first word about it.
    handed: Option<Handed>,
}

struct Handed {
    text: String,
    pictures: Vec<ChatPicture>,
}

impl Antigravity {
    /// The agent has something to say about the message that it got last, so it read it.
    pub(super) fn begin(&mut self, chat: &mut Chat, at: u64) {
        let Some(turn) = &mut self.turn else { return };
        let Some(Handed { text, pictures }) = turn.handed.take() else {
            return;
        };
        let prompt = turn.prompt.clone();
        self.told = None;
        self.finish_writing(chat);
        // Antigravity has no name for it, so after a new start it counts as the owner's.
        chat.said("", Some(prompt), at, |by| pictured(&text, by, pictures));
    }

    pub(super) fn cancel(&mut self, chat: &mut Chat) {
        let (Some(conversation), Some(turn)) = (&self.conversation, &mut self.turn) else {
            return;
        };
        if !turn.stopped {
            turn.stopped = true;
            self.now = None;
            chat.finish_open(false, |_, tool| !tool.in_background());
            self.calls
                .tell("session/cancel", json!({"sessionId": conversation}));
        }
    }

    fn prompt(&self, said: String, paths: &[String]) -> (String, Vec<Value>, Vec<ChatPicture>) {
        if !self.offers.pictures {
            let text = with_pictures(&said, paths);
            let prompt = vec![json!({"type": "text", "text": text})];
            return (text, prompt, Vec::new());
        }
        let (pictures, images): (Vec<_>, Vec<_>) = paths
            .iter()
            .filter_map(|path| Some((picture(path), image(path)?)))
            .unzip();
        let prompt = (!said.is_empty() || images.is_empty())
            .then(|| json!({"type": "text", "text": said}))
            .into_iter()
            .chain(images)
            .collect();
        (said, prompt, pictures)
    }

    /// The agent has answered this message.
    fn end_turn(&mut self, chat: &mut Chat, prompt: &str, result: Result<&Value, &Value>, at: u64) {
        if self.turn.as_ref().is_none_or(|turn| turn.prompt != prompt) {
            return;
        }
        if result.is_ok_and(|result| text(result, "stopReason") != "cancelled") {
            self.begin(chat, at);
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        if turn.handed.is_some() {
            chat.queue.take_back(prompt);
        }
        self.now = None;
        self.finish_writing(chat);
        let end = match result.map(|result| text(result, "stopReason")) {
            Ok("end_turn") => TurnEnd::Done,
            Ok("cancelled") => TurnEnd::Stopped,
            Ok("refusal") => TurnEnd::Refused,
            Ok(_) => TurnEnd::Failed,
            Err(_) if turn.stopped => TurnEnd::Stopped,
            Err(error) => {
                failed(chat, error, at);
                TurnEnd::Failed
            }
        };
        chat.finish_open(end == TurnEnd::Done, |_, tool| !tool.in_background());
        let ms = at.saturating_sub(turn.at);
        chat.push(at, ChatBody::Turn { end, ms });
        chat.close_asks(|_| true);
    }

    /// Hands the next message over, or runs the command that it is.
    pub(super) fn send(&mut self, chat: &mut Chat) {
        let into_turn = self.turn.is_some();
        while let (Some(conversation), Some(next)) =
            (self.conversation.clone(), chat.queue.next(into_turn))
        {
            if into_turn && slash(&next.said).is_some() {
                return;
            }
            let queued = next.shown.id.clone();
            match self.configuration(&next.said, next.literal) {
                Ok(None) => {
                    let (text, prompt, pictures) = self.prompt(next.said.clone(), &next.pictured);
                    let params = json!({"sessionId": conversation, "prompt": prompt});
                    self.prompted(chat, &queued, Handed { text, pictures });
                    self.calls
                        .ask("session/prompt", params, move |agent, chat, at, result| {
                            agent.end_turn(chat, &queued, result, at);
                        });
                    return;
                }
                Ok(Some((method, params))) => {
                    chat.queue.goes_out(&queued);
                    chat.give(&queued, ChatGiven::Turn);
                    self.calls
                        .ask(method, params, move |agent, chat, at, set| match set {
                            _ if !chat.queue.is_out(&queued) => {}
                            Ok(set) => {
                                agent.took(chat, set);
                                chat.ran(&queued, at);
                            }
                            Err(error) => {
                                let reason = words(error, "message");
                                let reason = reason.map(|words| own_words(&words));
                                let reason = reason.unwrap_or_else(invalid_choice);
                                chat.queue.give_back(&queued, reason);
                            }
                        });
                    return;
                }
                Err(error) => chat.queue.give_back(&queued, error),
            }
        }
    }

    /// The agent gets this message now. In a running turn it reads it at its next step.
    fn prompted(&mut self, chat: &mut Chat, queued: &str, handed: Handed) {
        if let Some(turn) = &mut self.turn {
            queued.clone_into(&mut turn.prompt);
            turn.handed = Some(handed);
            chat.queue.goes_out(queued);
            chat.give(queued, ChatGiven::Step);
        } else {
            let at = crate::clock::now_ms();
            self.turn = Some(Turn {
                at,
                stopped: false,
                prompt: queued.to_owned(),
                handed: Some(handed),
            });
            self.now = Some(ChatNow::Thinking);
            self.begin(chat, at);
        }
    }
}

fn image(file: &str) -> Option<Value> {
    let picture = Picture::new(std::fs::read(file).ok()?.into()).ok()?;
    Some(json!({
        "type": "image",
        "mimeType": picture.format.media_type(),
        "data": crate::pipe::BASE64.encode(&picture.bytes),
    }))
}

//! The messages and commands of people to Codex.

use serde_json::{Value, json};

use super::{Codex, Follows, Handed, IMPLEMENT};
use crate::chat::{
    host::{
        MOST_TARGET, MOST_TEXT,
        agents::bodies::answer,
        command::slash,
        json::{list, said_in, text, words},
        mention::pictured,
        pictures,
        state::Chat,
    },
    items::{ChatBody, ChatGiven},
    steps::ToolState,
};

pub(super) enum Input<'a> {
    Message,
    Plan(&'a str),
    Call(&'static str, Value),
    Terminal,
}

impl<'a> Input<'a> {
    pub(super) fn parse(line: &'a str, literal: bool) -> Result<Self, crate::text::Text> {
        let Some((name, args)) = slash(line).filter(|_| !literal) else {
            return Ok(Self::Message);
        };
        Ok(match (name, args) {
            ("plan", words) => Self::Plan(words),
            ("compact", "") => Self::Call("thread/compact/start", json!({})),
            ("compact", _) => return Err(text!("Codex /compact takes no arguments.")),
            ("rename", title) if !title.is_empty() && !title.contains(char::is_control) => {
                Self::Call("thread/name/set", json!({"name": title}))
            }
            ("review", words) => {
                let mut args = words.split_whitespace();
                let target = match (args.next(), args.next(), args.next()) {
                    (None | Some("--uncommitted"), None, _) => json!({"type":"uncommittedChanges"}),
                    (Some("--base"), Some(branch), None) => {
                        json!({"type":"baseBranch","branch":branch})
                    }
                    (Some("--commit"), Some(sha), None) => json!({"type":"commit","sha":sha}),
                    _ if words.starts_with('-') => return Ok(Self::Terminal),
                    _ => json!({"type":"custom","instructions":words}),
                };
                Self::Call(
                    "review/start",
                    json!({"delivery":"inline", "target":target}),
                )
            }
            ("goal", "") => Self::Call("thread/goal/get", json!({})),
            ("skills", "") => Self::Call("skills/list", json!({})),
            _ if name.bytes().all(|letter| {
                letter.is_ascii_lowercase()
                    || letter.is_ascii_digit()
                    || matches!(letter, b'-' | b'_')
            }) =>
            {
                Self::Terminal
            }
            _ => Self::Message,
        })
    }
}

/// The settings of a line that changes how Codex works. Typed into its terminal, the line would go to
/// whatever stands there: a message that somebody left half-written, or an open question.
pub(super) fn changed_settings(line: &str) -> Option<Value> {
    let (name, args) = slash(line)?;
    let mut settings = json!({});
    for word in args.split_whitespace() {
        let (key, value) = match (name, word.split_once('=')) {
            ("model", None) => ("model", word),
            ("model", Some(("--reasoning", effort))) => ("effort", effort),
            ("model", Some(("--speed", "fast"))) => ("serviceTier", "priority"),
            ("model", Some(("--speed", _))) => ("serviceTier", "default"),
            ("permissions", None) => ("permissions", word),
            ("permissions", Some(("--approval-policy", policy))) => ("approvalPolicy", policy),
            ("permissions", Some(("--reviewer", reviewer))) => ("approvalsReviewer", reviewer),
            _ => return None,
        };
        settings[key] = json!(value);
    }
    Some(settings)
}

/// Why Codex did not take a message.
fn refusal(error: &Value) -> String {
    words(error, "message")
        .unwrap_or_else(|| text!("The message did not go out. Send it again.").to_string())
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
    /// Codex ran a command that it has a call for.
    fn ran(
        &mut self,
        chat: &mut Chat,
        queued: &str,
        method: &str,
        at: u64,
        reply: Result<&Value, &Value>,
    ) {
        if !chat.queue.is_out(queued) {
            return;
        }
        let result = match reply {
            Ok(result) => result,
            Err(error) => return chat.queue.give_back(queued, refusal(error)),
        };
        if method == "review/start" {
            chat.queue.remove(queued);
            if text(&result["turn"], "status") == "inProgress" {
                self.enter_review(text(&result["turn"], "id"));
            }
            return;
        }
        chat.ran(queued, at);
        self.command_tail = Some(queued.to_owned());
        let reply = match method {
            "thread/goal/get" => {
                let goal = &result["goal"];
                if goal.is_null() {
                    text!("No goal is set.").to_string()
                } else {
                    format!("{}: {}", text(goal, "status"), text(goal, "objective"))
                }
            }
            "skills/list" => {
                let skills = list(result, "data")
                    .filter(|row| Some(text(row, "cwd")) == chat.facts().folder.as_deref())
                    .flat_map(|row| list(row, "skills"))
                    .filter(|skill| skill["enabled"] == true)
                    .filter_map(|skill| words(skill, "name"))
                    .filter(|name| !name.contains('`') && !name.contains(char::is_control))
                    .take(crate::chat::host::MOST_COMMANDS)
                    .map(|name| format!("`${name}`"))
                    .collect::<Vec<_>>();
                if skills.is_empty() {
                    text!("No skills available.").to_string()
                } else {
                    skills.join("\n")
                }
            }
            _ => return,
        };
        self.command_tail = Some(chat.push(at, answer(&reply, false)));
    }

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
        let Some(next) = chat.queue.next().filter(|next| {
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
        while let Some(next) = chat.queue.next() {
            let queued = next.shown.id.clone();
            let (said, literal, pictured) =
                (next.said.clone(), next.literal, next.pictured.clone());
            let plan = match Input::parse(&said, literal) {
                Ok(Input::Message) => None,
                Ok(Input::Plan(words)) => Some(words),
                Ok(Input::Call(method, params))
                    if self.run(chat, thread, &queued, method, &params) =>
                {
                    return;
                }
                Ok(Input::Call(..) | Input::Terminal) => {
                    chat.queue.in_terminal(&queued);
                    continue;
                }
                Err(error) => {
                    chat.queue.give_back(&queued, error.to_string());
                    continue;
                }
            };
            let mode = if plan.is_some() {
                let mode = self.plan_settings(chat);
                if mode.is_none() {
                    if self.loading_modes
                        || matches!(self.follows, Follows::Asked | Follows::RetryAfterReply)
                    {
                        return;
                    }
                    let reason = text!("Codex needs a model to start a plan.");
                    chat.queue.give_back(&queued, reason.to_string());
                    continue;
                }
                mode
            } else {
                let implements = literal && said == IMPLEMENT;
                implements.then(|| self.default_settings(chat)).flatten()
            };
            chat.queue.goes_out(&queued);
            let text = plan.unwrap_or(&said);
            self.handed = Some(Handed {
                queued: queued.clone(),
                text: text.to_owned(),
                asks: false,
            });
            if plan == Some("") && pictured.is_empty() {
                let params = json!({"threadId": thread, "collaborationMode": mode});
                self.calls.ask(
                    "thread/settings/update",
                    params,
                    move |codex, chat, _, reply| match reply {
                        Ok(_) => {
                            codex.handed.take_if(|handed| handed.queued == queued);
                            chat.queue.remove(&queued);
                        }
                        Err(error) => codex.refused(chat, &queued, error),
                    },
                );
                return;
            }
            let mut params = json!({"threadId": thread, "input": input(text, &pictured)});
            if let Some(mode) = mode {
                params["collaborationMode"] = mode;
            }
            chat.give(&queued, ChatGiven::Turn);
            self.calls
                .ask("turn/start", params, move |codex, chat, _, reply| {
                    if let Err(error) = reply {
                        codex.refused(chat, &queued, error);
                    }
                });
            return;
        }
    }

    /// `false` when only the terminal can run this command now.
    fn run(
        &mut self,
        chat: &mut Chat,
        thread: &str,
        queued: &str,
        method: &'static str,
        params: &Value,
    ) -> bool {
        let mut params = params.clone();
        if method == "skills/list" {
            let folder = chat.facts().folder.as_deref();
            let Some(folder) = folder.filter(|folder| folder.len() < MOST_TARGET) else {
                return false;
            };
            params["cwds"] = json!([folder]);
        } else {
            params["threadId"] = json!(thread);
        }
        chat.queue.goes_out(queued);
        chat.give(queued, ChatGiven::Turn);
        let queued = queued.to_owned();
        self.calls
            .ask(method, params, move |codex, chat, at, reply| {
                codex.ran(chat, &queued, method, at, reply);
            });
        true
    }

    pub(super) fn said_by_person(
        &mut self,
        chat: &mut Chat,
        item: &Value,
        at: u64,
    ) -> Option<String> {
        let said = said_in(item, "content");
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
        if let Some(handed) = self.handed.take_if(|handed| handed.text == said) {
            chat.read(&handed.queued, at, body);
            return Some(handed.queued);
        }
        chat.queue.rests = false;
        let by = self.reverted_by.remove(text(item, "id"));
        Some(chat.push(at, body(by)))
    }
}

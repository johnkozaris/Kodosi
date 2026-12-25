//! What the server of an agent has not finished yet, and how the terminal shows that.

use std::collections::HashMap;

use serde_json::Value;

use super::report;

#[derive(Default)]
pub(super) struct Open {
    /// The methods of the calls that have no answer.
    pub(super) calls: HashMap<u64, String>,
    reply: Option<Reply>,
    /// The questions of the agent, and whether each is a form.
    pub(super) asks: HashMap<String, bool>,
    ended: Option<&'static str>,
    shown: Option<&'static str>,
}

impl Open {
    fn works(&self) -> bool {
        self.calls.values().any(|method| method == "session/prompt")
    }

    pub(super) fn is_busy(&self) -> bool {
        self.works() || !self.asks.is_empty()
    }

    pub(super) fn begin_turn(&mut self, prompt: u64, session: Value) {
        self.ended = None;
        self.reply = Some(Reply {
            prompt,
            session,
            notice: Some(String::new()),
        });
    }

    /// The agent said more in its answer.
    pub(super) fn hears(&mut self, params: &Value) {
        if let Some(reply) = &mut self.reply {
            reply.update(params);
        }
    }

    /// Nothing is open any more, because the server ended.
    pub(super) fn close(self) {
        let mut closed = Self {
            shown: self.shown,
            ..Self::default()
        };
        closed.show();
    }

    /// `true` when no other prompt runs.
    pub(super) fn end_turn(&mut self, prompt: u64, result: Option<&mut Value>) -> bool {
        let reply = self.reply.take_if(|reply| reply.prompt == prompt);
        self.ended = Some("state=error");
        if let Some(result) = result {
            if result["stopReason"] == "end_turn"
                && reply.is_some_and(|reply| reply.quota_reached())
            {
                result["stopReason"] = "quota_reached".into();
            }
            match result["stopReason"].as_str() {
                Some("end_turn") => self.ended = Some("state=done"),
                Some("cancelled") => self.ended = None,
                _ => {}
            }
        }
        !self.works()
    }

    pub(super) fn show(&mut self) {
        let state = if self.asks.values().any(|form| !form) {
            "state=blocked:kind=permission"
        } else if !self.asks.is_empty() {
            "state=blocked:kind=question"
        } else if self.works() {
            "state=working"
        } else {
            self.ended.unwrap_or("state=idle")
        };
        if self.shown != Some(state) {
            self.shown = Some(state);
            report(state);
        }
    }
}

/// The answer to a prompt. The agent only says there that its quota is reached.
struct Reply {
    prompt: u64,
    session: Value,
    notice: Option<String>,
}

impl Reply {
    fn update(&mut self, params: &Value) {
        let Some(notice) = &mut self.notice else {
            return;
        };
        let update = &params["update"];
        if params["sessionId"] != self.session || update["sessionUpdate"] != "agent_message_chunk" {
            return;
        }
        let content = &update["content"];
        if content["type"] == "text"
            && let Some(text) = content["text"].as_str()
            && notice.len() + text.len() <= 256
        {
            notice.push_str(text);
        } else {
            self.notice = None;
        }
    }

    fn quota_reached(&self) -> bool {
        const LIMIT: &str =
            "⚠ Individual quota reached. Please upgrade your subscription to increase your limits.";
        let notice = self.notice.as_deref().map(str::trim);
        let Some(rest) = notice.and_then(|notice| notice.strip_prefix(LIMIT)) else {
            return false;
        };
        rest.is_empty()
            || rest.strip_prefix(" Resets in ").is_some_and(|time| {
                time.starts_with(|c: char| c.is_ascii_digit())
                    && time
                        .chars()
                        .all(|c| c.is_ascii_digit() || "dhms .".contains(c))
            })
    }
}

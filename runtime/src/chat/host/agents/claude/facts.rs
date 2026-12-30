//! What Claude says about itself: its model, its mode, its folder, and how much it used.

use serde_json::Value;

use super::{Claude, asks::mode};
use crate::{
    agents::USUAL_EFFORT,
    chat::{
        facts::ChatContext,
        host::{
            json::{list, text, words},
            state::Chat,
        },
    },
};

impl Claude {
    pub(super) fn fact(&mut self, chat: &mut Chat, kind: &str, event: &Value) {
        match kind {
            "mode" => {
                self.saw_mode(chat, event);
                if let Some(background) = event["background"].as_u64() {
                    chat.change_facts(|facts| {
                        facts.background = u32::try_from(background).unwrap_or(u32::MAX);
                    });
                }
            }
            "measure" => measure(chat, event),
            "model" => {
                self.switched(chat, event);
                self.typed_model = words(event, "typed").or_else(|| self.typed_model.take());
            }
            "effort" => {
                self.effort = words(event, "effort");
                let effort = self.effort.clone().filter(|e| e != USUAL_EFFORT);
                chat.change_facts(|facts| facts.effort = effort);
            }
            "cwd" => chat.change_facts(|facts| {
                facts.folder = words(event, "cwd").or_else(|| facts.folder.take());
            }),
            _ => {}
        }
    }

    pub(super) fn saw_mode(&mut self, chat: &mut Chat, event: &Value) {
        let name = text(event, "mode");
        self.ways.saw(name, text(event, "from"));
        chat.change_facts(|facts| facts.mode = mode(name).or(facts.mode));
    }

    pub(super) fn switched(&mut self, chat: &mut Chat, event: &Value) {
        if let Some(model) = words(event, "model") {
            self.model = Some(model.clone());
            chat.change_facts(|facts| facts.model = Some(model));
        }
    }
}

/// What the line that started Claude gives for this option.
pub(super) fn started_with<'a>(hello: &'a Value, option: &str) -> Option<&'a str> {
    let mut arguments = list(hello, "arguments").filter_map(Value::as_str);
    while let Some(argument) = arguments.next() {
        if argument == option {
            return arguments.next();
        }
        let value = argument.strip_prefix(option);
        if let Some(value) = value.and_then(|value| value.strip_prefix('=')) {
            return Some(value);
        }
    }
    None
}

pub(super) fn measure(chat: &mut Chat, usage: &Value) {
    chat.change_facts(|facts| {
        if let Some(window) = usage.pointer("/context/window").and_then(Value::as_u64) {
            facts.context = Some(ChatContext::of(
                usage
                    .pointer("/context/tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or_default(),
                window,
            ));
        }
        let limits = usage.get("limits").or_else(|| usage.get("rateLimits"));
        if let Some(limits) =
            limits.filter(|limits| limits.as_array().is_some_and(|l| !l.is_empty()))
        {
            facts.limits = crate::agents::claude_limits(limits);
        }
        facts.cost = usage
            .pointer("/cost/usd")
            .and_then(Value::as_f64)
            .filter(|cost| cost.is_finite() && *cost >= 0.0)
            .or(facts.cost);
    });
}

//! What Codex works with: its model, its mode and its limits.

use serde_json::{Value, json};

use super::{Codex, messages::refusal};
use crate::{
    chat::{
        facts::{ChatContext, ChatFacts, ChatMode},
        host::{
            agents::{Change, bodies::failed_note},
            command::slash,
            json::{list, text, words},
            state::Chat,
        },
    },
    text::Text,
};

impl Codex {
    pub(super) fn plan_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let mask = self.plan_mode.as_ref();
        let model = mask.and_then(|mask| words(mask, "model"));
        let effort = mask.and_then(|mask| mask.get("reasoning_effort")).cloned();
        Some(mode_settings(
            "plan",
            &model.or_else(|| facts.model.clone())?,
            &effort.unwrap_or_else(|| json!(facts.effort)),
        ))
    }

    /// How Codex works when it does not plan.
    pub(super) fn default_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let known = self.default_mode.clone();
        let (model, effort) =
            known.or_else(|| Some((facts.model.clone()?, facts.effort.clone())))?;
        Some(mode_settings("default", &model, &json!(effort)))
    }

    pub(super) fn saw_settings(&mut self, settings: &Value) {
        if let Some(tier) = settings.get("serviceTier") {
            self.fast = Some(matches!(tier.as_str(), Some("priority" | "ultrafast")));
        }
        if text(&settings["collaborationMode"], "mode") == "plan" {
            return;
        }
        if let Some(model) = words(settings, "model") {
            let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
            self.default_mode = Some((model, effort));
        }
    }

    /// A new model, effort or permission for the conversation, from the line that says it. `false` when
    /// the line says something else, or when no conversation is there yet.
    pub(super) fn change_settings(&mut self, line: &str) -> bool {
        let Some(settings) = changed_settings(line).filter(|_| self.thread.is_some()) else {
            return false;
        };
        self.changed = None;
        self.choose(settings, true, |codex, chat, at, chosen| {
            codex.changed = Some(match chosen {
                // The line names no effort for another model. The chat knows it.
                Ok(chosen) if chosen.get("model").is_some() => Change::Done,
                Ok(_) => Change::Went,
                Err(error) => {
                    chat.push(at, failed_note(error, ""));
                    Change::Refused
                }
            });
        });
        true
    }

    /// Has Codex work with these settings from now on. Its server takes any model, and the next message to
    /// an unknown one fails. So its list decides first. `keeps_effort` says that another model comes with
    /// the effort of the last one, as far as it has that.
    pub(super) fn choose(
        &mut self,
        settings: Value,
        keeps_effort: bool,
        then: impl FnOnce(&mut Self, &mut Chat, u64, Result<Value, Text>) + Send + 'static,
    ) {
        if settings.get("model").is_none() && settings.get("effort").is_none() {
            return self.update(settings, then);
        }
        self.choosing += 1;
        let thread = self.thread.clone();
        let params = json!({"includeHidden": true});
        self.calls
            .ask("model/list", params, move |codex, chat, at, models| {
                codex.choosing -= 1;
                if codex.thread != thread {
                    return;
                }
                let Ok(models) = models else {
                    return codex.update(settings, then);
                };
                match offered(models, settings, chat.facts(), keeps_effort) {
                    Ok(settings) => codex.update(settings, then),
                    Err(error) => then(codex, chat, at, Err(error)),
                }
            });
    }

    fn update(
        &mut self,
        settings: Value,
        then: impl FnOnce(&mut Self, &mut Chat, u64, Result<Value, Text>) + Send + 'static,
    ) {
        // It counts for the work after a plan too.
        if let Some((model, effort)) = &mut self.default_mode {
            *model = words(&settings, "model").unwrap_or_else(|| std::mem::take(model));
            *effort = words(&settings, "effort").or_else(|| effort.take());
        }
        let thread = self.thread.clone();
        let mut params = settings.clone();
        params["threadId"] = json!(thread);
        let method = "thread/settings/update";
        self.calls
            .ask(method, params, move |codex, chat, at, reply| {
                if codex.thread != thread {
                    return;
                }
                if reply.is_ok() {
                    chat.change_facts(|facts| {
                        facts.model = words(&settings, "model").or_else(|| facts.model.take());
                        facts.effort = words(&settings, "effort").or_else(|| facts.effort.take());
                    });
                }
                let chosen = reply.map(|_| settings).map_err(refusal);
                then(codex, chat, at, chosen);
            });
    }
}

/// These settings, if the list of Codex has them. Another model comes with an effort that it has.
fn offered(
    models: &Value,
    mut settings: Value,
    facts: &ChatFacts,
    keeps_effort: bool,
) -> Result<Value, Text> {
    let unknown = || text!("Choose one of the values offered by this agent.");
    let named = words(&settings, "model");
    let model = named.clone().or_else(|| facts.model.clone());
    let Some(model) = list(models, "data").find(|row| words(row, "model") == model) else {
        return if named.is_none() {
            Ok(settings)
        } else {
            Err(unknown())
        };
    };
    let usual = words(model, "defaultReasoningEffort");
    let own = levels(model);
    let has = |effort: &String| usual.as_ref() == Some(effort) || own.contains(effort);
    match words(&settings, "effort") {
        Some(effort) if !has(&effort) => return Err(unknown()),
        None if named.is_some() => {
            let last = list(models, "data").find(|row| words(row, "model") == facts.model);
            let last = last.map_or_default(levels);
            let now = facts.effort.as_ref();
            let mut less = last.iter().rev().skip_while(|level| Some(*level) != now);
            let kept = less.find(|level| {
                // No lower effort is a part of this one. It is a way to work.
                has(level) || now.is_some_and(|now| now == "persistent")
            });
            let kept = kept.filter(|level| keeps_effort && has(level));
            settings["effort"] = json!(kept.or(usual.as_ref()));
        }
        _ => {}
    }
    Ok(settings)
}

/// The efforts of a model, from the least to the most.
fn levels(model: &Value) -> Vec<String> {
    let levels = list(model, "supportedReasoningEfforts");
    levels
        .filter_map(|level| words(level, "reasoningEffort"))
        .collect()
}

/// The settings of a line that changes how Codex works. Typed into its terminal, the line would go to
/// whatever stands there: a message that somebody left half-written, or an open question.
pub(super) fn changed_settings(line: &str) -> Option<Value> {
    let (name, args) = slash(line)?;
    let mut settings = json!({});
    for word in args.split_whitespace() {
        let (key, value) = match (name, word.split_once('=')) {
            ("model", None) if !word.starts_with('-') && settings.get("model").is_none() => {
                ("model", word)
            }
            ("model", Some(("--reasoning", effort))) => ("effort", effort),
            ("model", Some(("--speed", "fast"))) => ("serviceTier", "priority"),
            ("model", Some(("--speed", "standard"))) => ("serviceTier", "default"),
            ("permissions", None) => ("permissions", word),
            ("permissions", Some(("--approval-policy", policy))) => ("approvalPolicy", policy),
            ("permissions", Some(("--reviewer", reviewer))) => ("approvalsReviewer", reviewer),
            _ => return None,
        };
        settings[key] = json!(value);
    }
    Some(settings)
}

fn mode_settings(mode: &str, model: &str, effort: &Value) -> Value {
    json!({
        "mode": mode,
        "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
    })
}

pub(super) fn describe(chat: &mut Chat, thread: &Value) {
    chat.change_facts(|facts| {
        facts.model = words(thread, "model").or_else(|| facts.model.take());
        facts.effort = words(thread, "reasoningEffort").or_else(|| facts.effort.take());
        facts.folder = words(thread, "cwd").or_else(|| facts.folder.take());
    });
}

pub(super) fn settings(chat: &mut Chat, settings: &Value) {
    let sandbox = settings
        .get("sandboxPolicy")
        .or_else(|| settings.get("sandbox"))
        .unwrap_or(&Value::Null);
    let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
    let mode = if text(&settings["collaborationMode"], "mode") == "plan" {
        Some(ChatMode::Plan)
    } else if text(settings, "approvalsReviewer") != "user"
        && !text(settings, "approvalsReviewer").is_empty()
    {
        Some(ChatMode::Auto)
    } else {
        match (text(settings, "approvalPolicy"), text(sandbox, "type")) {
            ("never", "dangerFullAccess") => Some(ChatMode::Unrestricted),
            ("never", _) => Some(ChatMode::Rules),
            (_, "readOnly") => Some(ChatMode::Ask),
            (_, "workspaceWrite") => Some(ChatMode::Edits),
            _ => None,
        }
    };
    chat.change_facts(|facts| {
        facts.model = words(settings, "model").or_else(|| facts.model.take());
        facts.effort = effort.or_else(|| facts.effort.take());
        facts.folder = words(settings, "cwd").or_else(|| facts.folder.take());
        facts.mode = mode.or(facts.mode);
    });
}

/// How full the context is.
pub(super) fn used(chat: &mut Chat, usage: &Value) {
    let tokens = usage.pointer("/last/totalTokens").and_then(Value::as_u64);
    let window = usage["modelContextWindow"].as_u64();
    if let Some((tokens, window)) = tokens.zip(window) {
        chat.change_facts(|facts| facts.context = Some(ChatContext::of(tokens, window)));
    }
}

pub(super) fn limits(chat: &mut Chat, result: &Value) {
    let limits = crate::agents::codex_limits(result);
    if result.get("rateLimits").is_some() || result.get("rateLimitsByLimitId").is_some() {
        chat.change_facts(|facts| facts.limits = limits);
    }
}

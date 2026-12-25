//! What Codex works with: its model, its mode, its limits, and the commands that it offers.

use serde_json::{Value, json};

use super::{Codex, refused};
use crate::{
    agents::{Agent, Permissions},
    chat::{
        facts::{ChatCommand, ChatContext, ChatControl, ChatMode},
        host::{
            command::{native_command, slash},
            json::{text, words},
            state::Chat,
        },
    },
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
        let (Some(thread), Some(mut settings)) = (&self.thread, changed_settings(line)) else {
            return false;
        };
        // It counts for the work after a plan too.
        if let Some((model, effort)) = &mut self.default_mode {
            *model = words(&settings, "model").unwrap_or_else(|| std::mem::take(model));
            *effort = words(&settings, "effort").or_else(|| effort.take());
        }
        settings["threadId"] = json!(thread);
        let method = "thread/settings/update";
        self.calls.ask(method, settings, |_, chat, at, reply| {
            if let Err(error) = reply {
                chat.push(at, refused(error));
            }
        });
        true
    }
}

/// The settings of a line that changes how Codex works. Typed into its terminal, the line would go to
/// whatever stands there: a message that somebody left half-written, or an open question.
fn changed_settings(line: &str) -> Option<Value> {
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

/// The permissions of this mode, as somebody chooses them for a new session.
pub(super) const fn permissions(mode: Option<ChatMode>) -> Option<Permissions> {
    match mode {
        Some(ChatMode::Ask) => Some(Permissions::Ask),
        Some(ChatMode::Auto) => Some(Permissions::Auto),
        Some(ChatMode::Unrestricted) => Some(Permissions::Unrestricted),
        _ => None,
    }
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

pub(super) fn offer_commands(chat: &mut Chat) {
    let own = ["compact", "plan", "rename", "goal", "skills"].map(native_command);
    let review = ChatCommand {
        hint: "[--uncommitted | --base main | --commit <sha>]".to_owned(),
        ..native_command("review")
    };
    let settings = ["model", "fast", "permissions"].map(|name| ChatCommand {
        opens: Some(ChatControl::Model),
        ..native_command(name)
    });
    let in_terminal = Agent::Codex.known().terminal_commands;
    let in_terminal = in_terminal.split_whitespace().map(|name| ChatCommand {
        terminal: true,
        ..native_command(name)
    });
    let commands = own.into_iter().chain([review]).chain(settings);
    chat.set_commands(commands.chain(in_terminal));
}

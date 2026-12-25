//! What Copilot runs with, as the chat shows it: the model, the mode, the commands, how much is used.

use serde_json::Value;

use super::Copilot;
use crate::chat::{
    facts::{ChatCommand, ChatContext, ChatCredits, ChatMode},
    host::{
        command::{native_command, offered},
        json::{list, text, words},
        state::Chat,
    },
};

/// The commands that only the terminal of Copilot has, by its own help of 1.0.130. It does not tell its
/// extensions of them.
const IN_TERMINAL: [&str; 43] = [
    "agent",
    "ahp",
    "app",
    "ask",
    "changelog",
    "collect-debug-logs",
    "config",
    "copy",
    "delegate",
    "diagnose",
    "diff",
    "environments",
    "exit",
    "experimental",
    "feedback",
    "fork",
    "help",
    "ide",
    "instructions",
    "keep-alive",
    "limits",
    "login",
    "logout",
    "lsp",
    "move",
    "pr",
    "refine",
    "restart",
    "resume",
    "rewind",
    "search",
    "settings",
    "statusline",
    "subagents",
    "tasks",
    "terminal-setup",
    "theme",
    "update",
    "user",
    "version",
    "vim",
    "voice",
    "worktree",
];

/// What a conversation that is shown again does not say anew: the greeting has the present state of it.
pub(super) const OF_THE_PRESENT: [&str; 5] = [
    "session.model_change",
    "session.mode_changed",
    "session.permissions_changed",
    "session.usage_info",
    "session.context_cleared",
];

impl Copilot {
    pub(super) const fn mode(&self) -> Option<ChatMode> {
        if self.planning {
            Some(ChatMode::Plan)
        } else {
            self.permissions
        }
    }

    pub(super) fn fact(&mut self, chat: &mut Chat, kind: &str, data: &Value) {
        match kind {
            "session.usage_info" => chat.change_facts(|facts| facts.context = context(data)),
            "session.context_cleared" => chat.change_facts(|facts| facts.context = None),
            "session.context_changed" => {
                if let Some(folder) = words(data, "cwd") {
                    chat.change_facts(|facts| facts.folder = Some(folder));
                }
            }
            "session.model_change" => self.model_changed(chat, data),
            "session.mode_changed" => {
                self.planning = text(data, "newMode") == "plan";
                chat.change_facts(|facts| facts.mode = self.mode());
            }
            "session.permissions_changed" => {
                if let Some(changed) = permissions(text(data, "mode")) {
                    self.permissions = Some(changed);
                    chat.change_facts(|facts| facts.mode = self.mode());
                }
            }
            _ => {}
        }
    }

    /// Another model or another size of its context starts without the numbers of the last one.
    fn model_changed(&mut self, chat: &mut Chat, data: &Value) {
        let model = words(data, "newModel");
        let switched = model.is_some() && model != chat.facts().model;
        let tier = words(data, "contextTier");
        let resized = (switched || data.get("contextTier").is_some()) && self.tier != tier;
        if resized {
            self.tier = tier;
        }
        chat.change_facts(|facts| {
            if switched || resized {
                facts.context = None;
            }
            facts.model = model.or_else(|| facts.model.take());
            if switched || data.get("reasoningEffort").is_some() {
                facts.effort = words(data, "reasoningEffort");
            }
        });
    }
}

pub(super) fn commands(event: &Value) -> impl Iterator<Item = ChatCommand> {
    let own = ["compact", "plan", "clear", "new"].map(native_command);
    let in_terminal = IN_TERMINAL.map(|name| ChatCommand {
        terminal: true,
        ..native_command(name)
    });
    let offered = list(event, "commands").filter_map(offered);
    offered.chain(own).chain(in_terminal)
}

pub(super) fn credits(event: &Value) -> Option<ChatCredits> {
    let amount = |key: &str| {
        event
            .get(key)
            .and_then(Value::as_f64)
            .filter(|amount| amount.is_finite() && *amount >= 0.0)
    };
    Some(ChatCredits::of(
        amount("used")?,
        amount("limit").filter(|limit| *limit > 0.0),
    ))
}

pub(super) fn permissions(mode: &str) -> Option<ChatMode> {
    Some(match mode {
        "manual" => ChatMode::Ask,
        "assisted" => ChatMode::Auto,
        "allow-all" => ChatMode::Unrestricted,
        _ => return None,
    })
}

pub(super) fn context(usage: &Value) -> Option<ChatContext> {
    Some(ChatContext::of(
        usage.get("currentTokens")?.as_u64()?,
        usage
            .get("tokenLimit")?
            .as_u64()
            .filter(|limit| *limit > 0)?,
    ))
}

//! What Copilot runs with, as the chat shows it: the model, the mode, the commands, how much is used.

use serde_json::Value;

use super::Copilot;
use crate::chat::{
    facts::{ChatCommand, ChatContext, ChatControl, ChatCredits, ChatMode},
    host::{
        command::{native_command, offered},
        json::{list, text, words},
        state::Chat,
    },
};

/// The commands that Copilot does not tell its extensions of, with its own words for them, by its help of
/// 1.0.130.
pub(super) const COMPACT: (&str, &str) = (
    "compact",
    "Summarize conversation history to reduce context window usage",
);
pub(super) const PLAN: (&str, &str) = ("plan", "Create an implementation plan before coding");
const START_ANEW: [(&str, &str); 2] = [
    ("clear", "Abandon this session and start fresh"),
    ("new", "Start a new conversation"),
];
/// Those that only its terminal has.
const IN_TERMINAL: [(&str, &str); 43] = [
    ("agent", "Browse and select agents"),
    (
        "ahp",
        "Manage the hosts your sessions run on, and the sessions on them",
    ),
    ("app", "Try out the GitHub Copilot desktop app"),
    (
        "ask",
        "Ask a side question or reopen a recently cached answer without adding to history",
    ),
    ("changelog", "Display changelog for CLI versions"),
    (
        "collect-debug-logs",
        "Collect debug logs to a local .tgz file",
    ),
    ("config", "Open the configuration screen, or one area of it"),
    (
        "copy",
        "Copy the last response to the clipboard as markdown",
    ),
    (
        "delegate",
        "Send this session to GitHub and Copilot will create a PR",
    ),
    (
        "diagnose",
        "Analyze session logs, including why a permission request needed approval",
    ),
    ("diff", "Review the changes made in the current directory"),
    (
        "environments",
        "Open the Environments screen to manage incoming and outgoing connections",
    ),
    ("exit", "Exit the CLI"),
    ("experimental", "Show available experimental features"),
    (
        "feedback",
        "Report a bug or feature request as a public issue, or send private feedback",
    ),
    (
        "fork",
        "Fork the current session into a new session and switch to it",
    ),
    ("help", "Show help for interactive commands"),
    ("ide", "Connect to an IDE workspace"),
    ("instructions", "View and toggle custom instruction files"),
    ("keep-alive", "Prevent sleep this run"),
    ("limits", "View or edit session limits"),
    ("login", "Log in to Copilot"),
    (
        "logout",
        "Sign out of an account and delete its saved credentials",
    ),
    ("lsp", "Manage language server configuration"),
    (
        "move",
        "Move your uncommitted changes into a new git worktree and switch into it",
    ),
    ("pr", "Operate on pull requests for the current branch"),
    (
        "refine",
        "Rewrite a rough, stream-of-consciousness prompt into a clear one for review",
    ),
    (
        "restart",
        "Restart the CLI, restoring supported live sessions in this process",
    ),
    (
        "resume",
        "Switch sessions by ID, name, or shared session link",
    ),
    ("rewind", "Pick an earlier turn to rewind to"),
    ("search", "Search the conversation timeline"),
    (
        "settings",
        "Open the settings UI, show, set, or unset a single value",
    ),
    ("statusline", "Configure status line items"),
    (
        "subagents",
        "Configure each subagent's model and settings, or turn it on or off",
    ),
    (
        "tasks",
        "View subagents, background shells, and workflow runs",
    ),
    (
        "terminal-setup",
        "Configure terminal for multiline input support (shift+enter)",
    ),
    ("theme", "Open the color mode picker"),
    ("update", "Update the CLI to the latest version"),
    ("user", "Manage signed-in accounts"),
    (
        "version",
        "Display version information and check for updates",
    ),
    ("vim", "Toggle Vim mode for the input"),
    ("voice", "Manage voice mode"),
    (
        "worktree",
        "Create a new git worktree and switch into it, leaving your uncommitted changes behind",
    ),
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

/// Its list names these too, but its terminal does not know them.
const UNKNOWN: [&str; 3] = ["blame", "escalate", "subconscious"];
/// They widen what Copilot may do, so it takes them only from the person at its terminal.
pub(super) const OF_THE_PERSON: [&str; 4] = ["add-dir", "allow-all", "remove-dir", "yolo"];

pub(super) fn commands(event: &Value) -> impl Iterator<Item = ChatCommand> {
    let own = [COMPACT, PLAN].into_iter().chain(START_ANEW);
    let in_terminal = IN_TERMINAL.map(|command| ChatCommand {
        terminal: true,
        ..native_command(command)
    });
    let offered = list(event, "commands").filter_map(|command| {
        let mut command = offered(command).filter(|command| !UNKNOWN.contains(&&*command.name))?;
        if command.name == "allow-all" {
            command.opens = Some(ChatControl::Model);
        }
        command.terminal = command.opens.is_none() && OF_THE_PERSON.contains(&&*command.name);
        Some(command)
    });
    offered.chain(own.map(native_command)).chain(in_terminal)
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

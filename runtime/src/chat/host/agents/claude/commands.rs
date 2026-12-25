//! The commands of Claude.

use serde_json::Value;

use super::Claude;
use crate::chat::{
    facts::ChatControl,
    host::{command::offered, json::list, state::Chat},
};

/// The commands that show their answer only in the terminal, most of them until a key. Claude does not say so
/// itself: each was typed into Claude Code 2.1.358 without arguments. Only `chrome`,
/// `privacy-settings`, `remote-control` and `upgrade`, which need a subscription, stand here untried.
const VIEWS: [&str; 42] = [
    "add-dir",
    "auto-mode-setup",
    "autocompact",
    "btw",
    "bug",
    "chrome",
    "config",
    "diff",
    "effort",
    "export",
    "fast",
    "feedback",
    "goal",
    "help",
    "hooks",
    "ide",
    "keybindings",
    "login",
    "mcp",
    "memory",
    "mobile",
    "model",
    "passes",
    "permissions",
    "plugin",
    "powerup",
    "privacy-settings",
    "release-notes",
    "remote-control",
    "resume",
    "rewind",
    "sandbox",
    "scroll-speed",
    "setup-bedrock",
    "setup-vertex",
    "skills",
    "status",
    "tasks",
    "theme",
    "upgrade",
    "usage",
    "workflows",
];

impl Claude {
    pub(super) fn publish_commands(&self, chat: &mut Chat, event: &Value) {
        chat.set_commands(list(event, "commands").filter_map(|command| {
            let mut command = offered(command)?;
            if self.changing.is_some() && matches!(&*command.name, "config" | "settings") {
                command.opens = Some(ChatControl::Settings);
            }
            command.terminal = command.opens.is_none() && VIEWS.contains(&&*command.name);
            Some(command)
        }));
    }
}

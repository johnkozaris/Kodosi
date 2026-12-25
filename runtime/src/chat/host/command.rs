//! Commands that begin with a slash.

use serde_json::Value;

use super::{
    MOST_TARGET,
    cut::start_of,
    json::{text, words},
};
use crate::chat::facts::{ChatCommand, ChatControl};

pub(super) fn slash(text: &str) -> Option<(&str, &str)> {
    let line = text.trim().strip_prefix('/')?;
    let (name, args) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (!name.is_empty() && !name.contains(['/', '\\'])).then(|| (name, args.trim_start()))
}

pub(super) fn is_command(text: &str) -> bool {
    slash(text).is_some()
}

pub(super) fn plan_command(text: &str) -> Option<&str> {
    let ("plan", args) = slash(text)? else {
        return None;
    };
    Some(args)
}

/// A command of the agent itself. Any other one says where it comes from.
pub(super) fn native_command(name: &str) -> ChatCommand {
    ChatCommand {
        name: name.to_owned(),
        description: String::new(),
        origin: String::new(),
        hint: String::new(),
        opens: None,
        terminal: false,
    }
}

/// A command that the agent offers.
pub(super) fn offered(command: &Value) -> Option<ChatCommand> {
    let name = words(command, "name")?;
    Some(ChatCommand {
        opens: match name.as_str() {
            "model" | "effort" => Some(ChatControl::Model),
            "usage" | "context" => Some(ChatControl::Usage),
            _ => None,
        },
        description: start_of(text(command, "description"), MOST_TARGET).to_owned(),
        origin: words(command, "origin")
            .filter(|origin| origin != "builtin")
            .unwrap_or_default(),
        hint: words(command, "hint").unwrap_or_default(),
        ..native_command(&name)
    })
}

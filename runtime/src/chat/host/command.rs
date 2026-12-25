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

/// A command of the agent itself, with its own words for what it does. Any other one says where it comes from.
pub(super) fn native_command((name, description): (&str, &str)) -> ChatCommand {
    ChatCommand {
        name: name.to_owned(),
        description: description.to_owned(),
        origin: String::new(),
        hint: String::new(),
        opens: None,
        terminal: false,
    }
}

/// A command that the agent offers.
pub(super) fn offered(command: &Value) -> Option<ChatCommand> {
    let name = words(command, "name")?;
    let description = text(command, "description").split_whitespace();
    let description = description.collect::<Vec<_>>().join(" ");
    Some(ChatCommand {
        opens: match name.as_str() {
            "model" | "effort" => Some(ChatControl::Model),
            "usage" | "context" => Some(ChatControl::Usage),
            _ => None,
        },
        origin: words(command, "origin")
            .filter(|origin| origin != "builtin")
            .unwrap_or_default(),
        hint: words(command, "hint").unwrap_or_default(),
        ..native_command((&name, start_of(&description, MOST_TARGET)))
    })
}

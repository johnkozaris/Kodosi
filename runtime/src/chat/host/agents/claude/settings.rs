//! The commands and the settings that Claude offers.

use serde_json::Value;

use super::Claude;
use crate::chat::{
    facts::{ChatControl, ChatSetting, ChatSettingKind},
    host::{
        MOST_CHOICES, MOST_TARGET,
        command::offered,
        cut::start_of,
        json::{list, text, words},
        state::Chat,
    },
};

pub(super) fn setting(row: &Value) -> Option<ChatSetting> {
    let key = words(row, "key")?;
    let kind = match text(row, "kind") {
        "boolean" => ChatSettingKind::Toggle,
        "choice" => ChatSettingKind::Choice,
        "text" => ChatSettingKind::Text,
        "number" => ChatSettingKind::Number,
        _ => return None,
    };
    Some(ChatSetting {
        label: words(row, "label").unwrap_or_else(|| key.clone()),
        description: start_of(text(row, "description"), MOST_TARGET).to_owned(),
        kind,
        value: setting_words(row.get("value")?)?,
        options: list(row, "options")
            .filter_map(Value::as_str)
            .take(MOST_CHOICES)
            .map(|option| start_of(option, MOST_TARGET).to_owned())
            .collect(),
        locked: row["isLocked"] == true,
        refusal: None,
        key,
    })
}

fn setting_words(value: &Value) -> Option<String> {
    let words = match value {
        Value::Bool(on) => on.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(words) => start_of(words, MOST_TARGET).to_owned(),
        _ => return None,
    };
    Some(words)
}

pub(super) fn setting_value(setting: &ChatSetting, words: &str) -> Option<Value> {
    match setting.kind {
        ChatSettingKind::Toggle => words.parse::<bool>().ok().map(Value::Bool),
        ChatSettingKind::Number => {
            let words = words.trim();
            words
                .parse::<i64>()
                .map(Value::from)
                .or_else(|_| words.parse::<f64>().map(Value::from))
                .ok()
                .filter(Value::is_number)
        }
        ChatSettingKind::Choice => setting
            .options
            .iter()
            .any(|option| option == words)
            .then(|| Value::from(words)),
        ChatSettingKind::Text => Some(Value::from(words)),
    }
}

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
    "pro-trial-expired",
    "release-notes",
    "remote-control",
    "resume",
    "rewind",
    "sandbox",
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

    pub(super) fn was_set(&mut self, chat: &mut Chat, event: &Value) {
        let key = text(event, "key");
        let changing = self.changing.as_mut();
        let before = changing.and_then(|changing| changing.remove(key));
        let Some(setting) = chat.settings.iter_mut().find(|setting| setting.key == key) else {
            return;
        };
        if let Some(refusal) = words(event, "deny") {
            setting.refusal = Some(refusal);
            if let Some(before) = before {
                setting.value = before;
            }
        } else if let Some(value) = event.get("value").and_then(setting_words) {
            setting.value = value;
        }
    }
}

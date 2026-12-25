//! The model, the effort and the mode of Antigravity.

use serde_json::{Value, json};

use super::{Antigravity, failed};
use crate::{
    chat::{
        facts::{ChatCommand, ChatControl, ChatMode},
        host::{
            MOST_TARGET,
            command::{native_command, slash},
            cut::start_of,
            json::{list, text, words},
            state::Chat,
        },
    },
    text::Text,
};

const SET_OPTION: &str = "session/set_config_option";
const SET_MODE: &str = "session/set_mode";

/// A call that changes how the agent works.
type Change = (&'static str, Value);

impl Antigravity {
    /// Has the conversation work as the person chose who started it. `true` while the agent still
    /// changes its model.
    pub(super) fn choose(&mut self, opened: &Value) -> bool {
        let mode = self.start["mode"].as_str();
        let mode = mode.map(|mode| if mode.is_empty() { "default" } else { mode });
        if let (Some(mode), Some(conversation)) = (mode, &self.conversation)
            && opened.pointer("/modes/currentModeId") != Some(&json!(mode))
            && self.modes.iter().any(|offered| offered == mode)
        {
            let params = json!({"sessionId": conversation, "modeId": mode});
            self.adjust(SET_MODE, params);
        }
        let Some((method, params)) = self.chosen("model") else {
            self.choose_effort();
            return false;
        };
        self.calls.ask(method, params, |agent, chat, at, chosen| {
            agent.starting = false;
            match chosen {
                Ok(chosen) => {
                    agent.took(chat, chosen);
                    agent.choose_effort();
                }
                Err(error) => failed(chat, error, at),
            }
        });
        true
    }

    fn choose_effort(&mut self) {
        if let Some((method, params)) = self.chosen("effort") {
            self.adjust(method, params);
        }
    }

    /// The call for the value that the agent was started with, unless it has that already.
    fn chosen(&self, name: &str) -> Option<Change> {
        let value = words(&self.start, name)?;
        let offered = self.offers(name, &value) || name == "model" && self.models.contains(&value);
        let current = text(self.option(name)?, "currentValue");
        self.change_to(name, &value)
            .filter(|_| offered && current != value)
    }

    /// Changes how the agent works, and shows what came of it.
    fn adjust(&mut self, method: &str, params: Value) {
        self.calls
            .ask(method, params, |agent, chat, at, set| match set {
                Ok(set) => agent.took(chat, set),
                Err(error) => failed(chat, error, at),
            });
    }

    fn option(&self, name: &str) -> Option<&Value> {
        let category = match name {
            "effort" => "thought_level",
            "mode" if self.offers.unrestricted => return None,
            name => name,
        };
        self.options.iter().find(|option| {
            text(option, "category") == category || name == "model" && text(option, "id") == name
        })
    }

    fn values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let option = self.option(name);
        let modes = name == "mode" && option.is_none() && !self.offers.unrestricted;
        let modes = self.modes.iter().filter(move |_| modes);
        let values = option.into_iter().flat_map(choices);
        values
            .map(|choice| text(choice, "value"))
            .chain(modes.map(String::as_str))
    }

    fn offers(&self, name: &str, value: &str) -> bool {
        self.values(name).any(|offered| offered == value)
    }

    /// The call that gives a setting this value.
    fn change_to(&self, name: &str, value: &str) -> Option<Change> {
        let session = self.conversation.as_deref()?;
        if let Some(option) = self.option(name) {
            let id = text(option, "id");
            let params = json!({"sessionId": session, "configId": id, "value": value});
            return Some((SET_OPTION, params));
        }
        (name == "mode" && !self.offers.unrestricted)
            .then(|| (SET_MODE, json!({"sessionId": session, "modeId": value})))
    }

    /// Changes a setting as this line says, whatever the agent offers.
    pub(super) fn setting(&mut self, line: &str) -> bool {
        let change = changes(line).and_then(|(name, value)| self.change_to(name, value));
        let Some((method, params)) = change else {
            return false;
        };
        self.adjust(method, params);
        true
    }

    /// The call that runs this command, if it is one that Kodosi offers for the agent.
    pub(super) fn configuration(&self, line: &str, literal: bool) -> Result<Option<Change>, Text> {
        let Some((name, value)) = slash(line) else {
            return Ok(None);
        };
        if literal {
            return Err(text!(
                "This agent can't send a slash command as plain text."
            ));
        }
        if !matches!(name, "model" | "mode" | "effort")
            || self.advertised.iter().any(|command| command.name == name)
        {
            return Ok(None);
        }
        let change = self
            .change_to(name, value)
            .filter(|_| self.offers(name, value));
        change.ok_or_else(invalid_choice).map(Some)
    }

    pub(super) fn publish_commands(&self, chat: &mut Chat) {
        let controls = ["model", "effort", "mode"].into_iter().filter_map(|name| {
            let values = self.values(name).filter(|value| !value.is_empty());
            let values = values
                .take(crate::chat::host::MOST_CHOICES)
                .collect::<Vec<_>>();
            (!values.is_empty()).then(|| ChatCommand {
                opens: (name != "mode").then_some(ChatControl::Model),
                hint: start_of(&values.join(" | "), MOST_TARGET).to_owned(),
                ..native_command((name, ""))
            })
        });
        chat.set_commands(self.advertised.iter().cloned().chain(controls));
    }

    /// The agent says how it works now, and how it could.
    pub(super) fn took(&mut self, chat: &mut Chat, result: &Value) {
        let modes = &result["modes"];
        if modes.get("availableModes").is_some() {
            self.modes = names(modes, "availableModes", "id");
        }
        let models = &result["models"];
        if models.get("availableModels").is_some() {
            self.models = names(models, "availableModels", "modelId");
        }
        if let Some(options) = result["configOptions"].as_array() {
            self.options.clone_from(options);
            self.show_options(chat);
            if let Some(option) = self.option("mode") {
                self.show_mode(chat, text(option, "currentValue"));
            }
        }
        if let Some(mode) = modes["currentModeId"].as_str() {
            self.show_mode(chat, mode);
        }
        self.publish_commands(chat);
    }

    pub(super) fn show_options(&self, chat: &mut Chat) {
        let model = self.option("model");
        let effort = self.option("effort");
        let limits = self.plan.as_ref().zip(model).and_then(|(plan, option)| {
            let current = text(option, "currentValue");
            let choice = choices(option).find(|choice| text(choice, "value") == current)?;
            Some(plan.for_model(choice["name"].as_str()?, crate::clock::now_ms()))
        });
        chat.change_facts(|facts| {
            if let Some(model) = model.and_then(|option| words(option, "currentValue")) {
                facts.model = Some(model);
            }
            if let Some(effort) = effort.and_then(|option| words(option, "currentValue")) {
                facts.effort = Some(effort);
            }
            facts.limits = limits.unwrap_or_default();
        });
    }

    pub(super) fn show_mode(&self, chat: &mut Chat, mode: &str) {
        let mode = match mode {
            _ if self.offers.unrestricted => Some(ChatMode::Unrestricted),
            "default" => Some(ChatMode::Ask),
            "accept-edits" => Some(ChatMode::Edits),
            "plan" => Some(ChatMode::Plan),
            "auto" => Some(ChatMode::Auto),
            _ => None,
        };
        chat.change_facts(|facts| facts.mode = mode.or(facts.mode));
    }
}

pub(super) fn invalid_choice() -> Text {
    text!("Choose one of the values offered by this agent.")
}

/// The setting that this line changes, and to what.
pub(super) fn changes(line: &str) -> Option<(&str, &str)> {
    let (name, value) = slash(line).filter(|(_, value)| !value.is_empty())?;
    matches!(name, "model" | "effort" | "mode").then_some((name, value))
}

fn choices(option: &Value) -> impl Iterator<Item = &Value> {
    list(option, "options").flat_map(|entry| {
        if entry.get("value").is_some() {
            std::slice::from_ref(entry)
        } else {
            entry["options"].as_array().map_or(&[][..], Vec::as_slice)
        }
    })
}

fn names(value: &Value, entries: &str, key: &str) -> Vec<String> {
    let entries = list(value, entries).take(crate::chat::host::MOST_CHOICES);
    entries.filter_map(|entry| words(entry, key)).collect()
}

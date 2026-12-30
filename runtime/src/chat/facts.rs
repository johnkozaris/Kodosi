//! How an agent works: its state, its model, its commands and its settings.

use serde::{Deserialize, Serialize};

use super::is_zero;
#[cfg(feature = "host")]
use crate::agents::Agent;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatState {
    #[default]
    Away,
    Idle,
    Working,
    Asking,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatNow {
    Thinking,
    Waiting,
    Retrying,
    Writing,
    Tool { item: String },
    Compacting,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Written also without a value, because a conversation without a key ends the one before it.
    #[serde(default)]
    pub draft_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// What a person calls the model, when the list of the agent's models does not have this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ChatMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ChatContext>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<crate::agents::UsageLimit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credits: Option<ChatCredits>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub background: u32,
}

#[cfg(feature = "host")]
impl ChatFacts {
    /// What is known as soon as this agent is there, in this conversation.
    pub(super) fn of(agent: Agent, conversation: Option<&str>) -> Self {
        Self {
            agent: Some(agent.name().to_owned()),
            draft_key: draft_key(agent, conversation),
            ..Self::default()
        }
    }
}

#[cfg(feature = "host")]
pub(super) fn draft_key(agent: Agent, conversation: Option<&str>) -> Option<String> {
    let conversation = conversation.filter(|name| !name.is_empty())?;
    let agent = agent.name();
    Some(crate::hex::sha256_hex(
        format!("{agent}\0{conversation}").as_bytes(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatMode {
    Ask,
    Edits,
    Plan,
    Auto,
    Rules,
    Unrestricted,
}

#[cfg(feature = "host")]
impl ChatMode {
    /// The permissions of this mode, as somebody chooses them for a new session.
    pub(super) const fn permissions(self) -> Option<crate::agents::Permissions> {
        match self {
            Self::Ask => Some(crate::agents::Permissions::Ask),
            Self::Auto => Some(crate::agents::Permissions::Auto),
            Self::Unrestricted => Some(crate::agents::Permissions::Unrestricted),
            Self::Edits | Self::Plan | Self::Rules => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatContext {
    pub tokens: u64,
    pub window: u64,
    pub used: u8,
    pub level: crate::agents::UsageLevel,
}

#[cfg(feature = "host")]
impl ChatContext {
    pub(super) fn of(tokens: u64, window: u64) -> Self {
        let (used, level) = filled(tokens as f64, window as f64);
        Self {
            tokens,
            window,
            used,
            level,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCredits {
    pub used: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<u8>,
    pub level: crate::agents::UsageLevel,
}

#[cfg(feature = "host")]
impl ChatCredits {
    pub(super) fn of(used: f64, limit: Option<f64>) -> Self {
        let (share, level) = limit.map_or((None, crate::agents::UsageLevel::Normal), |limit| {
            let (share, level) = filled(used, limit);
            (Some(share), level)
        });
        Self {
            used,
            limit,
            share,
            level,
        }
    }
}

#[cfg(feature = "host")]
fn filled(part: f64, whole: f64) -> (u8, crate::agents::UsageLevel) {
    use crate::agents::UsageLevel;

    if !whole.is_finite() || whole <= 0.0 {
        return (0, UsageLevel::Normal);
    }
    let part = part.clamp(0.0, whole) * 100.0;
    let level = if part > whole * 85.0 {
        UsageLevel::Reached
    } else if part >= whole * 65.0 {
        UsageLevel::Near
    } else {
        UsageLevel::Normal
    };
    ((part / whole).round() as u8, level)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<ChatControl>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatControl {
    Model,
    Usage,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSetting {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub kind: ChatSettingKind,
    pub value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatSettingKind {
    Toggle,
    Choice,
    Text,
    Number,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPeer {
    pub terminal: String,
    pub name: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
}

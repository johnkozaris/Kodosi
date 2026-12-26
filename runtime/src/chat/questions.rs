//! What an agent asks, and what a person answers.

use serde::{Deserialize, Serialize};

use super::{facts::ChatMode, steps::ChatTool};
use crate::text::Text;

#[cfg(feature = "host")]
use super::host::MOST_TARGET;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatAsk {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    pub body: AskBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskBody {
    Terminal,
    Permission {
        tool: Box<ChatTool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        always: Option<AskAlways>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        helper: String,
        /// Why the agent wants it, in its own words.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    Question {
        questions: Vec<ChatQuestion>,
    },
    Plan {
        text: String,
        choices: Vec<PlanChoice>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatQuestion {
    pub question: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub header: String,
    pub options: Vec<ChatOption>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatOption {
    pub label: Text,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PlanChoice {
    Go,
    Ask,
    Edits,
    Auto,
    Alone,
    Helpers,
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AskAlways {
    Rule { text: String, session: bool },
    Mode { mode: ChatMode, session: bool },
}

#[cfg(feature = "host")]
impl AskAlways {
    pub(super) fn rule(text: String, session: bool) -> Option<Self> {
        // A tool preview may have been clipped at a UTF-8 boundary. A reusable
        // permission needs the entire subject.
        (!text.trim().is_empty()
            && text.len() <= MOST_TARGET - 4
            && !text.contains(char::is_control))
        .then_some(Self::Rule { text, session })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatAnswer {
    Allow,
    Always,
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Answers {
        answers: Vec<Vec<ChatPick>>,
    },
    Plan {
        choice: PlanChoice,
    },
}

/// What a person gives to a question: one of its options by its place, or words of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(untagged)]
pub enum ChatPick {
    Option(u32),
    Words(String),
}

#[cfg(feature = "host")]
impl ChatPick {
    pub(crate) fn is_blank(&self) -> bool {
        matches!(self, Self::Words(words) if words.trim().is_empty())
    }
}

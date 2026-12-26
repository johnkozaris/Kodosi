//! The conversation: what people and the agent said, and what happened between.

use serde::{Deserialize, Serialize};

use super::{from_note::FromNote, is_zero, steps::ChatTool};
use crate::text::Text;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatItem {
    pub id: String,
    pub at: u64,
    pub body: ChatBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatBody {
    Person {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_note: Option<FromNote>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<ChatPerson>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<ChatRelay>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mentions: Vec<ChatMention>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        handoff: Option<ChatMention>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<ChatPicture>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatFile>,
    },
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    Reasoning {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    CanvasFile {
        key: String,
        name: String,
    },
    Sources {
        sources: Vec<ChatSource>,
    },
    Tool {
        tool: Box<ChatTool>,
    },
    Pictures {
        pictures: Vec<ChatPicture>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    Turn {
        end: TurnEnd,
        ms: u64,
    },
    Note {
        note: ChatNote,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TurnEnd {
    Done,
    Stopped,
    Failed,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatNote {
    Compacted,
    Reverted,
    SignedOut,
    Recap {
        text: String,
    },
    Failed {
        error: Text,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatSource {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPicture {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatRelay {
    pub person: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub project: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatFile {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatMention {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPerson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueued {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_note: Option<FromNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ChatMention>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<ChatMention>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<ChatPicture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ChatFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ChatPerson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<ChatGiven>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChatGiven {
    Step,
    Turn,
}

//! The steps of an agent, and of its helpers.

use serde::{Deserialize, Serialize};

use super::{items::ChatPicture, questions::ChatQuestion};
use crate::text::Text;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatTool {
    pub name: String,
    pub kind: ToolKind,
    pub state: ToolState,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ToolDetail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<ChatPicture>,
    #[serde(skip)]
    pub picture_target: String,
    /// What the step says, such as "ran cargo test".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<crate::text::Text>,
    /// The same for the pictures it worked with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<crate::text::Text>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolKind {
    Command,
    Read,
    Edit,
    Write,
    Search,
    Web,
    Agent,
    Skill,
    Question,
    Plan,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ToolState {
    Preparing,
    Asking,
    Running,
    Done,
    Failed,
    Denied,
    Stopped,
}

impl ToolState {
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Preparing | Self::Asking | Self::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolDetail {
    Command {
        command: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        output: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        background: bool,
    },
    Change {
        files: Vec<FileChange>,
    },
    Output {
        text: String,
    },
    Mcp {
        server: String,
        tool: String,
        input: String,
        output: String,
        error: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<u64>,
    },
    Question {
        questions: Vec<ChatQuestion>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        answers: Vec<Text>,
    },
    Plan {
        text: String,
    },
    Agent {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        steps: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        doing: Option<ChatStep>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        said: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<ChatChild>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<ChangeLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLine {
    pub sign: ChangeSign,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSign {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatStep {
    pub kind: ToolKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatChild {
    pub id: String,
    pub name: String,
    pub model: String,
    pub state: ToolState,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatHelper {
    pub id: String,
    pub name: String,
    pub task: String,
    pub steps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<ChatStep>,
    pub said: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatTask {
    pub text: String,
    pub state: TaskState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Pending,
    Working,
    Done,
}

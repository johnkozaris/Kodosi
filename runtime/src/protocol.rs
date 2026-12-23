use crate::{Error, Result, text::Text};
use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub(crate) mod check;
mod command;
mod event;
mod meetings;
mod people;
mod power;
mod reply;
#[cfg(test)]
mod tests;
mod validate;

pub use command::{Command, CommandEnvelope};
pub use event::{Event, EventBody, control_answer};
pub use meetings::*;
pub use people::*;
pub use power::*;
pub use reply::{ErrorCause, Reply, SharedScreen};
pub(crate) use validate::MAX_LISTEN_TIME;

// Membership is a set. Reordering it during a refresh must not invalidate an owner's review.
pub(crate) fn same_participants(current: &[String], expected: &[String]) -> bool {
    current.len() == expected.len() && expected.iter().all(|person| current.contains(person))
}

pub const VERSION: u32 = 162;
include!(concat!(env!("OUT_DIR"), "/protocol_contract.rs"));
pub const MAX_COMMAND_BYTES: usize = 2 * 1024 * 1024;
pub const APPROVAL_WAIT: std::time::Duration = std::time::Duration::from_mins(5);
pub const APPROVAL_READ: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const MESSAGE_MAX_BYTES: usize = 1500;
pub(crate) const REPORT_NOTE_BYTES: usize = 1000;
pub(crate) fn other_version() -> Text {
    text!("Update Kodosi on both computers.")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatDraft {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub literal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

/// Where a person writes words that are not sent yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(
    tag = "in",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DraftPlace {
    /// A conversation in the chat of a session.
    Chat {
        session_id: String,
        #[check(conversation_key)]
        conversation: String,
    },
    Project {
        #[check(id)]
        project_id: String,
    },
    Dosi,
    /// The first words of a new session.
    Launcher,
}

impl DraftPlace {
    pub(crate) fn chat(session: Uuid, conversation: &str) -> Self {
        Self::Chat {
            session_id: session.to_string(),
            conversation: conversation.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_pixels: u32,
    pub cell_height_pixels: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushPlatform {
    Apns,
    Fcm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushEnvironment {
    Development,
    Production,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum BrowserCopyScope {
    Site(String),
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserSource {
    pub name: String,
    pub browser: String,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResizeIdentity {
    #[check(id)]
    pub request_id: String,
    #[check(id)]
    pub expected_runtime_incarnation_id: String,
    #[check(id)]
    pub subscription_id: String,
    #[check(not_zero)]
    pub subscription_generation: u64,
    #[check(not_zero)]
    pub surface_generation: u64,
    pub cols: u16,
    pub rows: u16,
    pub width_pixels: u32,
    pub height_pixels: u32,
    pub cell_width_pixels: u32,
    pub cell_height_pixels: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub attention: bool,
    pub unread: bool,
    pub connected_users: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined: Option<Joined>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_account: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub program_outside: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_note: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_settings: Option<crate::agents::AgentSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_live: Option<crate::agents::AgentLive>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_pending: Option<crate::agents::AgentSettings>,
    pub prompt: bool,
    pub repository: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_status: Option<crate::terminal::ProgramStatus>,
    pub working: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<crate::terminal::Waiting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<crate::terminal::TerminalContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<crate::canvas::Canvas>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::terminal::TerminalFace>,
    pub shown_face: crate::terminal::TerminalFace,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting_chat: bool,
    #[serde(default, skip_serializing_if = "crate::terminal::no_helpers")]
    pub helpers: u8,
    pub look: crate::terminal::TerminalLook,
    pub id: String,
    pub incarnation_id: String,
    pub kind: SessionKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_name: Option<String>,
    pub is_owner: bool,
    pub status: SessionStatus,
    pub connection_state: ConnectionState,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stalled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows_screen: bool,
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    pub shared_with: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::worktree::WorktreeChanges>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dosi: bool,
}

/// Who came to look at a session last, while this device looked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Joined {
    pub user_id: String,
    pub at: u64,
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    #[default]
    Away,
    Idle,
    Here,
    Kodosi,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum AppLifecycle {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    #[default]
    Local,
    Remote,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    #[default]
    Running,
    Reconnecting,
    Offline,
    Closing,
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    #[default]
    Local,
    Connecting,
    Connected,
    Offline,
    Blocked,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Talk {
    pub phase: TalkPhase,
    pub words: String,
    pub heard: bool,
    pub saying: String,
    pub low: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TalkPhase {
    #[default]
    Listening,
    Thinking,
    Speaking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Cue {
    Sound,
    Banner,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    Sending,
    Sent,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    App,
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalOutcome {
    Allowed,
    Refused,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderList {
    pub path: String,
    pub parent: Option<String>,
    pub home: String,
    pub folders: Vec<String>,
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionDetail {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

impl SessionDetail {
    pub(crate) const MOST_CHARS: usize = 512;

    #[cfg(feature = "host")]
    pub(crate) fn of(entry: &SessionEntry) -> Self {
        let folder = |folder: &Option<String>| {
            let folder = folder.clone();
            folder.filter(|folder| crate::terminal::is_valid_folder(folder))
        };
        let words = entry.activity.as_deref();
        Self {
            session_id: entry.id.clone(),
            working_dir: folder(&entry.working_dir),
            repository_dir: folder(&entry.repository_dir),
            summary: words.and_then(|words| crate::terminal::display_text(words, Self::MOST_CHARS)),
            program: entry.program.clone(),
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        parse_id(&self.session_id).is_ok()
            && self
                .working_dir
                .as_deref()
                .is_none_or(crate::terminal::is_valid_folder)
            && self
                .repository_dir
                .as_deref()
                .is_none_or(crate::terminal::is_valid_folder)
            && self
                .summary
                .as_deref()
                .is_none_or(|summary| crate::terminal::is_display_text(summary, Self::MOST_CHARS))
            && self
                .program
                .as_deref()
                .is_none_or(crate::agents::is_agent_name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum GitHubState {
    Ready,
    SignedOut,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryChoice {
    pub name: String,
    pub url: String,
    pub provider: String,
    pub folder: Option<String>,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryList {
    pub github: GitHubState,
    pub repositories: Vec<RepositoryChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FocusResult {
    pub session_id: String,
    pub request_id: String,
    pub runtime_incarnation_id: String,
    pub subscription_id: String,
    pub subscription_generation: u64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResizeResult {
    pub session_id: String,
    pub runtime_incarnation_id: String,
    #[serde(flatten)]
    pub identity: ResizeIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

pub fn answer_time(operation: &str) -> std::time::Duration {
    match operation {
        "auth.login.start" => crate::network::SIGN_IN_LIFE + std::time::Duration::from_mins(1),
        "auth.deleteAccount" => crate::network::DELETION_LIFE + std::time::Duration::from_mins(1),
        "project.act" => std::time::Duration::from_mins(1),
        "canvas.browser" | "canvas.document" | "canvas.desktop" => {
            std::time::Duration::from_mins(3)
        }
        "canvas.attach" | "dosi.send" => {
            message_wait(crate::terminal::MOST_FILE_BYTES) + std::time::Duration::from_mins(1)
        }
        "session.paste" => {
            message_wait(crate::terminal::MOST_PASTED_FILES * crate::terminal::MOST_FILE_BYTES)
                + std::time::Duration::from_mins(1)
        }
        "chat.send" => {
            message_wait(2 * crate::terminal::MOST_MESSAGE_BYTES)
                + std::time::Duration::from_mins(1)
        }
        "chat.picture" => message_wait(crate::terminal::MOST_FILE_BYTES),
        _ => std::time::Duration::from_secs(30),
    }
}

pub fn message_wait(bytes: usize) -> std::time::Duration {
    const SLOWEST_UPLOAD: u64 = 64 * 1024;
    std::time::Duration::from_secs(20)
        + std::time::Duration::from_millis(bytes as u64 * 1000 / SLOWEST_UPLOAD)
}

pub fn answers(operation: &str) -> bool {
    !matches!(
        operation,
        "document.send"
            | "document.close"
            | "notes.send"
            | "speech.feed"
            | "draft.save"
            | "draft.append"
    )
}

/// The first word of an operation.
pub(crate) fn area(operation: &str) -> &str {
    operation.split('.').next().unwrap_or(operation)
}

/// Whether an event of this kind answers a command.
pub fn is_final(kind: &str) -> bool {
    kind.starts_with("command.")
}

/// What an event says to the one who asked, if it answers this request.
pub fn answer(event: &Value, request: &str) -> Option<std::result::Result<Value, String>> {
    if event["requestId"] != request {
        return None;
    }
    match event["type"].as_str()? {
        "command.done" | "command.result" => Some(Ok(event.clone())),
        "command.error" => Some(Err(serde_json::from_value::<Text>(
            event["message"].clone(),
        )
        .map_or_else(
            |_| text!("That did not work.").to_string(),
            |text| text.to_string(),
        ))),
        _ => None,
    }
}

pub fn parse_id(value: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(value).map_err(|_| Error::Invalid("expected a UUID".to_owned()))?;
    if id.is_nil() || id.hyphenated().to_string() != value {
        return Err(Error::Invalid(
            "expected a canonical lowercase nonzero UUID".to_owned(),
        ));
    }
    Ok(id)
}

pub fn short_id(id: &str) -> &str {
    id.get(id.len().saturating_sub(6)..).unwrap_or(id)
}

pub fn refers_to(reference: &str, id: &str, name: &str) -> bool {
    !reference.is_empty()
        && (id == reference
            || (reference.len() >= 4 && id.ends_with(reference))
            || name.to_lowercase() == reference.to_lowercase())
}

pub fn referred<'a>(
    reference: &str,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<&'a str> {
    let matching = entries
        .into_iter()
        .filter(|(id, name)| refers_to(reference, id, name))
        .collect::<Vec<_>>();
    let exact = matching
        .iter()
        .filter(|(id, name)| *id == reference || *name == reference)
        .map(|(id, _)| *id)
        .collect::<Vec<_>>();
    if exact.len() == 1 {
        exact
    } else {
        matching.into_iter().map(|(id, _)| id).collect()
    }
}

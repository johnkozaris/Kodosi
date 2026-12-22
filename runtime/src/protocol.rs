use crate::{Error, Result, agents::Agent, text::Text};
use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) mod check;
mod command;
mod event;
#[cfg(test)]
pub(crate) mod tests;
mod validate;

pub use command::{Command, CommandEnvelope};
pub use event::{ErrorCause, Event, EventBody, control_answer};
pub(crate) use validate::MAX_LISTEN_TIME;

// Membership is a set. Reordering it during a refresh must not invalidate an owner's review.
pub(crate) fn same_participants(current: &[String], expected: &[String]) -> bool {
    current.len() == expected.len() && expected.iter().all(|person| current.contains(person))
}

pub const VERSION: u32 = 161;
include!(concat!(env!("OUT_DIR"), "/protocol_contract.rs"));
pub const MAX_COMMAND_BYTES: usize = 2 * 1024 * 1024;
pub const APPROVAL_WAIT: std::time::Duration = std::time::Duration::from_mins(5);
pub const APPROVAL_READ: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const MESSAGE_MAX_BYTES: usize = 1500;
pub(crate) const REPORT_NOTE_BYTES: usize = 1000;
pub(crate) fn other_version() -> Text {
    text!("Update Kodosi on both computers.")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PromptRecipient {
    pub agent: Agent,
    #[check(id)]
    pub incarnation_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MeetingTarget {
    #[check(id)]
    pub session_id: String,
    #[check(id)]
    pub incarnation_id: String,
    pub agent: Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum MeetingAction {
    Sources,
    Start {
        #[check(source)]
        source: String,
        notes: bool,
        #[serde(rename = "everyoneKnows")]
        #[check(that(|known| *known, "Confirm that everyone knows about the transcript."))]
        everyone_knows: bool,
    },
    Status,
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
pub enum MeetingReport {
    Sources {
        #[check(at_most(256), source)]
        apps: Vec<String>,
    },
    Off,
    Preparing,
    Recording {
        #[check(source)]
        source: String,
        #[check(path("transcript"))]
        file: String,
    },
    Stopping,
    Failed {
        #[check(text(4096))]
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Meeting {
    pub call: String,
    pub since: i64,
    pub source: String,
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ListenSide {
    You,
    Others,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListenWord {
    pub text: String,
    pub start: u32,
    pub end: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<u8>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub attention: bool,
    pub unread: bool,
    pub connected_users: Vec<String>,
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
    #[serde(skip)]
    pub title_program: Option<String>,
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

#[cfg(feature = "host")]
impl SessionEntry {
    pub(crate) fn started(
        id: Uuid,
        incarnation: Uuid,
        name: String,
        folder: &std::path::Path,
        owner: Option<String>,
        look: crate::terminal::TerminalLook,
    ) -> Self {
        Self {
            attention: false,
            unread: false,
            connected_users: vec![],
            program: None,
            program_account: None,
            program_outside: false,
            program_note: None,
            program_settings: None,
            program_live: None,
            program_pending: None,
            prompt: false,
            repository: false,
            title: None,
            title_program: None,
            program_status: None,
            working: false,
            waiting: None,
            activity: None,
            context: None,
            canvas: None,
            face: None,
            shown_face: crate::terminal::TerminalFace::Terminal,
            starting_chat: false,
            helpers: 0,
            look,
            id: id.to_string(),
            incarnation_id: incarnation.to_string(),
            kind: SessionKind::Local,
            name,
            working_dir: Some(folder.to_string_lossy().into_owned()),
            repository_dir: None,
            owner_user_id: owner,
            owner_name: None,
            host_device_id: None,
            host_name: None,
            is_owner: true,
            status: SessionStatus::Running,
            connection_state: ConnectionState::Local,
            stalled: false,
            direct: false,
            shows_screen: false,
            hidden: false,
            message: None,
            project_id: None,
            project_name: None,
            shared_with: vec![],
            restored_from: None,
            stopped: false,
            changes: None,
            dosi: false,
        }
    }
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    Local,
    Remote,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Running,
    Reconnecting,
    Offline,
    Closing,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    Local,
    Connecting,
    Connected,
    Offline,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Talk {
    pub phase: TalkPhase,
    pub words: String,
    pub heard: bool,
    pub saying: String,
    pub low: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum TalkPhase {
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

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "operation", content = "result", deny_unknown_fields)]
pub enum ProviderReply {
    #[serde(rename = "provider.discoverConversations")]
    Conversations(crate::provider::ConversationListPage),
    #[serde(rename = "provider.readConversation")]
    Conversation(crate::provider::ConversationPage),
    #[serde(rename = "provider.inspect")]
    Inspect(crate::provider::ProviderInfo),
    #[serde(rename = "provider.agents")]
    Agents(crate::agents::AgentCatalog),
    #[serde(rename = "provider.agentModels")]
    AgentModels(crate::agents::AgentModelsReply),
    #[serde(rename = "provider.usage")]
    Usage(crate::agents::AgentUsageReply),
    #[serde(rename = "provider.agentUpdates")]
    AgentUpdates(crate::agents::AgentUpdatesReply),
    #[serde(rename = "provider.installAgent")]
    InstallAgent(crate::agents::AgentTasksReply),
    #[serde(rename = "provider.updateAgent")]
    UpdateAgent(crate::agents::AgentTasksReply),
    #[serde(rename = "provider.agentTasks")]
    AgentTasks(crate::agents::AgentTasksReply),
    #[serde(rename = "provider.addAccount")]
    AddAccount(crate::agents::AgentAccount),
    #[serde(rename = "provider.choose")]
    Choice(crate::agents::AgentChoice),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SignInBrowser {
    System,
    App,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRequiredReason {
    SignedOut,
    Expired,
    Cancelled,
    AccountDeleted,
    AccountBanned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRestoringReason {
    Offline,
    Unavailable,
    UpdateRequired,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CredentialStore {
    Keychain,
    ProtectedFile,
    PrivateFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DeviceLinkOutcome {
    Approved,
    Cancelled,
    Expired,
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

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub verified: bool,
    pub identity_state: FriendIdentityState,
    pub invite_needed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum FriendIdentityState {
    Fixed,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Befriended {
    Accepted,
    Requested,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendRequestEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockedEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceEntry {
    pub device_id: String,
    pub label: String,
    pub cert_issued_at_ms: i64,
    pub recovery_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceReset {
    pub reset_id: String,
    pub device_label: String,
    pub this_device: bool,
    pub ready_at_ms: i64,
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeepAwake {
    #[default]
    Agents,
    Always,
    Never,
}

pub(crate) const WAKE_LINKS_MOST: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ComputerSystem {
    Mac,
    Windows,
    Linux,
}

#[cfg(feature = "host")]
impl ComputerSystem {
    pub(crate) const fn this() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeMedium {
    Cable,
    Radio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSetting {
    On,
    Off,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeLink {
    #[check(hardware)]
    pub hardware: String,
    pub medium: WakeMedium,
    #[check(ipv4)]
    pub address: String,
    #[check(that(|prefix| (1..=30).contains(prefix), "a network address is not valid"))]
    pub prefix: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(hardware)]
    pub router: Option<String>,
    pub wakes: WakeSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeTest {
    #[check(hardware)]
    pub hardware: String,
    pub woke: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeDetails {
    pub system: ComputerSystem,
    #[check(at_most(WAKE_LINKS_MOST), each_one)]
    pub links: Vec<WakeLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(ipv4)]
    pub public: Option<String>,
    #[serde(default)]
    pub fast_startup: bool,
    #[serde(default)]
    pub standby: bool,
    #[serde(default)]
    pub keep_awake: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub tested: Option<WakeTest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSignal {
    Sent,
    Elsewhere,
    CheckLocalNetwork,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PowerBusy {
    Waking,
    Testing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeProof {
    Tested,
    Untested,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Away {
    Asleep,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputerPower {
    pub device_id: String,
    pub system: ComputerSystem,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<Away>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes: Option<WakeProof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_local_network: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_warning: Option<Text>,
    pub can_wake: bool,
    pub can_test: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<PowerBusy>,
    pub keep_awake: KeepAwake,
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
pub struct DeviceLinkRequest {
    pub request_id: String,
    pub device_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub owner_user_id: String,
    #[serde(default)]
    pub unread: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInvitationEntry {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub inviter_user_id: String,
    pub inviter_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemberEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub is_owner: bool,
    #[serde(default)]
    pub friend_only_terminals: u32,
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
            | "chat.saveDraft"
            | "chat.appendDraft"
    )
}

/// The first word of an operation. Its answers start with it too.
pub fn area(operation: &str) -> &str {
    operation.split('.').next().unwrap_or(operation)
}

/// The answer that says why an operation did not happen.
pub fn refusal(request: &str, operation: &str, message: &impl Serialize) -> Value {
    json!({"type":format!("{}.error", area(operation)), "requestId":request, "operation":operation, "message":message})
}

pub fn is_final(kind: &str) -> bool {
    matches!(kind.rsplit_once('.'), Some((_, "result" | "error")))
}

pub fn answer(event: &Value, request: &str) -> Option<std::result::Result<Value, String>> {
    if event.get("requestId").and_then(Value::as_str) != Some(request) {
        return None;
    }
    match event
        .get("type")
        .and_then(Value::as_str)?
        .rsplit_once('.')?
        .1
    {
        "result" => Some(Ok(event.clone())),
        "error" => Some(Err(event
            .get("message")
            .and_then(|message| serde_json::from_value::<Text>(message.clone()).ok())
            .map_or_else(
                || text!("That did not work.").to_string(),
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

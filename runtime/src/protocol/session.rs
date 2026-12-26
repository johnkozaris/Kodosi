//! The sessions as the apps get them, and the list that a person sees of them.

use serde::{Deserialize, Serialize};

use crate::text::Text;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionEntry {
    pub attention: bool,
    pub unread: bool,
    /// The sign beside its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign: Option<SessionSign>,
    /// It cannot go on without this person.
    pub needs_you: bool,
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
    /// What its agent works with, once the changes that still wait are made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_settings: Option<crate::agents::AgentSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_live: Option<crate::agents::AgentLive>,
    /// The changes that wait for the end of its turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_pending: Option<crate::agents::AgentSettings>,
    pub prompt: bool,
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
    /// The window that its agent uses. Only its owner sees that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<Box<crate::desktop::DesktopState>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::agents::SessionFace>,
    pub shown_face: crate::agents::SessionFace,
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
    /// Nothing comes from the other computer. The apps get it as words under the session.
    #[serde(skip)]
    #[specta(skip)]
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
    #[serde(flatten)]
    pub shown: SessionShown,
}

/// What a person can do with a session now and how it reads. The engine works it out once, and every
/// app shows it as it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionShown {
    /// Its terminal or chat is there to look at.
    pub is_connected: bool,
    pub can_open: bool,
    /// It takes typing, answers and changes.
    pub can_control: bool,
    pub can_close: bool,
    /// Its owner shares it with this person alone. What a project shares goes with the project.
    pub can_leave: bool,
    /// Its agent, or Dosi, takes a question about what is on the canvas.
    pub can_ask: bool,
    /// A person can name it to Dosi: its agent works there, and Dosi reaches it.
    pub can_mention: bool,
    /// Its agent stopped and can go on.
    pub offers_continue: bool,
    /// There is a chat and a terminal to switch between.
    pub can_switch_face: bool,
    pub shows_chat: bool,
    /// The chat is shown, but it is not there yet or goes away with the session.
    pub shows_chat_progress: bool,
    /// The view is open and waits for the session's computer. Without the server it is `unreachable`.
    pub waits_for_connection: bool,
    /// Its computer is offline.
    pub host_offline: bool,
    /// This device has no connection, so nobody here knows how the session is.
    pub unreachable: bool,
    pub is_troubled: bool,
    /// Only this person uses it, so an agent may work with the windows of its computer.
    pub has_private_desktop: bool,
    /// The computer that it runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_label: Option<Text>,
    /// How it is, in a word or two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_label: Option<Text>,
    /// What stands under its name in a list, while that matters more than what its agent does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<SessionCondition>,
    /// What a person who has it open must know: no connection, its computer is offline, or typed words did not go in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<Text>,
    /// What stands under its name about its computer and the way there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_line: Option<Text>,
    /// The container or machine inside its computer where its program runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_label: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_name: Option<String>,
    /// What its agent does, when that is worth the first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Why a person cannot use a session as usual.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionCondition {
    pub words: Text,
    /// Something is wrong. Otherwise it is on its way, such as a view that opens.
    pub wrong: bool,
}

/// Who came to look at a session last, while this device looked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Joined {
    pub user_id: String,
    pub at: u64,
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

/// What a session wants from the person, as its sign shows it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionSign {
    /// It waits for an approval.
    Hand,
    /// It waits for an answer.
    Question,
    /// It waits for a sign-in.
    Key,
    Done,
    Failed,
    /// Something else is new in it.
    Changed,
}

/// The sessions of one computer in the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionComputer {
    /// Missing for the computer that the app runs on, like its names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the list calls it. The one computer of a friend goes by the friend's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Whose it is, if it is not the person's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<SessionOwner>,
    /// None of its sessions can be reached now.
    pub away: bool,
    /// A new session can start there.
    pub can_start: bool,
    pub folders: Vec<SessionFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionOwner {
    pub user_id: String,
    pub name: String,
}

/// The sessions that work in one folder of a computer, in the order that the person gave them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionFolder {
    pub id: String,
    /// Missing for the sessions whose folder nobody knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub repository: bool,
    /// The newest session here with an agent, for a new one like it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
    pub session_ids: Vec<String>,
}

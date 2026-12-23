//! How a command ends.

use kodosi_protocol_derive::Event;
use serde::{Deserialize, Serialize};

use super::{
    Befriended, BrowserSource, EventBody, FolderList, Meeting, MeetingReport, ProjectEntry,
    ProjectMemberEntry, RepositoryList, SessionDetail, WakeDetails, WakeSignal,
};
use crate::{
    Error, Result,
    agents::{
        AgentAccount, AgentCatalog, AgentChoice, AgentModelsReply, AgentTasksReply,
        AgentUpdatesReply, AgentUsageReply,
    },
    canvas::{CanvasAnswer, ScreenAccess},
    dosi::{DosiFileText, DosiFound, DosiLive, DosiPage},
    projects::{Issue, Snapshot},
    provider::{ConversationListPage, ConversationPage, ProviderInfo},
    text::Text,
};

/// What a failure means for the person, beyond its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCause {
    /// They said No in the app, or gave no answer. They know.
    Declined,
    /// Nothing was sent, so the words stay and can be sent again.
    NotSent,
    /// Only what is shown was not renewed. Kodosi tries again by itself.
    Refresh,
    /// Nobody knows whether it worked.
    TimedOut,
}

/// Whether other devices may see the screen of this computer, and whether they can.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SharedScreen {
    pub allowed: bool,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<ScreenAccess>,
}

/// What a command brought back, by the name of the command. The others only say that they worked.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(tag = "operation", rename_all_fields = "camelCase")]
pub enum Reply {
    #[serde(rename = "devices.link.startSelf")]
    LinkCode { code: String, qr: Vec<String> },
    #[serde(rename = "devices.link.offer")]
    DeviceOffer { text: String, qr: Vec<String> },
    #[serde(rename = "devices.link.check")]
    DeviceLabel { device_label: String },
    #[serde(rename = "devices.recovery.create")]
    RecoveryKey { key: String },
    #[serde(rename = "friends.invite")]
    Invite { text: String, qr: Vec<String> },
    #[serde(rename = "friends.befriend")]
    Befriended { befriended: Befriended },
    #[serde(rename = "session.create")]
    Created { session_id: String },
    /// Its computer is offline, so the session closes later.
    #[serde(rename = "session.close")]
    Closes { text: String },
    #[serde(rename = "session.read")]
    Read { text: String },
    #[serde(rename = "session.suggestBranch")]
    Branch { branch: String },
    #[serde(rename = "session.details")]
    Details {
        details_version: u64,
        /// Left out when the one who asked has this version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<Vec<SessionDetail>>,
    },
    #[serde(rename = "project.open")]
    Project {
        project: ProjectEntry,
        members: Vec<ProjectMemberEntry>,
    },
    #[serde(rename = "project.act")]
    Acted {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issues: Option<Vec<Issue>>,
        /// Older messages, when the person asked for them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<Snapshot>,
    },
    #[serde(rename = "canvas.request")]
    CanvasAnswer { answer: CanvasAnswer },
    #[serde(rename = "canvas.attach")]
    CanvasAttached { answer: CanvasAnswer },
    #[serde(rename = "canvas.show")]
    CanvasShown { answer: CanvasAnswer },
    #[serde(rename = "canvas.browser")]
    CanvasBrowsed { answer: CanvasAnswer },
    #[serde(rename = "canvas.document")]
    CanvasDocument { answer: CanvasAnswer },
    #[serde(rename = "canvas.desktop")]
    CanvasDesktop { answer: CanvasAnswer },
    #[serde(rename = "browser.status")]
    Browser {
        sources: Vec<BrowserSource>,
        sites: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        getting: Option<u8>,
        form_predictions: bool,
        cross_site_cookies: bool,
        adblock: bool,
        excluded_hosts: Vec<String>,
    },
    #[serde(rename = "browser.copy")]
    SignInsCopied { sites: u64 },
    #[serde(rename = "browser.forget")]
    SignInsForgotten { sites: u64 },
    #[serde(rename = "screen.status")]
    Screen {
        #[serde(flatten)]
        screen: SharedScreen,
    },
    #[serde(rename = "screen.allow")]
    ScreenAllowed {
        #[serde(flatten)]
        screen: SharedScreen,
    },
    #[serde(rename = "chat.picture")]
    Picture { file: String },
    #[serde(rename = "provider.discoverConversations")]
    Conversations { result: ConversationListPage },
    #[serde(rename = "provider.readConversation")]
    Conversation { result: ConversationPage },
    #[serde(rename = "provider.inspect")]
    Provider { result: ProviderInfo },
    #[serde(rename = "provider.agents")]
    Agents { result: AgentCatalog },
    #[serde(rename = "provider.agentModels")]
    AgentModels { result: AgentModelsReply },
    #[serde(rename = "provider.usage")]
    AgentUsage { result: AgentUsageReply },
    #[serde(rename = "provider.agentUpdates")]
    AgentUpdates { result: AgentUpdatesReply },
    #[serde(rename = "provider.installAgent")]
    AgentInstalls { result: AgentTasksReply },
    #[serde(rename = "provider.updateAgent")]
    AgentUpdating { result: AgentTasksReply },
    #[serde(rename = "provider.agentTasks")]
    AgentTasks { result: AgentTasksReply },
    #[serde(rename = "provider.addAccount")]
    AgentAccount { result: AgentAccount },
    #[serde(rename = "provider.choose")]
    AgentChoice { result: AgentChoice },
    #[serde(rename = "folders.list")]
    Folders { folders: FolderList },
    #[serde(rename = "repositories.list")]
    Repositories { repositories: RepositoryList },
    #[serde(rename = "power.describe")]
    Wakes { wake: WakeDetails },
    #[serde(rename = "power.tested")]
    WakesNow { wake: WakeDetails },
    #[serde(rename = "power.signal")]
    Signaled { signal: WakeSignal },
    #[serde(rename = "dosi.file.read")]
    DosiFile { file: DosiFileText },
    #[serde(rename = "dosi.file.write")]
    DosiFileSaved { file: DosiFileText },
    #[serde(rename = "dosi.history")]
    DosiHistory { page: DosiPage },
    #[serde(rename = "dosi.live")]
    DosiLive {
        live_version: u64,
        /// Left out when the one who asked has this version.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live: Option<DosiLive>,
    },
    #[serde(rename = "dosi.search")]
    DosiFound { found: Vec<DosiFound> },
    #[serde(rename = "dosi.read")]
    DosiRead { found: Vec<DosiFound> },
    #[serde(rename = "meeting.start")]
    MeetingStarted { meeting: Meeting },
    #[serde(rename = "meeting.control")]
    MeetingReport { report: MeetingReport },
}

impl EventBody {
    /// The answer of a command that worked, with nothing more to say.
    pub fn done(request: &str, operation: &str) -> Self {
        Self::CommandDone {
            request_id: request.to_owned(),
            operation: operation.to_owned(),
        }
    }

    /// The answer that says why a command did not happen.
    pub fn failed(
        request: &str,
        operation: &str,
        message: Text,
        cause: Option<ErrorCause>,
    ) -> Self {
        Self::CommandError {
            request_id: request.to_owned(),
            operation: operation.to_owned(),
            message,
            cause,
        }
    }

    /// What the command brought back that this event answers, or why it failed.
    pub(crate) fn ended(self) -> Result<Option<Reply>> {
        match self {
            Self::CommandDone { .. } => Ok(None),
            Self::CommandResult { reply, .. } => Ok(Some(reply)),
            Self::CommandError { message, .. } => Err(Error::Refused(message)),
            _ => Err(Error::Text(super::other_version())),
        }
    }
}

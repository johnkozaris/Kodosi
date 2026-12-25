//! Everything that the engine tells its apps.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    AccountState, ApprovalOutcome, BlockedEntry, Command, ComputerPower, Cue, DeviceEntry,
    DeviceLinkOutcome, DeviceLinkRequest, DeviceReset, ErrorCause, FileState, FriendEntry,
    FriendRequestEntry, KeepAwake, MeetingAction, MeetingTarget, ProjectEntry,
    ProjectInvitationEntry, ProjectNews, Reply, ResizeResult, SessionComputer, SessionEntry, Talk,
    is_final,
};
use crate::{Result, text::Text};

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub account_user_id: Option<String>,
    pub account_epoch: u64,
    #[serde(flatten)]
    pub event: EventBody,
    #[serde(skip)]
    pub recipient: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, kodosi_protocol_derive::Event)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
pub enum EventBody {
    /// A command worked. One of these three answers each command that gets an answer.
    #[serde(rename = "command.done")]
    CommandDone {
        request_id: String,
        operation: String,
    },
    /// A command worked and brought something back.
    #[serde(rename = "command.result")]
    CommandResult {
        request_id: String,
        #[serde(flatten)]
        reply: Reply,
    },
    #[serde(rename = "command.error")]
    CommandError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
    },
    #[serde(rename = "system.ready")]
    SystemReady {
        protocol_version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<crate::HostKind>,
        away_seconds: u64,
    },
    #[serde(rename = "system.updateRequired")]
    SystemUpdateRequired {},
    #[serde(rename = "system.restart")]
    SystemRestart { quiet: bool, stops: u32 },
    #[serde(rename = "connection.state")]
    Connection { online: bool },
    /// The sign-in of this device changed.
    #[serde(rename = "account.state")]
    Account {
        #[serde(flatten)]
        state: AccountState,
    },
    #[serde(rename = "friends.snapshot")]
    FriendsSnapshot {
        friends: Vec<FriendEntry>,
        incoming: Vec<FriendRequestEntry>,
        outgoing: Vec<FriendRequestEntry>,
        blocked: Vec<BlockedEntry>,
    },
    #[serde(rename = "devices.list")]
    DevicesList {
        devices: Vec<DeviceEntry>,
        /// Another device that wants to start fresh.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<DeviceReset>,
    },
    #[serde(rename = "devices.link.snapshot")]
    DeviceLinksSnapshot { requests: Vec<DeviceLinkRequest> },
    #[serde(rename = "devices.link.offerResolved")]
    DeviceLinkOfferResolved {
        outcome: DeviceLinkOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "sessions.snapshot")]
    SessionsSnapshot {
        /// All sessions, in the order of the list. The hidden and the closing ones come last.
        sessions: Vec<SessionEntry>,
        /// The list as a person sees it.
        computers: Vec<SessionComputer>,
        /// No session is missing: those of this computer are back after a start, and the server named the
        /// others since this computer connected to it.
        complete: bool,
    },
    #[serde(rename = "session.show")]
    SessionShow { session_id: String },
    #[serde(rename = "session.notice")]
    SessionNotice { message: Text },
    #[serde(rename = "session.file")]
    SessionFile {
        session_id: String,
        name: String,
        state: FileState,
        sent: u64,
        total: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "project.snapshot")]
    ProjectSnapshot { content: crate::projects::Snapshot },
    /// Older messages of a project, for the one who asked for them.
    #[serde(rename = "project.earlier")]
    ProjectEarlier {
        request_id: String,
        content: crate::projects::Snapshot,
    },
    #[serde(rename = "projects.snapshot")]
    ProjectsSnapshot {
        projects: Vec<ProjectEntry>,
        invitations: Vec<ProjectInvitationEntry>,
    },
    /// The projects in the list with more or less that is new.
    #[serde(rename = "projects.news")]
    ProjectsNews { news: Vec<ProjectNews> },
    #[serde(rename = "sharing.approval")]
    SharingApproval {
        approval_id: String,
        operation: String,
        title: Text,
        message: Text,
        consent: Text,
        confirm: Text,
        asker: Option<Text>,
        read_seconds: u64,
    },
    #[serde(rename = "sharing.approvalEnded")]
    SharingApprovalEnded {
        approval_id: String,
        outcome: ApprovalOutcome,
    },
    #[serde(rename = "sharing.waiting")]
    SharingWaiting {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "pipe.opened")]
    PipeOpened { pipe: String },
    #[serde(rename = "pipe.lost")]
    PipeLost {
        pipe: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "pipe.frame")]
    PipeFrame {
        pipe: String,
        sequence: u64,
        more: bool,
        data: String,
    },
    #[serde(rename = "pipe.closed")]
    PipeClosed { pipe: String },
    #[serde(rename = "notes.frame")]
    NotesFrame { frame: String },
    #[serde(rename = "notes.state")]
    NotesState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notebook: Option<u64>,
    },
    #[serde(rename = "power.state")]
    PowerState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_awake: Option<KeepAwake>,
        #[serde(default)]
        computers: Vec<ComputerPower>,
    },
    #[serde(rename = "project.show")]
    ProjectShow { project_id: String },
    #[serde(rename = "dosi.status")]
    DosiStatus { dosi: crate::dosi::DosiStatus },
    #[serde(rename = "dosi.snapshot")]
    DosiSnapshot { dosi: crate::dosi::DosiSnapshot },
    #[serde(rename = "dosi.item")]
    DosiItem { item: crate::dosi::DosiItem },
    /// How the conversation lies in lines, from line `from` on. The lines before it are as they were.
    #[serde(rename = "dosi.rows")]
    DosiRows {
        from: u32,
        rows: Vec<crate::dosi::DosiRow>,
    },
    #[serde(rename = "dosi.canvases")]
    DosiCanvases { canvases: Vec<SessionEntry> },
    #[serde(rename = "meeting.request")]
    MeetingRequest {
        ticket: String,
        target: Option<MeetingTarget>,
        action: MeetingAction,
    },
    #[serde(rename = "meeting.state")]
    MeetingState { call: Option<String> },
    #[serde(rename = "meeting.notice")]
    MeetingNotice { message: Text },
    #[serde(rename = "speech.state")]
    SpeechState {
        revision: u64,
        enabled: bool,
        configured: bool,
        region: crate::speech::Region,
        voice: String,
    },
    #[serde(rename = "speech.frame")]
    SpeechFrame {
        stream: String,
        frame: crate::speech::Frame,
    },
    #[serde(rename = "talk.state")]
    TalkState {
        talk: Option<Talk>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<Text>,
    },
    #[serde(rename = "talk.finish")]
    TalkFinish { last: bool },
    #[serde(rename = "term.bell")]
    TerminalBell { session_id: String },
    #[serde(rename = "term.attention")]
    TerminalAttention { session_id: String, cue: Cue },
    #[serde(rename = "term.notification")]
    TerminalNotification {
        session_id: String,
        runtime_incarnation_id: String,
        title: String,
        body: String,
        cue: Cue,
    },
}

/// What a view hears about the size that it asked for. Nothing else that it tells has an answer.
pub fn control_answer(command: &Command, result: Result<()>) -> Option<Value> {
    let Command::Resize {
        session_id,
        identity,
    } = command
    else {
        return None;
    };
    let kind = if result.is_ok() {
        "term.resizeApplied"
    } else {
        "term.resizeRejected"
    };
    let answer = ResizeResult {
        session_id: session_id.clone(),
        runtime_incarnation_id: identity.expected_runtime_incarnation_id.clone(),
        identity: identity.clone(),
        reason: result.err().map(|error| error.to_string()),
    };
    let mut value = serde_json::to_value(answer).ok()?;
    value["type"] = json!(kind);
    Some(value)
}

impl EventBody {
    pub fn is_answer(&self) -> bool {
        is_final(self.kind())
    }
}

impl Event {
    pub const fn new(user: Option<String>, epoch: u64, event: EventBody) -> Self {
        Self {
            account_user_id: user,
            account_epoch: epoch,
            event,
            recipient: None,
        }
    }

    pub fn reaches(&self, client: Uuid) -> bool {
        self.recipient.is_none_or(|recipient| recipient == client)
    }
}

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    ApprovalOutcome, AuthRequiredReason, AuthRestoringReason, BlockedEntry, Command, ComputerPower,
    CredentialStore, Cue, DeviceEntry, DeviceLinkOutcome, DeviceLinkRequest, DeviceReset,
    ErrorCause, FileState, FocusResult, FriendEntry, FriendRequestEntry, KeepAwake, MeetingAction,
    MeetingTarget, ProjectEntry, ProjectInvitationEntry, Reply, ResizeResult, SessionEntry, Talk,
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
    #[serde(rename = "auth.ready")]
    AuthReady {
        user_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enrolled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_store: Option<CredentialStore>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_folder: Option<String>,
    },
    #[serde(rename = "auth.required")]
    AuthRequired { reason: AuthRequiredReason },
    #[serde(rename = "auth.restoring")]
    AuthRestoring {
        reason: AuthRestoringReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_store: Option<CredentialStore>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_folder: Option<String>,
    },
    #[serde(rename = "auth.device_code")]
    AuthDeviceCode {
        request_id: String,
        user_code: String,
        verification_uri: String,
    },
    #[serde(rename = "auth.browser")]
    AuthBrowser { request_id: String, url: String },
    #[serde(rename = "auth.finalizing")]
    AuthFinalizing {},
    #[serde(rename = "auth.deletion_pending")]
    AuthDeletionPending {
        request_id: String,
        confirmation_uri: String,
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
        self_device_id: String,
        local_device_enrolled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<Text>,
        devices: Vec<DeviceEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<DeviceReset>,
    },
    #[serde(rename = "devices.hosts")]
    DevicesHosts { device_ids: Vec<String> },
    #[serde(rename = "devices.link.snapshot")]
    DeviceLinksSnapshot { requests: Vec<DeviceLinkRequest> },
    #[serde(rename = "devices.link.resolved")]
    DeviceLinkResolved {
        device_label: String,
        outcome: DeviceLinkOutcome,
    },
    #[serde(rename = "devices.link.selfResolved")]
    DeviceLinkSelfResolved { outcome: DeviceLinkOutcome },
    #[serde(rename = "devices.link.offerResolved")]
    DeviceLinkOfferResolved {
        outcome: DeviceLinkOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "sessions.snapshot")]
    SessionsSnapshot { sessions: Vec<SessionEntry> },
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
    #[serde(rename = "projects.snapshot")]
    ProjectsSnapshot {
        projects: Vec<ProjectEntry>,
        invitations: Vec<ProjectInvitationEntry>,
        #[serde(default)]
        projects_truncated: bool,
        #[serde(default)]
        invitations_truncated: bool,
    },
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
    #[serde(rename = "document.opened")]
    DocumentOpened { pipe: String },
    #[serde(rename = "document.lost")]
    DocumentLost {
        pipe: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "document.frame")]
    DocumentFrame {
        pipe: String,
        sequence: u64,
        more: bool,
        data: String,
    },
    #[serde(rename = "document.closed")]
    DocumentClosed { pipe: String },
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
    #[serde(rename = "dosi.snapshot")]
    DosiSnapshot { dosi: crate::dosi::DosiSnapshot },
    #[serde(rename = "dosi.item")]
    DosiItem { item: crate::dosi::DosiItem },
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

pub fn control_answer(command: &Command, result: Result<()>) -> Option<Value> {
    let reason = result.err().map(|error| error.to_string());
    let applied = reason.is_none();
    let (kind, value) = match command {
        Command::Resize {
            session_id,
            identity,
        } => (
            if applied {
                "term.resizeApplied"
            } else {
                "term.resizeRejected"
            },
            serde_json::to_value(ResizeResult {
                session_id: session_id.clone(),
                runtime_incarnation_id: identity.expected_runtime_incarnation_id.clone(),
                identity: identity.clone(),
                reason,
            }),
        ),
        Command::Focus {
            request_id,
            session_id,
            expected_runtime_incarnation_id,
            client_id,
            subscription_generation,
            ..
        } => (
            if applied {
                "term.focusApplied"
            } else {
                "term.focusRejected"
            },
            serde_json::to_value(FocusResult {
                session_id: session_id.clone(),
                request_id: request_id.clone(),
                runtime_incarnation_id: expected_runtime_incarnation_id.clone(),
                subscription_id: client_id.clone(),
                subscription_generation: *subscription_generation,
                reason,
            }),
        ),
        _ => return None,
    };
    let mut value = value.ok()?;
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

    pub fn reaches(&self, consumer: Uuid) -> bool {
        self.recipient.is_none_or(|recipient| recipient == consumer)
    }
}

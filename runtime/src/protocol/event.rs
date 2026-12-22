use super::{
    ApprovalOutcome, AuthRequiredReason, AuthRestoringReason, Befriended, BlockedEntry,
    BrowserSource, ChatDraft, Command, ComputerPower, CredentialStore, Cue, DeviceEntry,
    DeviceLinkOutcome, DeviceLinkRequest, DeviceReset, FileState, FocusResult, FolderList,
    FriendEntry, FriendRequestEntry, KeepAwake, Meeting, MeetingAction, MeetingReport,
    MeetingTarget, ProjectEntry, ProjectInvitationEntry, ProjectMemberEntry, ProviderReply,
    RepositoryList, ResizeResult, SessionDetail, SessionEntry, Talk, WakeDetails, WakeSignal,
    is_final,
};
use crate::text::Text;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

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
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, kodosi_protocol_derive::Event)]
#[serde(tag = "type", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum EventBody {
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
    #[serde(rename = "connection.result")]
    ConnectionResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "connection.error")]
    ConnectionError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "app.result")]
    AppResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "app.error")]
    AppError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        timed_out: bool,
    },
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
    #[serde(rename = "auth.result")]
    AuthResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "auth.error")]
    AuthError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
    },
    #[serde(rename = "friends.snapshot")]
    FriendsSnapshot {
        friends: Vec<FriendEntry>,
        incoming: Vec<FriendRequestEntry>,
        outgoing: Vec<FriendRequestEntry>,
        blocked: Vec<BlockedEntry>,
    },
    #[serde(rename = "friends.result")]
    FriendsResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        qr: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        befriended: Option<Befriended>,
    },
    #[serde(rename = "friends.error")]
    FriendsError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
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
    #[serde(rename = "devices.result")]
    DevicesResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        qr: Option<Vec<String>>,
    },
    #[serde(rename = "devices.error")]
    DevicesError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
    },
    #[serde(rename = "push.result")]
    PushResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "push.error")]
    PushError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "sessions.snapshot")]
    SessionsSnapshot { sessions: Vec<SessionEntry> },
    #[serde(rename = "session.result")]
    SessionResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<Vec<SessionDetail>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details_version: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    #[serde(rename = "session.show")]
    SessionShow { session_id: String },
    #[serde(rename = "session.notice")]
    SessionNotice { message: Text },
    #[serde(rename = "session.file")]
    SessionFile {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        state: FileState,
        sent: u64,
        total: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "session.error")]
    SessionError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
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
    #[serde(rename = "project.result")]
    ProjectResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        members: Option<Vec<ProjectMemberEntry>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issues: Option<Vec<crate::projects::Issue>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<crate::projects::Snapshot>,
    },
    #[serde(rename = "project.error")]
    ProjectError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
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
    #[serde(rename = "sharing.result")]
    SharingResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "sharing.error")]
    SharingError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "canvas.result")]
    CanvasResult {
        request_id: String,
        operation: String,
        session_id: String,
        answer: crate::canvas::CanvasAnswer,
    },
    #[serde(rename = "canvas.error")]
    CanvasError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "browser.result")]
    BrowserResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sources: Option<Vec<BrowserSource>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sites: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        getting: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        form_predictions: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cross_site_cookies: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        adblock: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        excluded_hosts: Option<Vec<String>>,
    },
    #[serde(rename = "browser.error")]
    BrowserError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "screen.result")]
    ScreenResult {
        request_id: String,
        operation: String,
        allowed: bool,
        available: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<crate::canvas::ScreenAccess>,
    },
    #[serde(rename = "screen.error")]
    ScreenError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "document.result")]
    DocumentResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "document.error")]
    DocumentError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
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
    #[serde(rename = "chat.result")]
    ChatResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        draft: Option<ChatDraft>,
    },
    #[serde(rename = "chat.error")]
    ChatError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
    },
    #[serde(rename = "notes.frame")]
    NotesFrame { frame: String },
    #[serde(rename = "notes.state")]
    NotesState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notebook: Option<u64>,
    },
    #[serde(rename = "provider.result")]
    ProviderResult {
        request_id: String,
        #[serde(flatten)]
        reply: ProviderReply,
    },
    #[serde(rename = "provider.error")]
    ProviderError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "folders.result")]
    FoldersResult {
        request_id: String,
        operation: String,
        folders: FolderList,
    },
    #[serde(rename = "folders.error")]
    FoldersError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "power.state")]
    PowerState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_awake: Option<KeepAwake>,
        #[serde(default)]
        computers: Vec<ComputerPower>,
    },
    #[serde(rename = "power.result")]
    PowerResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake: Option<WakeDetails>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<WakeSignal>,
    },
    #[serde(rename = "power.error")]
    PowerError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "repositories.result")]
    RepositoriesResult {
        request_id: String,
        operation: String,
        repositories: RepositoryList,
    },
    #[serde(rename = "repositories.error")]
    RepositoriesError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "project.show")]
    ProjectShow { project_id: String },
    #[serde(rename = "dosi.snapshot")]
    DosiSnapshot { dosi: crate::dosi::DosiSnapshot },
    #[serde(rename = "dosi.item")]
    DosiItem { item: crate::dosi::DosiItem },
    #[serde(rename = "dosi.canvases")]
    DosiCanvases { canvases: Vec<SessionEntry> },
    #[serde(rename = "dosi.result")]
    DosiResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<crate::dosi::DosiFileText>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<crate::dosi::DosiPage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live_version: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live: Option<crate::dosi::DosiLive>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        found: Option<Vec<crate::dosi::DosiFound>>,
    },
    #[serde(rename = "dosi.error")]
    DosiError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ErrorCause>,
    },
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
    #[serde(rename = "meeting.result")]
    MeetingResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meeting: Option<Meeting>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report: Option<MeetingReport>,
    },
    #[serde(rename = "meeting.error")]
    MeetingError {
        request_id: String,
        operation: String,
        message: Text,
    },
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
    #[serde(rename = "speech.result")]
    SpeechResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "speech.error")]
    SpeechError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "talk.state")]
    TalkState {
        talk: Option<Talk>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<Text>,
    },
    #[serde(rename = "talk.finish")]
    TalkFinish { last: bool },
    #[serde(rename = "talk.result")]
    TalkResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "talk.error")]
    TalkError {
        request_id: String,
        operation: String,
        message: Text,
    },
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
    pub fn new(value: Value) -> Result<Self> {
        serde_json::from_value(value).map_err(Error::from)
    }

    pub fn is_answer(&self) -> bool {
        self.request_id().is_some() && is_final(self.kind())
    }
}

impl Event {
    pub fn new(user: Option<String>, epoch: u64, value: Value) -> Result<Self> {
        Ok(Self {
            account_user_id: user,
            account_epoch: epoch,
            event: EventBody::new(value)?,
            recipient: None,
        })
    }

    pub fn reaches(&self, consumer: Uuid) -> bool {
        self.recipient.is_none_or(|recipient| recipient == consumer)
    }
}

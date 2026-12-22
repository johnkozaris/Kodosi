use super::{
    AppLifecycle, BrowserCopyScope, ChatDraft, KeepAwake, ListenSide, ListenWord, MeetingAction,
    MeetingReport, MeetingTarget, Presence, PromptRecipient, PushEnvironment, PushPlatform,
    ResizeIdentity, SignInBrowser, StartSize, WakeDetails, parse_id, validate,
};
use crate::agents::{Agent, AgentChoiceChange, AgentStart};
use crate::dosi::DosiContext;
use crate::provider::{ConversationIdentity, Provider};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandEnvelope {
    #[serde(deserialize_with = "account_user")]
    pub account_user_id: Option<String>,
    pub account_epoch: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "computer"
    )]
    pub computer: Option<String>,
    #[serde(flatten, deserialize_with = "validated_command")]
    pub command: Command,
}

#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    specta::Type,
    kodosi_protocol_derive::Command,
)]
#[serde(tag = "type", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "auth.login.start")]
    Login {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<SignInBrowser>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        request_id: String,
    },
    #[serde(rename = "auth.login.finish")]
    FinishLogin { url: String, request_id: String },
    #[serde(rename = "auth.login.cancel")]
    CancelLogin { request_id: String },
    #[serde(rename = "auth.logout")]
    Logout { request_id: String },
    #[serde(rename = "auth.deleteAccount")]
    DeleteAccount { request_id: String },
    #[serde(rename = "auth.deleteAccount.cancel")]
    CancelDeleteAccount { request_id: String },
    #[serde(rename = "auth.refresh")]
    RefreshAuth { request_id: String },
    #[serde(rename = "devices.refresh")]
    RefreshDevices { request_id: String },
    #[serde(rename = "connection.retry")]
    RetryConnection { request_id: String },
    #[serde(rename = "devices.revoke")]
    RevokeDevice {
        device_id: String,
        request_id: String,
    },
    #[serde(rename = "devices.link.check")]
    CheckDevice { code: String, request_id: String },
    #[serde(rename = "devices.link.approve")]
    ApproveDevice { code: String, request_id: String },
    #[serde(rename = "devices.link.startSelf")]
    LinkDevice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        request_id: String,
    },
    #[serde(rename = "devices.link.cancelSelf")]
    CancelDeviceLink { request_id: String },
    #[serde(rename = "devices.link.offer")]
    OfferDevice { request_id: String },
    #[serde(rename = "devices.link.offer.cancel")]
    CancelDeviceOffer { request_id: String },
    #[serde(rename = "devices.reset")]
    ResetDevices { request_id: String },
    #[serde(rename = "devices.reset.cancel")]
    CancelReset {
        reset_id: String,
        request_id: String,
    },
    #[serde(rename = "devices.recovery.create")]
    CreateRecoveryKey { request_id: String },
    #[serde(rename = "devices.recovery.use")]
    UseRecoveryKey { key: String, request_id: String },
    #[serde(rename = "push.register")]
    RegisterPush {
        request_id: String,
        platform: PushPlatform,
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        environment: Option<PushEnvironment>,
    },
    #[serde(rename = "push.unregister")]
    UnregisterPush { request_id: String },
    #[serde(rename = "friends.refresh")]
    RefreshFriends { request_id: String },
    #[serde(rename = "friends.befriend")]
    Befriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.accept")]
    AcceptFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.reject")]
    RejectFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.cancel")]
    CancelFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.remove")]
    RemoveFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.block")]
    BlockFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.unblock")]
    UnblockFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.report")]
    ReportFriend {
        username: String,
        #[serde(default)]
        note: String,
        request_id: String,
    },
    #[serde(rename = "friends.identity.trust")]
    TrustFriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.verify")]
    VerifyFriend {
        username: String,
        invite: String,
        request_id: String,
    },
    #[serde(rename = "friends.invite")]
    FriendInvite { request_id: String },
    #[serde(rename = "session.list")]
    ListSessions { request_id: String },
    #[serde(rename = "session.restore")]
    RestoreSessions { request_id: String },
    #[serde(rename = "session.details")]
    ListSessionDetails {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    #[serde(rename = "session.suggestBranch")]
    SuggestBranch { request_id: String },
    #[serde(rename = "session.create")]
    CreateSession {
        request_id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        working_dir: Option<String>,
        #[serde(default)]
        project_id: Option<String>,
        #[serde(default)]
        resume: Option<ConversationIdentity>,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        worktrees: Option<String>,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        agent: Option<AgentStart>,
        #[serde(default)]
        prompt: Option<String>,
        #[serde(default)]
        like: Option<String>,
        #[serde(default)]
        size: Option<StartSize>,
    },
    #[serde(rename = "session.rename")]
    RenameSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        name: String,
    },
    #[serde(rename = "session.close")]
    CloseSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.interrupt")]
    InterruptSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.continue")]
    ContinueSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.changes")]
    ShowChanges {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.run")]
    RunInSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        agent: Option<AgentStart>,
    },
    #[serde(rename = "session.input")]
    Input {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        text: String,
        #[serde(default)]
        enter: bool,
    },
    #[serde(rename = "session.paste")]
    Paste {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        pictures: Vec<String>,
        #[serde(default)]
        files: Vec<String>,
    },
    #[serde(rename = "session.message")]
    Message {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        text: String,
        #[serde(default)]
        from_session_id: Option<String>,
        #[serde(default)]
        agent: Option<String>,
    },
    #[serde(rename = "session.agent")]
    ChangeAgent {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        change: crate::agents::AgentSettings,
    },
    #[serde(rename = "session.read")]
    Read {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        history: bool,
        #[serde(default)]
        conversation: bool,
    },
    #[serde(rename = "session.show")]
    Show {
        request_id: String,
        session_id: String,
    },
    #[serde(rename = "session.visible")]
    Visible {
        request_id: String,
        session_ids: Vec<String>,
        watching: bool,
        on_screen: bool,
    },
    #[serde(rename = "app.presence")]
    Presence { request_id: String, state: Presence },
    #[serde(rename = "app.lifecycle")]
    Lifecycle {
        request_id: String,
        state: AppLifecycle,
    },
    #[serde(rename = "app.network")]
    NetworkChanged { request_id: String },
    #[serde(rename = "app.resync")]
    Resync { request_id: String },
    #[serde(rename = "app.look")]
    Look {
        request_id: String,
        look: crate::terminal::TerminalLook,
    },
    #[serde(rename = "session.openRemote")]
    OpenRemote {
        request_id: String,
        session_id: String,
    },
    #[serde(rename = "session.disconnect")]
    DisconnectRemote {
        session_id: String,
        request_id: String,
    },
    #[serde(rename = "session.share")]
    ShareSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        user_ids: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_user_ids: Option<Vec<String>>,
    },
    #[serde(rename = "session.leave")]
    LeaveSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.hide")]
    HideSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.face")]
    PickFace {
        request_id: String,
        session_id: String,
        face: crate::terminal::TerminalFace,
    },
    #[serde(rename = "session.arrange")]
    ArrangeSessions {
        request_id: String,
        session_ids: Vec<String>,
    },
    #[serde(rename = "session.unread")]
    MarkSession {
        request_id: String,
        session_id: String,
        unread: bool,
    },
    #[serde(rename = "session.attachProject")]
    AttachSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        project_id: Option<String>,
        expected_project_id: Option<String>,
        expected_user_ids: Vec<String>,
    },
    #[serde(rename = "sharing.answer")]
    AnswerSharing {
        request_id: String,
        approval_id: String,
        allow: bool,
    },
    #[serde(rename = "project.act")]
    ActInProject {
        request_id: String,
        project_id: String,
        action: crate::projects::Action,
    },
    #[serde(rename = "canvas.show")]
    CanvasShow {
        request_id: String,
        session_id: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        #[serde(default)]
        browser: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<crate::canvas::ScreenShown>,
        folder: String,
    },
    #[serde(rename = "canvas.browser")]
    CanvasBrowse {
        request_id: String,
        session_id: String,
        folder: String,
        arguments: Vec<String>,
    },
    #[serde(rename = "canvas.desktop")]
    CanvasDesktop {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        tool: crate::desktop::DesktopTool,
        #[serde(skip)]
        #[specta(skip)]
        caller: Option<kodosi_os::process::Identity>,
    },
    #[serde(rename = "canvas.request")]
    CanvasAsk {
        request_id: String,
        session_id: String,
        request: crate::canvas::CanvasRequest,
    },
    #[serde(rename = "canvas.attach")]
    CanvasAttach {
        request_id: String,
        session_id: String,
        path: String,
        #[serde(default)]
        page: bool,
    },
    #[serde(rename = "canvas.document")]
    CanvasDocument {
        request_id: String,
        session_id: String,
        folder: String,
        arguments: Vec<String>,
    },
    #[serde(rename = "browser.status")]
    BrowserStatus { request_id: String },
    #[serde(rename = "browser.copy")]
    BrowserCopy {
        request_id: String,
        name: String,
        scope: BrowserCopyScope,
    },
    #[serde(rename = "browser.forget")]
    BrowserForget { request_id: String },
    #[serde(rename = "browser.clear")]
    BrowserClear { request_id: String },
    #[serde(rename = "browser.get")]
    BrowserGet { request_id: String },
    #[serde(rename = "browser.set")]
    BrowserSet {
        request_id: String,
        form_predictions: bool,
        cross_site_cookies: bool,
        adblock: bool,
        excluded_hosts: Vec<String>,
    },
    #[serde(rename = "screen.status")]
    ScreenStatus { request_id: String },
    #[serde(rename = "screen.allow")]
    ScreenAllow { request_id: String, allowed: bool },
    #[serde(rename = "document.open")]
    DocumentOpen {
        request_id: String,
        session_id: String,
        pipe: String,
        key: String,
    },
    #[serde(rename = "document.send")]
    DocumentSend {
        request_id: String,
        pipe: String,
        more: bool,
        data: String,
    },
    #[serde(rename = "document.close")]
    DocumentClose { request_id: String, pipe: String },
    #[serde(rename = "chat.send")]
    ChatSend {
        request_id: String,
        pipe: String,
        message_id: String,
        destination: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt_for: Option<PromptRecipient>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        literal: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    #[serde(rename = "chat.picture")]
    ChatPicture {
        request_id: String,
        pipe: String,
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
    },
    #[serde(rename = "chat.saveDraft")]
    SaveDraft {
        request_id: String,
        session_id: String,
        key: String,
        draft: ChatDraft,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<ChatDraft>,
    },
    #[serde(rename = "chat.appendDraft")]
    AppendDraft {
        request_id: String,
        session_id: String,
        key: String,
        text: String,
    },
    #[serde(rename = "notes.send")]
    NotesSend {
        request_id: String,
        notebook: u64,
        frame: String,
    },
    #[serde(rename = "project.show")]
    ShowProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "project.list")]
    ListProjects { request_id: String },
    #[serde(rename = "project.create")]
    CreateProject { request_id: String, name: String },
    #[serde(rename = "project.rename")]
    RenameProject {
        request_id: String,
        project_id: String,
        name: String,
    },
    #[serde(rename = "project.delete")]
    DeleteProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "project.open")]
    OpenProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "project.seen")]
    SeeProject {
        request_id: String,
        project_id: String,
        position: u64,
        looking: bool,
    },
    #[serde(rename = "project.unread")]
    MarkProject {
        request_id: String,
        project_id: String,
        unread: bool,
    },
    #[serde(rename = "project.invite")]
    InviteProject {
        request_id: String,
        project_id: String,
        user_id: String,
    },
    #[serde(rename = "project.invitation.accept")]
    AcceptProject {
        request_id: String,
        invitation_id: String,
    },
    #[serde(rename = "project.invitation.reject")]
    RejectProject {
        request_id: String,
        invitation_id: String,
    },
    #[serde(rename = "project.removeMember")]
    RemoveProjectMember {
        request_id: String,
        project_id: String,
        user_id: String,
    },
    #[serde(rename = "project.leave")]
    LeaveProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "provider.discoverConversations")]
    DiscoverConversations {
        request_id: String,
        provider: Provider,
        working_directory: Option<String>,
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        max_bytes: Option<usize>,
    },
    #[serde(rename = "provider.readConversation")]
    ReadConversation {
        request_id: String,
        provider: Provider,
        working_directory: String,
        native_conversation_id: String,
        #[serde(default)]
        before_byte: Option<u64>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(default)]
        max_bytes: Option<usize>,
    },
    #[serde(rename = "provider.inspect")]
    InspectProvider {
        request_id: String,
        provider: Provider,
        #[serde(default)]
        working_directory: Option<String>,
    },
    #[serde(rename = "provider.agents")]
    InspectAgents { request_id: String },
    #[serde(rename = "provider.agentModels")]
    InspectAgentModels {
        request_id: String,
        agent: Agent,
        #[serde(default)]
        ask: bool,
    },
    #[serde(rename = "provider.usage")]
    InspectUsage { request_id: String },
    #[serde(rename = "provider.agentUpdates")]
    InspectAgentUpdates {
        request_id: String,
        #[serde(default)]
        force: bool,
    },
    #[serde(rename = "provider.installAgent")]
    InstallAgent { request_id: String, agent: Agent },
    #[serde(rename = "provider.updateAgent")]
    UpdateAgent { request_id: String, agent: Agent },
    #[serde(rename = "provider.agentTasks")]
    InspectAgentTasks {
        request_id: String,
        #[serde(default)]
        after: Option<u64>,
    },
    #[serde(rename = "provider.addAccount")]
    AddAgentAccount {
        request_id: String,
        agent: Agent,
        name: String,
    },
    #[serde(rename = "provider.choose")]
    ChooseAgent {
        request_id: String,
        change: AgentChoiceChange,
    },
    #[serde(rename = "folders.list")]
    ListFolders {
        request_id: String,
        #[serde(default)]
        path: Option<String>,
    },
    #[serde(rename = "power.sleep")]
    Sleep { request_id: String },
    #[serde(rename = "power.keepAwake")]
    KeepAwake {
        request_id: String,
        keep_awake: KeepAwake,
    },
    #[serde(rename = "power.wake")]
    Wake {
        request_id: String,
        device_id: String,
    },
    #[serde(rename = "power.test")]
    TestWake {
        request_id: String,
        device_id: String,
    },
    #[serde(rename = "power.describe")]
    DescribeWake { request_id: String },
    #[serde(rename = "power.signal")]
    SignalWake {
        request_id: String,
        sleeper: WakeDetails,
    },
    #[serde(rename = "power.tested")]
    RecordWakeTest {
        request_id: String,
        hardware: String,
        woke: bool,
    },
    #[serde(rename = "repositories.list")]
    ListRepositories {
        request_id: String,
        #[serde(default)]
        project_id: Option<String>,
    },
    #[serde(rename = "dosi.send")]
    DosiSend {
        request_id: String,
        text: String,
        #[serde(default)]
        context: Option<DosiContext>,
        #[serde(default)]
        device: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    #[serde(rename = "dosi.stop")]
    DosiStop { request_id: String },
    #[serde(rename = "dosi.unqueue")]
    DosiUnqueue {
        request_id: String,
        queued_id: String,
    },
    #[serde(rename = "dosi.answer")]
    DosiAnswer {
        request_id: String,
        item_id: String,
        choices: Vec<String>,
    },
    #[serde(rename = "dosi.ask")]
    DosiAsk {
        request_id: String,
        token: String,
        question: String,
        options: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        terminal: Option<String>,
    },
    #[serde(rename = "dosi.search")]
    DosiSearch { request_id: String, words: String },
    #[serde(rename = "dosi.read")]
    DosiRead { request_id: String, item_id: String },
    #[serde(rename = "meeting.control")]
    MeetingControl {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<MeetingTarget>,
        action: MeetingAction,
    },
    #[serde(rename = "meeting.reply")]
    MeetingReply {
        request_id: String,
        ticket: String,
        report: MeetingReport,
    },
    #[serde(rename = "meeting.start")]
    MeetingStart {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<MeetingTarget>,
        source: String,
        utc_offset_minutes: i16,
        notes: bool,
        room: bool,
    },
    #[serde(rename = "meeting.heard")]
    MeetingHeard {
        request_id: String,
        call: String,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    },
    #[serde(rename = "meeting.stop")]
    MeetingStop {
        request_id: String,
        call: String,
        #[serde(default)]
        incomplete: bool,
    },
    #[serde(rename = "dosi.new")]
    DosiNew { request_id: String },
    #[serde(rename = "dosi.use")]
    DosiUse { request_id: String, on: bool },
    #[serde(rename = "dosi.setup")]
    DosiConfigure {
        request_id: String,
        change: AgentChoiceChange,
    },
    #[serde(rename = "dosi.instructions.read")]
    DosiReadInstructions { request_id: String },
    #[serde(rename = "dosi.instructions.write")]
    DosiWriteInstructions {
        request_id: String,
        expected_revision: String,
        #[serde(default)]
        text: Option<String>,
    },
    #[serde(rename = "dosi.memory.read")]
    DosiReadMemory { request_id: String },
    #[serde(rename = "dosi.memory.write")]
    DosiWriteMemory {
        request_id: String,
        expected_revision: String,
        #[serde(default)]
        text: Option<String>,
    },
    #[serde(rename = "dosi.history")]
    DosiHistory { request_id: String, before: String },
    #[serde(rename = "dosi.live")]
    DosiLive {
        request_id: String,
        #[serde(default)]
        after: Option<u64>,
    },
    #[serde(rename = "dosi.warm")]
    DosiWarm {
        request_id: String,
        conversation: String,
    },
    #[serde(rename = "speech.save")]
    SpeechSave {
        request_id: String,
        revision: u64,
        enabled: bool,
        region: crate::speech::Region,
        voice: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<crate::speech::ProjectKey>,
        #[serde(default)]
        remove: bool,
    },
    #[serde(rename = "speech.open")]
    SpeechOpen {
        request_id: String,
        revision: u64,
        stream: String,
        source: crate::speech::Source,
    },
    #[serde(rename = "speech.feed")]
    SpeechFeed {
        request_id: String,
        stream: String,
        feed: crate::speech::Feed,
    },
    #[serde(rename = "talk.start")]
    TalkStart {
        request_id: String,
        #[serde(default)]
        device: Option<String>,
        models: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speech: Option<u64>,
        #[serde(default)]
        languages: Vec<String>,
    },
    #[serde(rename = "talk.stop")]
    TalkStop {
        request_id: String,
        #[serde(default)]
        cue: bool,
    },
    #[serde(rename = "session.resize")]
    #[request_in(identity)]
    Resize {
        session_id: String,
        #[serde(flatten)]
        identity: ResizeIdentity,
    },
    #[serde(rename = "session.focus")]
    Focus {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        client_id: String,
        subscription_generation: u64,
        #[serde(default)]
        returning: bool,
    },
    #[serde(rename = "session.blur")]
    Blur {
        session_id: String,
        expected_runtime_incarnation_id: String,
        client_id: String,
        subscription_generation: u64,
        request_id: String,
    },
}

fn account_user<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let user = Option::<String>::deserialize(deserializer)?;
    if let Some(id) = &user {
        parse_id(id).map_err(serde::de::Error::custom)?;
    }
    Ok(user)
}

fn computer<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let device = Option::<String>::deserialize(deserializer)?;
    if let Some(device) = &device {
        validate::text(device, "computer", 1024).map_err(serde::de::Error::custom)?;
    }
    Ok(device)
}

fn validated_command<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Command, D::Error> {
    let command = Command::deserialize(deserializer)?;
    command.validate().map_err(serde::de::Error::custom)?;
    Ok(command)
}

impl Command {
    pub(crate) fn is_draft(&self) -> bool {
        matches!(self, Self::SaveDraft { .. } | Self::AppendDraft { .. })
    }

    pub(crate) fn desktop_owner_only(&self) -> bool {
        matches!(
            self,
            Self::CanvasAsk {
                request: crate::canvas::CanvasRequest::Desktop { .. },
                ..
            }
        ) || matches!(self, Self::DocumentOpen { key, .. } if key == crate::desktop::WINDOW_PIPE)
    }

    pub const fn is_dosi(&self) -> bool {
        matches!(
            self,
            Self::DosiSend { .. }
                | Self::DosiStop { .. }
                | Self::DosiUnqueue { .. }
                | Self::DosiAnswer { .. }
                | Self::DosiAsk { .. }
                | Self::DosiSearch { .. }
                | Self::DosiRead { .. }
                | Self::DosiNew { .. }
                | Self::DosiUse { .. }
                | Self::DosiConfigure { .. }
                | Self::DosiReadInstructions { .. }
                | Self::DosiWriteInstructions { .. }
                | Self::DosiReadMemory { .. }
                | Self::DosiWriteMemory { .. }
                | Self::DosiHistory { .. }
                | Self::DosiLive { .. }
                | Self::DosiWarm { .. }
        )
    }

    pub const fn from_recorder(&self) -> bool {
        matches!(
            self,
            Self::MeetingReply { .. }
                | Self::MeetingStart { .. }
                | Self::MeetingHeard { .. }
                | Self::MeetingStop { .. }
        )
    }

    pub const fn is_talk(&self) -> bool {
        matches!(self, Self::TalkStart { .. } | Self::TalkStop { .. })
    }

    pub const fn is_speech(&self) -> bool {
        matches!(
            self,
            Self::SpeechSave { .. } | Self::SpeechOpen { .. } | Self::SpeechFeed { .. }
        )
    }

    pub const fn runs_on_other_computers(&self) -> bool {
        matches!(
            self,
            Self::InspectAgents { .. }
                | Self::InspectAgentModels { .. }
                | Self::InspectUsage { .. }
                | Self::InspectAgentUpdates { .. }
                | Self::InstallAgent { .. }
                | Self::UpdateAgent { .. }
                | Self::InspectAgentTasks { .. }
                | Self::AddAgentAccount { .. }
                | Self::ChooseAgent { .. }
                | Self::ListFolders { .. }
                | Self::ListSessionDetails { .. }
                | Self::DosiLive { .. }
                | Self::DosiWarm { .. }
                | Self::CreateSession { resume: None, .. }
                | Self::ShareSession { .. }
                | Self::Sleep { .. }
                | Self::KeepAwake { .. }
                | Self::DescribeWake { .. }
                | Self::SignalWake { .. }
                | Self::RecordWakeTest { .. }
        )
    }

    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::RenameSession { session_id, .. }
            | Self::CloseSession { session_id, .. }
            | Self::InterruptSession { session_id, .. }
            | Self::ContinueSession { session_id, .. }
            | Self::ShowChanges { session_id, .. }
            | Self::RunInSession { session_id, .. }
            | Self::Input { session_id, .. }
            | Self::Paste { session_id, .. }
            | Self::Message { session_id, .. }
            | Self::ChangeAgent { session_id, .. }
            | Self::Read { session_id, .. }
            | Self::Show { session_id, .. }
            | Self::OpenRemote { session_id, .. }
            | Self::DisconnectRemote { session_id, .. }
            | Self::ShareSession { session_id, .. }
            | Self::LeaveSession { session_id, .. }
            | Self::HideSession { session_id, .. }
            | Self::PickFace { session_id, .. }
            | Self::MarkSession { session_id, .. }
            | Self::AttachSession { session_id, .. }
            | Self::CanvasShow { session_id, .. }
            | Self::CanvasBrowse { session_id, .. }
            | Self::CanvasDesktop { session_id, .. }
            | Self::CanvasAsk { session_id, .. }
            | Self::CanvasAttach { session_id, .. }
            | Self::CanvasDocument { session_id, .. }
            | Self::DocumentOpen { session_id, .. }
            | Self::Resize { session_id, .. }
            | Self::Focus { session_id, .. }
            | Self::Blur { session_id, .. } => Some(session_id),
            _ => None,
        }
    }
}

//! What finished in the background, and what follows from it.

use std::path::PathBuf;

use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Job, Runtime, sharing, target::TerminalTarget};
#[cfg(feature = "host")]
use super::{local::StartedSession, messages, restore};
use crate::{
    Command, Error, Result,
    network::{BackendReply, RemoteConnection},
    terminal::Subscription,
};

pub(super) enum Completion {
    Speech {
        request: Option<String>,
        result: Result<(u64, crate::speech::Settings)>,
    },
    #[cfg(feature = "host")]
    MeetingNotes {
        app: Uuid,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Input {
        result: Result<()>,
    },
    Typed {
        session: Uuid,
        incarnation: Uuid,
        number: u64,
        reply: Option<oneshot::Sender<Result<()>>>,
        result: Result<()>,
    },
    Initialized(Result<()>),
    #[cfg(feature = "host")]
    Created {
        id: Uuid,
        result: Result<StartedSession>,
    },
    #[cfg(feature = "host")]
    Account {
        id: Uuid,
        group: Option<u32>,
        account: Option<u8>,
        folder: Option<PathBuf>,
        agent: crate::agents::Agent,
        outside: bool,
        note: Option<crate::text::Text>,
        settings: crate::agents::AgentSettings,
    },
    #[cfg(feature = "host")]
    Conversation {
        id: Uuid,
        program: String,
        line: Option<restore::AgentLine>,
    },
    BackendClient {
        command: Command,
        requested: bool,
        generation: u64,
        result: Result<BackendReply>,
    },
    Connected {
        id: Uuid,
        attempt: Uuid,
        result: Result<RemoteConnection>,
    },
    #[cfg(feature = "host")]
    Published {
        id: Uuid,
        incarnation: Uuid,
        refused: bool,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Told {
        id: Uuid,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    WentOn {
        id: Uuid,
        token: CancellationToken,
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    Counted {
        id: Uuid,
        changes: Result<Option<crate::worktree::WorktreeChanges>>,
    },
    #[cfg(feature = "host")]
    ChangesShown {
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    AgentTyped {
        id: Uuid,
        line: (String, crate::agents::AgentSettings),
        result: Result<()>,
    },
    #[cfg(feature = "host")]
    AgentChangeDue,
    #[cfg(feature = "host")]
    Mentioned {
        id: Uuid,
        answers: messages::Answers,
    },
    Unpublished {
        id: Uuid,
        result: Result<()>,
    },
    TakenBack {
        marked: crate::network::Marked,
        result: Result<()>,
    },
    Seen {
        id: Uuid,
        request: String,
        result: Result<()>,
    },
    Terminal {
        command: Command,
        result: Result<()>,
    },
    BackgroundDue {
        command: Command,
        pausing: CancellationToken,
    },
    Paused {
        command: Command,
    },
    Read {
        command: Command,
        result: Result<String>,
    },
    ChatMessage {
        command: Command,
        pipe: Uuid,
        frame: Result<Vec<u8>>,
    },
    ChatPicture {
        ticket: Uuid,
        file: Result<PathBuf>,
    },
    Canvas {
        command: Command,
        result: std::result::Result<crate::canvas::CanvasAnswer, crate::text::Text>,
    },
    NoteArtwork {
        notebook: u64,
        request: ::notes::ArtworkRequest,
        data: Option<String>,
    },
    #[cfg(feature = "host")]
    Settings {
        command: Command,
        result: std::result::Result<Value, crate::text::Text>,
    },
    Document {
        pipe: Uuid,
        attempt: Uuid,
        result: Result<crate::canvas::PipeEnds>,
    },
    #[cfg(feature = "host")]
    Provider {
        command: Command,
        result: Result<Value>,
    },
    #[cfg(feature = "host")]
    Folders {
        command: Command,
        result: Result<crate::protocol::FolderList>,
    },
    #[cfg(feature = "host")]
    Repositories {
        command: Command,
        result: Result<crate::protocol::RepositoryList>,
    },
    #[cfg(feature = "host")]
    SleepChecked {
        command: Command,
        result: std::io::Result<()>,
    },
    #[cfg(feature = "host")]
    Slept {
        result: std::io::Result<()>,
        slept: bool,
    },
    Asked {
        command: Command,
        computer: String,
        result: Result<Value>,
    },
    Checked {
        held: Box<sharing::Held>,
        facts: sharing::Facts,
    },
    WakeDescribed {
        device: String,
        number: u64,
        reported: Option<crate::protocol::WakeTest>,
        result: Result<crate::protocol::WakeDetails>,
    },
    OwnNetwork {
        own: crate::wake::OwnNetwork,
        connects: u64,
        number: u64,
    },
    WakeFinished {
        device: String,
        details: crate::protocol::WakeDetails,
        lifetime: CancellationToken,
        result: Option<crate::wake::Tested>,
    },
    #[cfg(feature = "host")]
    WakeRead {
        command: Command,
        own: crate::wake::OwnNetwork,
    },
    #[cfg(feature = "host")]
    WakeSignaled {
        command: Command,
        signal: Result<crate::protocol::WakeSignal>,
    },
    SessionDetails {
        device: String,
        result: Result<Value>,
    },
    DosiLive {
        turn: String,
        result: Result<Value>,
    },
    DosiAttachments {
        command: Command,
        canvas: Uuid,
        conversation: Option<String>,
        result: Result<Vec<crate::dosi::DosiAttachment>>,
    },
    Checkpoint {
        reply: oneshot::Sender<Result<crate::network::CheckpointCut>>,
        result: Result<crate::network::CheckpointCut>,
    },
    HeadlessControl {
        reply: oneshot::Sender<Result<()>>,
        result: Result<()>,
    },
    Subscribed {
        target: TerminalTarget,
        reply: oneshot::Sender<Result<Subscription>>,
        result: Result<Subscription>,
    },
}

impl Runtime {
    pub(super) fn complete(&mut self, job: Job) {
        if self.synchronize_account().is_err() {
            return;
        }
        let current = self.in_scope(&job.scope);
        match job.completion {
            Completion::Speech { request, result } => {
                if current {
                    self.speech_updated(request, result);
                }
            }
            #[cfg(feature = "host")]
            Completion::MeetingNotes { app, result } => {
                if current && let Err(error) = result {
                    self.tell(app, json!({"type":"meeting.notice","message":error.text()}));
                }
            }
            #[cfg(feature = "host")]
            Completion::Input { result } => {
                if current && let Err(error) = result {
                    self.dosi_input_failed(&error);
                }
            }
            Completion::Typed {
                session,
                incarnation,
                number,
                reply,
                result,
            } => {
                if let Some(waiting) = self.typing.get_mut(&session) {
                    *waiting = waiting.saturating_sub(1);
                    if *waiting == 0 {
                        self.typing.remove(&session);
                    }
                }
                if current {
                    self.finish_input(session, incarnation, number, result, reply);
                } else if let Some(reply) = reply {
                    drop(reply.send(Err(Error::Stale)));
                }
            }
            Completion::Initialized(result) => {
                self.initializing = false;
                self.emit(self.auth_event());
                if job.scope.network_generation == self.network.generation()
                    && let Err(error) = result
                    && !matches!(error, Error::Stale)
                {
                    tracing::warn!(%error, "the account did not start");
                }
                #[cfg(feature = "host")]
                self.publish_locals();
            }
            #[cfg(feature = "host")]
            Completion::Created { id, result } => {
                self.created(id, result, current);
                if !self.local.contains_key(&id) {
                    self.links.retire(id);
                    if let Some(message) = self.restore.failed(id) {
                        self.tell_apps(&json!({"type":"session.notice","message":message}));
                    }
                    self.launcher.release_quiet(id);
                }
            }
            #[cfg(feature = "host")]
            Completion::Account {
                id,
                group,
                account,
                folder,
                agent,
                outside,
                note,
                settings,
            } => {
                if let Some(local) = self.local.get_mut(&id) {
                    drop(local.terminal.set_account(group, account));
                    let same_program = local.entry.program.as_deref() == Some(agent.name());
                    if same_program {
                        let source = if agent == crate::agents::Agent::Copilot
                            && !outside
                            && account.is_some()
                        {
                            folder
                                .clone()
                                .map(crate::agents::decisions::Account::Folder)
                        } else {
                            None
                        };
                        local
                            .terminal
                            .canvas
                            .desktop
                            .copilot(&self.launcher, source);
                        local.account_folder = folder;
                    }
                    let settings = local.ran(agent, settings.changed(&local.changed));
                    if !settings.is_empty() {
                        drop(local.terminal.set_settings(group, settings));
                    }
                    let outside = outside && same_program;
                    let note = note.filter(|_| same_program && local.entry.face.is_none());
                    if local.entry.program_outside != outside || local.entry.program_note != note {
                        local.entry.program_outside = outside;
                        local.entry.program_note = note;
                        self.publish_catalog();
                    }
                }
            }
            #[cfg(feature = "host")]
            Completion::Conversation { id, program, line } => {
                if let Some(local) = self.local.get_mut(&id) {
                    let current = local.entry.program.as_deref() == Some(program.as_str());
                    local.conversation.found(line.filter(|_| current));
                }
            }
            Completion::BackendClient {
                command,
                requested,
                generation,
                result,
            } => self.network_completed(&job.scope, &command, requested, generation, result),
            Completion::Connected {
                id,
                attempt,
                result,
            } => self.connected(id, attempt, result, current),
            #[cfg(feature = "host")]
            Completion::Published {
                id,
                incarnation,
                refused,
                result,
            } => self.published(id, incarnation, refused, result, current),
            #[cfg(feature = "host")]
            Completion::Told { id, result } => {
                if current {
                    self.told(id, result);
                }
            }
            #[cfg(feature = "host")]
            Completion::WentOn { id, token, result } => {
                if current && !token.is_cancelled() {
                    self.went_on(id, result);
                }
            }
            #[cfg(feature = "host")]
            Completion::Counted { id, changes } => self.counted(id, changes),
            #[cfg(feature = "host")]
            Completion::ChangesShown { result } => {
                if let Err(error) = result {
                    tracing::debug!(%error, "the diff of a terminal was not shown");
                }
            }
            #[cfg(feature = "host")]
            Completion::AgentTyped { id, line, result } => {
                self.agent_typed(id, line, result, current);
            }
            #[cfg(feature = "host")]
            Completion::AgentChangeDue => {
                if current {
                    self.type_agent_changes();
                }
            }
            #[cfg(feature = "host")]
            Completion::Mentioned { id, answers } => {
                if current {
                    self.mentions.checked(id, &answers);
                    self.tell_mentions();
                }
            }
            Completion::Unpublished { id, result } if current => {
                self.unpublishing.remove(&id);
                match result {
                    Ok(()) => {
                        #[cfg(feature = "host")]
                        self.retiring.remove(&id);
                    }
                    Err(error) => tracing::debug!(%id, %error, "session retirement deferred"),
                }
            }
            Completion::BackgroundDue { command, pausing } => {
                if pausing.is_cancelled() {
                    self.result(&command);
                } else {
                    self.pausing = None;
                    let paused = self.network.pause();
                    self.spawn(async move {
                        paused.await;
                        Completion::Paused { command }
                    });
                }
            }
            Completion::Paused { command } => self.result(&command),
            Completion::TakenBack { marked, result } if current => match (result, marked) {
                (Ok(()), crate::network::Marked::Session(id)) => {
                    if self.unread.taken_back(&id.to_string()) {
                        self.publish_catalog();
                    }
                }
                (Ok(()), crate::network::Marked::Project(id)) => {
                    let id = id.to_string();
                    self.project_looked.remove(&id);
                    if self.project_unread.taken_back(&id) {
                        self.publish_projects();
                    }
                }
                (Err(error), marked) => {
                    tracing::debug!(%error, ?marked, "an unread mark stays until its next take-back");
                }
            },
            Completion::Seen {
                id,
                request,
                result,
            } if current => {
                if let Err(error) = result {
                    tracing::debug!(%error, "a session did not hear that its person read it");
                }
                self.action_finished(id, &request);
            }
            Completion::Terminal { command, result } if current => {
                if result.is_err()
                    && let Command::CloseSession { session_id, .. } = &command
                    && self.faces.finish(session_id)
                {
                    self.publish_catalog();
                }
                match result {
                    Ok(()) => self.result(&command),
                    Err(_) if self.closed_and_gone(&command) => self.result(&command),
                    Err(error) => self.error(&command, &error),
                }
                if let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) {
                    self.action_finished(id, command.request_id());
                }
            }
            #[cfg(feature = "host")]
            Completion::Provider { command, result } if current => match result {
                Ok(value) => {
                    if matches!(
                        command,
                        Command::InstallAgent { .. } | Command::UpdateAgent { .. }
                    ) {
                        self.follow_installs();
                    }
                    self.learn_agents(&command, &value);
                    self.emit(json!({"type":"provider.result", "requestId":command.request_id(), "operation":command.operation(), "result":value}));
                }
                Err(error) => self.error(&command, &error),
            },
            #[cfg(feature = "host")]
            Completion::Repositories { command, result } if current => match result {
                Ok(repositories) => {
                    self.emit(json!({"type":"repositories.result", "requestId":command.request_id(), "operation":command.operation(), "repositories":repositories}));
                }
                Err(error) => self.error(&command, &error),
            },
            #[cfg(feature = "host")]
            Completion::SleepChecked { command, result } if current => {
                self.sleep_checked(&command, result);
            }
            #[cfg(feature = "host")]
            Completion::Slept { result, slept } => self.slept(&result, slept),
            #[cfg(feature = "host")]
            Completion::Folders { command, result } if current => match result {
                Ok(folders) => {
                    self.emit(json!({"type":"folders.result", "requestId":command.request_id(), "operation":command.operation(), "folders":folders}));
                }
                Err(error) => self.error(&command, &error),
            },
            Completion::Asked {
                command,
                computer,
                result,
            } if current => {
                if let Err(error) =
                    result.and_then(|answer| self.asked(&command, &computer, answer))
                {
                    self.error(&command, &error);
                }
            }
            Completion::Checked { held, facts } => self.checked(*held, &facts, current),
            Completion::WakeDescribed {
                device,
                number,
                reported,
                result,
            } if current => self.wake_described(device, number, reported.as_ref(), result),
            Completion::OwnNetwork {
                own,
                connects,
                number,
            } => self.own_network_read(own, connects, number),
            Completion::WakeFinished {
                device,
                details,
                lifetime,
                result: Some(result),
            } if current && !lifetime.is_cancelled() => {
                self.wake_finished(&device, &details, result)
            }
            Completion::WakeDescribed { .. } | Completion::WakeFinished { .. } => {}
            #[cfg(feature = "host")]
            Completion::WakeRead { command, own } if current => self.wake_read(&command, own),
            #[cfg(feature = "host")]
            Completion::WakeSignaled { command, signal } if current => {
                self.wake_signaled(&command, signal);
            }
            Completion::SessionDetails { device, result } if current => {
                self.details_answered(&device, result);
            }
            Completion::SessionDetails { .. } => {}
            Completion::DosiLive { turn, result } if current => self.dosi_watched(&turn, result),
            Completion::DosiLive { .. } => {}
            Completion::DosiAttachments {
                command,
                canvas,
                conversation,
                result,
            } if current => {
                self.dosi_files_ready(&command, canvas, conversation.as_deref(), result);
            }
            Completion::DosiAttachments { command, .. } => {
                self.error(&command, &Error::Stale.before_send())
            }
            Completion::Checkpoint { reply, result } => {
                drop(reply.send(if current { result } else { Err(Error::Stale) }));
            }
            Completion::HeadlessControl { reply, result } => {
                drop(reply.send(if current { result } else { Err(Error::Stale) }));
            }
            Completion::Subscribed {
                target,
                reply,
                result,
            } => match result {
                Ok(subscription) if current => {
                    if let Err(Ok(subscription)) = reply.send(Ok(subscription)) {
                        target.unsubscribe(subscription.connection_id);
                    }
                }
                Ok(subscription) => {
                    target.unsubscribe(subscription.connection_id);
                    drop(reply.send(Err(Error::Stale)));
                }
                Err(error) => {
                    drop(reply.send(Err(error)));
                }
            },
            Completion::Unpublished { .. }
            | Completion::TakenBack { .. }
            | Completion::Seen { .. } => {}
            Completion::Terminal { command, .. } => self.error(&command, &Error::Stale),
            Completion::Read { command, result } if current => match result {
                Ok(text) => {
                    let mut value = super::events::answer(&command, Ok(()));
                    value["text"] = json!(text);
                    self.emit(value);
                }
                Err(error) => self.error(&command, &error),
            },
            Completion::Read { command, .. } => self.error(&command, &Error::Stale),
            Completion::ChatMessage {
                command,
                pipe,
                frame,
            } if current => match frame {
                Ok(frame) => self.deliver_message(command, pipe, frame),
                Err(error) => self.error(&command, &error.before_send()),
            },
            Completion::ChatMessage { command, .. } => {
                self.error(&command, &Error::Stale.before_send())
            }
            Completion::ChatPicture { ticket, file } => {
                self.picture_saved(ticket, if current { file } else { Err(Error::Stale) });
            }
            Completion::Canvas { command, result } if current => match result {
                Ok(answer) => {
                    #[cfg(feature = "host")]
                    self.sync_canvas(command.session_id().unwrap_or_default());
                    let mut value = super::events::answer(&command, Ok(()));
                    value["answer"] = json!(answer);
                    self.emit(value);
                }
                Err(message) => self.error(&command, &Error::Text(message)),
            },
            Completion::Canvas { command, .. } => self.error(&command, &Error::Stale),
            Completion::NoteArtwork {
                notebook,
                request,
                data,
            } => {
                if current && self.notes.state() == Some(notebook) {
                    self.artwork_answer(request, data);
                }
            }
            #[cfg(feature = "host")]
            Completion::Settings { command, result } => match result {
                Ok(fields) => {
                    let mut value = super::events::answer(&command, Ok(()));
                    if let (Some(value), Value::Object(fields)) = (value.as_object_mut(), fields) {
                        value.extend(fields);
                    }
                    self.emit(value);
                }
                Err(message) => self.error(&command, &Error::Text(message)),
            },
            Completion::Document {
                pipe,
                attempt,
                result,
            } => self.document_opened(pipe, attempt, result, current),
            #[cfg(feature = "host")]
            Completion::Provider { command, .. }
            | Completion::Folders { command, .. }
            | Completion::Repositories { command, .. }
            | Completion::SleepChecked { command, .. }
            | Completion::WakeRead { command, .. }
            | Completion::WakeSignaled { command, .. } => {
                self.error(&command, &Error::Stale);
            }
            Completion::Asked { command, .. } => self.error(&command, &Error::Stale),
        }
    }
}

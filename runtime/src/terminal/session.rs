use std::{
    collections::VecDeque,
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use kodosi_pty::{Foreground, KodosiPty, PtyReader, ShutdownStage, Transfer, WaitOutcome};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::SentFile;
use super::context::{Contexts, LocalMachine, TerminalContext};
use super::emulator::{SessionTerminal, SessionTerminalHandle, TerminalEffect};
use super::mailbox::{Answer, MOST_WAITING_INPUT, Mailbox, Reply, refused, reserve};
use super::status::ProgramStatusRecords;
use super::subscribers::{MAX_RAW_BYTES, Subscribers};
use super::title::titles_look_same;
use super::views::Views;
use super::{
    AgentRuns, BlockedKind, CellPixels, ChatAgent, Checkpoint, ControlFrame, DataFrame, NO_AGENT,
    ProgramState, SessionChange, Subscription, TYPING, TerminalFace, TerminalLook, TerminalSize,
    ViewSize, agent_asks, someone_typing,
};
use crate::{
    Error, Result,
    canvas::{Canvas, CanvasHandle, CanvasView, screen::ScreenState},
    chat::{ChatHandle, SessionChat},
    network::{CheckpointCut, FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    text::Text,
};

mod host_requests;
mod input;
mod launch;
mod report;
mod size;

use input::{InputCompletion, Line, PendingWrite, StartLine, TypedLine};
use size::{Controller, size_not_applied};

const HOST_REQUESTS: usize = 64;
const READ_BYTES: usize = MAX_RAW_BYTES;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
const START_PATIENCE: Duration = Duration::from_secs(3);
const START_LIMIT: Duration = Duration::from_secs(15);
const LINE_STARTS_WITHIN: Duration = if kodosi_pty::CONSOLE_HOST {
    Duration::from_secs(15)
} else {
    Duration::from_secs(2)
};
const PROMPT_QUIET: Duration = Duration::from_millis(300);
const PROGRAM_STARTS: Duration = Duration::from_millis(200);
const BUSY_UPKEEP: Duration = Duration::from_millis(20);
const IDLE_UPKEEP: Duration = Duration::from_millis(250);

type Completion = Option<std::result::Result<(), Text>>;

enum InputKind {
    Keys,
    Message {
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<crate::agents::Agent>,
    },
    Resume(Uuid),
}

enum Request {
    Subscribe(Reply<Subscription>),
    Checkpoint {
        connection: Uuid,
        reply: Reply<CheckpointCut>,
    },
    Unsubscribe(Uuid),
    Input {
        connection: Uuid,
        write: PendingWrite,
    },
    Paste {
        paths: Vec<PathBuf>,
        text: String,
        reply: Reply<()>,
    },
    Send {
        write: PendingWrite,
        kind: InputKind,
    },
    AwaitResume(tokio_util::sync::DropGuard),
    Read {
        history: bool,
        reply: Reply<String>,
    },
    PrimaryHistory(Reply<Vec<u8>>),
    Resize {
        connection: Uuid,
        size: ViewSize,
        claim: bool,
        reply: Reply<()>,
    },
    Focus {
        connection: Uuid,
        focused: bool,
        returning: bool,
        reply: Reply<()>,
    },
    Interrupt(Reply<()>),
    Run {
        command: String,
        reply: Reply<()>,
    },
    Start(String),
    Foreground {
        variable: &'static str,
        reply: Reply<Foreground>,
    },
    Account {
        group: Option<u32>,
        account: Option<u8>,
    },
    Settings {
        group: Option<u32>,
        settings: crate::agents::AgentSettings,
    },
    Pending(Option<crate::agents::AgentSettings>),
    OfferContinue,
    Changes(Option<crate::worktree::WorktreeChanges>),
}

#[derive(Debug, Default)]
struct RunningAgent {
    settings: Option<crate::agents::AgentSettings>,
    pending: Option<crate::agents::AgentSettings>,
}

#[derive(Clone)]
pub(crate) struct TerminalSession {
    pub incarnation_id: Uuid,
    pub(crate) process: Option<kodosi_os::process::Identity>,
    pub canvas: CanvasHandle,
    pub chat: ChatHandle,
    mailbox: Mailbox<Request>,
    pub host_requests: mpsc::Sender<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    completion: watch::Receiver<Completion>,
    input_budget: Arc<Semaphore>,
    files: PathBuf,
}

impl TerminalSession {
    pub(crate) fn output(&self) -> broadcast::Receiver<PublishedFrame> {
        self.output.subscribe()
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.mailbox.is_closed()
    }

    pub(crate) fn subscribe(&self) -> Answer<Subscription> {
        self.mailbox.ask(Request::Subscribe)
    }

    pub(crate) fn checkpoint(&self, connection: Uuid) -> Answer<CheckpointCut> {
        self.mailbox
            .ask(|reply| Request::Checkpoint { connection, reply })
    }

    pub(crate) fn unsubscribe(&self, connection: Uuid) {
        drop(self.mailbox.send(Request::Unsubscribe(connection)));
    }

    #[cfg(all(test, unix))]
    pub(crate) fn input(&self, connection: Uuid, bytes: Bytes) -> Result<()> {
        let write = PendingWrite::new(bytes, &self.input_budget, None)?;
        self.mailbox.send(Request::Input { connection, write })
    }

    pub(crate) fn write_input(&self, connection: Uuid, bytes: Bytes) -> Answer<()> {
        self.write_for(bytes, None, |write| Request::Input { connection, write })
    }

    fn write_for(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
        request: impl FnOnce(PendingWrite) -> Request,
    ) -> Answer<()> {
        PendingWrite::new(bytes, &self.input_budget, authorization)
            .and_then(|mut write| {
                self.mailbox.post(|reply| {
                    write.completion = Some(InputCompletion::Local(reply));
                    request(write)
                })
            })
            .unwrap_or_else(refused)
    }

    pub(crate) async fn paste(
        &self,
        pictures: Vec<SentFile>,
        mut paths: Vec<PathBuf>,
        text: String,
    ) -> Result<()> {
        if !pictures.is_empty() {
            let folder = self.files.clone();
            let mut kept = tokio::task::spawn_blocking(move || {
                pictures
                    .iter()
                    .map(|file| super::keep_file(&folder, file))
                    .collect::<Result<Vec<_>>>()
            })
            .await
            .unwrap_or_else(|error| {
                Err(Error::Other(format!("The pictures were not kept: {error}")))
            })
            .map_err(Error::before_send)?;
            kept.append(&mut paths);
            paths = kept;
        }
        self.mailbox
            .post(|reply| Request::Paste { paths, text, reply })
            .map_err(Error::before_send)?
            .await
    }

    pub(crate) fn send_input(&self, bytes: Bytes) -> Answer<()> {
        self.send_as(bytes, None, InputKind::Keys)
    }

    pub(crate) fn message(&self, bytes: Bytes, delivery: Uuid) -> Answer<()> {
        let kind = InputKind::Message {
            delivery,
            connection: None,
            expected: None,
        };
        self.send_as(bytes, None, kind)
    }

    pub(crate) fn prompt(
        &self,
        bytes: Bytes,
        agent: crate::agents::Agent,
        delivery: Uuid,
    ) -> Answer<()> {
        let kind = InputKind::Message {
            delivery,
            connection: None,
            expected: Some(agent),
        };
        self.send_as(bytes, None, kind)
    }

    pub(crate) fn await_resume(&self) -> Result<CancellationToken> {
        let token = CancellationToken::new();
        self.chat.await_resume(token.clone().drop_guard())?;
        self.mailbox
            .send(Request::AwaitResume(token.clone().drop_guard()))?;
        Ok(token)
    }

    pub(crate) fn resume_input(
        &self,
        bytes: Bytes,
        token: CancellationToken,
        delivery: Uuid,
    ) -> Answer<()> {
        self.send_as(bytes, Some(token), InputKind::Resume(delivery))
    }

    fn send_as(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
        kind: InputKind,
    ) -> Answer<()> {
        self.write_for(bytes, authorization, |write| Request::Send { write, kind })
    }

    pub(crate) fn read(&self, history: bool) -> Answer<String> {
        self.mailbox.ask(|reply| Request::Read { history, reply })
    }

    pub(crate) fn primary_history(&self) -> Answer<Vec<u8>> {
        self.mailbox.ask(Request::PrimaryHistory)
    }

    pub(crate) fn resize(&self, connection: Uuid, size: ViewSize, claim: bool) -> Answer<()> {
        self.mailbox.ask(|reply| Request::Resize {
            connection,
            size,
            claim,
            reply,
        })
    }

    pub(crate) fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.mailbox.ask(|reply| Request::Focus {
            connection,
            focused,
            returning,
            reply,
        })
    }

    pub(crate) fn interrupt(&self) -> Answer<()> {
        self.mailbox.ask(Request::Interrupt)
    }

    pub(crate) fn run(&self, command: String) -> Answer<()> {
        self.mailbox.ask(|reply| Request::Run { command, reply })
    }

    pub(crate) fn start(&self, command: String) -> Result<()> {
        self.mailbox.send(Request::Start(command))
    }

    pub(crate) fn set_account(&self, group: Option<u32>, account: Option<u8>) -> Result<()> {
        self.mailbox.send(Request::Account { group, account })
    }

    pub(crate) fn set_settings(
        &self,
        group: Option<u32>,
        settings: crate::agents::AgentSettings,
    ) -> Result<()> {
        self.mailbox.send(Request::Settings { group, settings })
    }

    pub(crate) fn set_pending(&self, pending: Option<crate::agents::AgentSettings>) -> Result<()> {
        self.mailbox.send(Request::Pending(pending))
    }

    pub(crate) fn offer_continue(&self) -> Result<()> {
        self.mailbox.send(Request::OfferContinue)
    }

    pub(crate) fn set_changes(
        &self,
        changes: Option<crate::worktree::WorktreeChanges>,
    ) -> Result<()> {
        self.mailbox.send(Request::Changes(changes))
    }

    pub(crate) fn foreground(&self, variable: &'static str) -> Answer<Foreground> {
        self.mailbox
            .ask(|reply| Request::Foreground { variable, reply })
    }

    pub(crate) fn close(&self) -> impl Future<Output = Result<()>> + Send + use<> {
        self.mailbox.close();
        let mut completion = self.completion.clone();
        async move {
            tokio::time::timeout(STOP_TIMEOUT, async {
                loop {
                    let result = completion.borrow_and_update().clone();
                    if let Some(result) = result {
                        return result.map_err(Error::Text);
                    }
                    completion.changed().await.map_err(|_| {
                        Error::Other("Terminal shutdown was not confirmed.".to_owned())
                    })?;
                }
            })
            .await
            .map_err(|_| Error::Other("Terminal shutdown was not confirmed in time.".to_owned()))?
        }
    }

    pub(crate) fn cancel(&self) {
        self.mailbox.close();
    }
}

struct LocalActor {
    id: Uuid,
    incarnation: Uuid,
    pty: KodosiPty,
    reader: PtyReader,
    emulator: SessionTerminalHandle,
    commands: mpsc::Receiver<Request>,
    host: mpsc::Receiver<HostRequest>,
    output: broadcast::Sender<PublishedFrame>,
    changes: mpsc::Sender<SessionChange>,
    cancellation: CancellationToken,
    completed: watch::Sender<Completion>,
    input_budget: Arc<Semaphore>,
    subscribers: Subscribers,
    queue: VecDeque<PendingWrite>,
    views: Views<Controller>,
    typed_at: Option<tokio::time::Instant>,
    line: Option<(Line, tokio::time::Instant)>,
    resume: Option<tokio_util::sync::DropGuard>,
    size: TerminalSize,
    cell: CellPixels,
    sequence: u64,
    host_stop_reply: Option<oneshot::Sender<std::result::Result<serde_json::Value, Text>>>,
    program: Option<String>,
    account: Option<u8>,
    agent: RunningAgent,
    clear_line: &'static str,
    shell: String,
    start: Option<StartLine>,
    typed_line: Option<TypedLine>,
    output_at: Option<tokio::time::Instant>,
    prompt: bool,
    viewers: crate::canvas::Viewers,
    local_view: bool,
    presence_due: bool,
    working_directory: PathBuf,
    repository_directory: Option<PathBuf>,
    observed_directory: Option<PathBuf>,
    title: Option<String>,
    published_title: Option<String>,
    status: ProgramStatusRecords,
    status_program: Option<u32>,
    published_status: Option<super::ProgramStatus>,
    contexts: Contexts,
    published_context: Option<TerminalContext>,
    canvas: CanvasHandle,
    canvas_state: watch::Receiver<Canvas>,
    canvas_due: bool,
    published_canvas: CanvasView,
    screen_state: watch::Receiver<ScreenState>,
    chat: ChatHandle,
    chat_linked: watch::Receiver<Option<ChatAgent>>,
    published_chat: (Option<TerminalFace>, u8, Option<AgentRuns>),
    host_look: watch::Receiver<TerminalLook>,
    look: TerminalLook,
    files: PathBuf,
    saving: JoinSet<()>,
    stopped: bool,
    rested: bool,
    branch_changes: Option<crate::worktree::WorktreeChanges>,
    metadata_dirty: bool,
    next_program_check: tokio::time::Instant,
    next_refresh: tokio::time::Instant,
}

impl LocalActor {
    fn busy(&self) -> bool {
        self.start.is_some() || !self.queue.is_empty() || self.subscribers.behind()
    }

    async fn maintain(&mut self) -> Option<Text> {
        self.subscribers.prune();
        self.refresh_presence();
        self.type_start_line();
        if self.subscribers.caught_up() && tokio::time::Instant::now() >= self.next_refresh {
            match self.checkpoint().await {
                Ok(checkpoint) => self.subscribers.refresh(&checkpoint, self.sequence),
                Err(error) => {
                    tracing::warn!(id = %self.id, %error, "terminal view refresh failed; it will be tried again");
                    self.next_refresh = tokio::time::Instant::now() + Duration::from_secs(1);
                }
            }
        }
        if tokio::time::Instant::now() >= self.next_program_check {
            self.next_program_check = tokio::time::Instant::now() + Duration::from_secs(1);
            self.observe_foreground();
        }
        self.follow_look().await;
        self.publish_status();
        self.publish_context();
        self.publish_canvas();
        self.publish_screen();
        self.publish_chat();
        if !titles_look_same(self.title.as_deref(), self.published_title.as_deref())
            && self
                .changes
                .try_send(SessionChange::Title {
                    id: self.id,
                    title: self.title.clone(),
                })
                .is_ok()
        {
            self.published_title.clone_from(&self.title);
        }
        self.publish_metadata();
        for controller in self.views.gone() {
            if let Some(reason) = self.release(controller).await {
                return Some(reason);
            }
        }
        self.drop_cancelled_input();
        None
    }

    async fn apply_output(&mut self, bytes: Bytes, accepting_input: bool) -> Result<()> {
        self.output_at = Some(tokio::time::Instant::now());
        let shown = bytes.clone();
        let effects = self
            .emulator
            .ask(move |terminal| terminal.process_output(&shown))
            .await?;
        self.subscribers.data(&DataFrame {
            sequence: self.sequence,
            bytes: bytes.clone(),
        });
        drop(self.output.send(PublishedFrame::Raw {
            sequence: self.sequence,
            bytes,
        }));
        self.sequence += 1;
        let mut writer: Option<Option<u32>> = None;
        for effect in effects {
            match effect {
                TerminalEffect::PtyWrite(bytes) => {
                    if accepting_input && let Err(error) = self.enqueue(Bytes::from(bytes), None) {
                        tracing::warn!(id = %self.id, %error, "terminal reply dropped because the input queue is full");
                    }
                }
                TerminalEffect::Cwd(path) => {
                    self.set_working_directory(path);
                }
                TerminalEffect::Title(title) => {
                    let title = (!title.trim().is_empty()).then_some(title);
                    self.metadata_dirty |=
                        !titles_look_same(self.title.as_deref(), title.as_deref());
                    self.title = title;
                }
                TerminalEffect::Bell => {
                    drop(self.changes.try_send(SessionChange::Bell { id: self.id }));
                }
                TerminalEffect::ProgramStatus(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.check_status_owner(writer);
                    self.status.apply(report);
                    self.status_program = writer;
                    self.publish_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Progress(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.check_status_owner(writer);
                    self.status.apply_progress(report);
                    self.status_program = writer;
                    self.publish_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Reset => {
                    self.line = None;
                    self.status.reset();
                    self.publish_status();
                }
                TerminalEffect::Context(signal) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.contexts.apply(signal, writer);
                    self.publish_context();
                }
                TerminalEffect::DesktopNotification { title, body } => {
                    if !self.reports_wait() {
                        drop(self.changes.try_send(SessionChange::Notification {
                            id: self.id,
                            title,
                            body,
                        }));
                    }
                }
            }
        }
        Ok(())
    }

    async fn command(&mut self, command: Request) -> Option<Text> {
        match command {
            Request::Subscribe(reply) => {
                if reply.is_closed() {
                    return None;
                }
                let result = self.checkpoint().await.and_then(|checkpoint| {
                    self.subscribers
                        .subscribe(self.incarnation, checkpoint, self.sequence)
                });
                if let Err(Ok(subscription)) = reply.send(result) {
                    self.subscribers.remove(subscription.connection_id);
                }
                self.refresh_presence();
            }
            Request::Checkpoint { connection, reply } => {
                if reply.is_closed() {
                    return None;
                }
                let result = self.capture_for(connection).await;
                drop(reply.send(result));
            }
            Request::Unsubscribe(connection) => {
                self.subscribers.remove(connection);
                self.refresh_presence();
                return self.release(Controller::Local(connection)).await;
            }
            Request::Input { connection, write } => {
                return self.accept_input(connection, write).await;
            }
            Request::Paste { paths, text, reply } => {
                self.paste(None, paths, text, InputCompletion::Local(reply))
                    .await;
            }
            Request::Send { write, kind } => self.accept_command_input(write, kind).await,
            Request::AwaitResume(guard) => {
                if self.typed_at.is_none() {
                    self.resume = Some(guard);
                }
            }
            Request::Read { history, reply } => {
                if !reply.is_closed() {
                    let text = self.emulator.ask(move |terminal| terminal.text(history));
                    drop(reply.send(text.await));
                }
            }
            Request::PrimaryHistory(reply) => {
                if !reply.is_closed() {
                    let history = self.emulator.ask(SessionTerminal::primary_history);
                    drop(reply.send(history.await));
                }
            }
            Request::Resize {
                connection,
                size,
                claim,
                reply,
            } => return self.local_resize(connection, size, claim, reply).await,
            Request::Focus {
                connection,
                focused,
                returning,
                reply,
            } => {
                if reply.is_closed() {
                    return None;
                }
                let (result, diverged) = match self.subscribers.authorization(connection) {
                    Ok(authorization) => {
                        self.focus_view(
                            Controller::Local(connection),
                            authorization,
                            focused,
                            !returning,
                        )
                        .await
                    }
                    Err(error) => (Err(error), false),
                };
                drop(reply.send(result));
                if diverged {
                    return Some(size_not_applied());
                }
            }
            Request::Interrupt(reply) => {
                if !reply.is_closed() {
                    drop(reply.send(self.interrupt()));
                }
            }
            Request::Run { command, reply } => {
                let result = if self.at_prompt(self.live_program().as_deref()) {
                    self.enqueue(Bytes::from(format!("{}{command}\r", self.clear_line)), None)
                } else {
                    Err(Error::Refused(text!("This session runs a program.")))
                };
                if result.is_ok() {
                    self.resume = None;
                    self.typed_line = Some(TypedLine::now());
                }
                drop(reply.send(result));
            }
            Request::Start(line) => {
                self.start = Some(StartLine {
                    line,
                    since: tokio::time::Instant::now(),
                    early: VecDeque::new(),
                });
            }
            Request::Foreground { variable, reply } => {
                drop(reply.send(Ok(self.pty.foreground(variable))));
            }
            Request::Account { group, account } => {
                if self.program.is_some()
                    && self.account != account
                    && self.pty.foreground_process_group() == group
                    && self
                        .changes
                        .try_send(SessionChange::Account {
                            id: self.id,
                            account,
                        })
                        .is_ok()
                {
                    self.account = account;
                    self.metadata_dirty = true;
                }
            }
            Request::Settings { group, settings } => {
                if self.program.is_some()
                    && self.agent.settings.as_ref() != Some(&settings)
                    && group.is_none_or(|group| self.pty.foreground_process_group() == Some(group))
                    && self
                        .changes
                        .try_send(SessionChange::Settings {
                            id: self.id,
                            settings: settings.clone(),
                        })
                        .is_ok()
                {
                    self.agent.settings = Some(settings);
                    self.metadata_dirty = true;
                }
            }
            Request::Pending(pending) => {
                if self.agent.pending != pending {
                    self.agent.pending = pending;
                    self.metadata_dirty = true;
                }
            }
            Request::OfferContinue => {
                self.rested = false;
                self.set_stopped(true);
            }
            Request::Changes(changes) => {
                if self.branch_changes != changes {
                    self.branch_changes = changes;
                    self.metadata_dirty = true;
                }
            }
        }
        None
    }

    async fn checkpoint(&self) -> Result<Checkpoint> {
        self.emulator
            .ask(|terminal| terminal.checkpoint(true, u64::MAX))
            .await
    }

    async fn capture_for(&self, connection: Uuid) -> Result<CheckpointCut> {
        let authorization = self.subscribers.authorization(connection)?;
        let checkpoint = self.checkpoint().await?;
        if authorization.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok(CheckpointCut {
            checkpoint: self.metadata_checkpoint(checkpoint),
            next_sequence: self.sequence,
        })
    }

    async fn terminate(&mut self, buffer: &mut [u8]) -> std::result::Result<(), Text> {
        let mut readable = true;
        for (stage, grace) in [
            (ShutdownStage::Hangup, Duration::from_millis(500)),
            (ShutdownStage::Terminate, Duration::from_secs(2)),
            (ShutdownStage::Force, Duration::from_secs(2)),
        ] {
            drop(self.pty.request_shutdown(stage));
            let deadline = tokio::time::Instant::now() + grace;
            loop {
                tokio::select! {
                    result = self.pty.wait_within(deadline.saturating_duration_since(tokio::time::Instant::now())) => match result {
                        Ok(WaitOutcome::Reaped) => return Ok(()),
                        Ok(WaitOutcome::TimedOut) => break,
                        Err(error) => return Err(Text::plain(format!("Process termination was not confirmed: {error}"))),
                    },
                    read = self.reader.read(buffer), if readable => match read {
                        Ok(0) | Err(_) => readable = false,
                        Ok(count) => {
                            if self.apply_output(Bytes::copy_from_slice(&buffer[..count]), false).await.is_err() {
                                readable = false;
                            }
                        }
                    }
                }
            }
        }
        Err(text!("Process termination was not confirmed in time."))
    }

    async fn run(mut self) {
        let mut buffer = vec![0_u8; READ_BYTES];
        let mut upkeep = tokio::time::Instant::now() + BUSY_UPKEEP;
        let mut host_open = true;
        let mut canvas_open = true;
        let mut chat_open = true;
        let mut look_open = true;
        let mut screen_open = true;
        let reason = loop {
            if self.cancellation.is_cancelled() {
                break text!("The session stopped.");
            }
            let input = self.pending_input();
            let kept_up = tokio::select! {
                () = self.cancellation.cancelled() => break text!("The session stopped."),
                command = self.commands.recv() => match command {
                    Some(command) => { if let Some(reason) = self.command(command).await { break reason; } false }
                    None => break text!("Kodosi stopped."),
                },
                request = self.host.recv(), if host_open => {
                    if let Some(request) = request {
                        if let Some(reason) = self.host_request(request).await { break reason; }
                    } else {
                        host_open = false;
                    }
                    false
                },
                Some(_) = self.saving.join_next(), if !self.saving.is_empty() => false,
                changed = self.canvas_state.changed(), if canvas_open => {
                    canvas_open = changed.is_ok();
                    if canvas_open {
                        self.canvas_due = true;
                        if self.canvas_state.borrow().view() != self.published_canvas {
                            self.publish_canvas();
                            self.publish_metadata();
                        }
                    }
                    false
                }
                changed = self.chat_linked.changed(), if chat_open => {
                    chat_open = changed.is_ok();
                    if chat_open && self.face() != self.published_chat.0 {
                        self.publish_chat();
                        self.publish_metadata();
                    }
                    false
                }
                changed = self.host_look.changed(), if look_open => { if changed.is_ok() { self.follow_look().await; } else { look_open = false; } false }
                changed = self.screen_state.changed(), if screen_open => { if changed.is_ok() { self.metadata_dirty = true; } else { screen_open = false; } false }
                transfer = self.reader.transfer(&mut buffer, input.as_deref()) => match transfer {
                    Ok(Transfer::Read(0)) => break text!("The session ended."),
                    Ok(Transfer::Read(count)) => {
                        let count = self.reader.read_rest(&mut buffer, count).await;
                        if let Err(error) = self.apply_output(Bytes::copy_from_slice(&buffer[..count]), true).await { break error.text(); }
                        false
                    }
                    Ok(Transfer::Wrote(count)) => { self.wrote(count); false }
                    Err(error) if error.raw_os_error() == Some(5) => break text!("The session ended."),
                    Err(error) => break Text::plain(error.to_string()),
                },
                () = tokio::time::sleep_until(upkeep) => { if let Some(reason) = self.maintain().await { break reason; } true }
            };
            let now = tokio::time::Instant::now();
            upkeep = if !kept_up {
                upkeep.min(now + BUSY_UPKEEP)
            } else if self.busy() {
                now + BUSY_UPKEEP
            } else {
                now + IDLE_UPKEEP
            };
        };
        self.cancellation.cancel();
        self.commands.close();
        self.host.close();
        self.queue.clear();
        while self.commands.try_recv().is_ok() {}
        while self.host.try_recv().is_ok() {}
        let completion = self.terminate(&mut buffer).await;
        if let Some(reply) = self.host_stop_reply.take() {
            drop(
                reply.send(
                    completion
                        .clone()
                        .map(|()| serde_json::json!({"stopped":true})),
                ),
            );
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        loop {
            match tokio::time::timeout_at(deadline, self.reader.read(&mut buffer)).await {
                Ok(Ok(count)) if count > 0 => {
                    if self
                        .apply_output(Bytes::copy_from_slice(&buffer[..count]), false)
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                _ => break,
            }
        }
        let reason = completion.as_ref().err().map_or_else(
            || reason.clone(),
            |error| text!("{reason} {error}", reason = &reason, error = error),
        );
        self.subscribers.close(&reason, self.sequence);
        drop(self.output.send(PublishedFrame::Closed {
            reason: reason.clone(),
            final_sequence: self.sequence,
        }));
        drop(self.emulator);
        drop(self.pty);
        self.saving.abort_all();
        self.completed.send_replace(Some(completion));
        drop(
            self.changes
                .send(SessionChange::Ended {
                    id: self.id,
                    reason,
                })
                .await,
        );
    }
}

#[cfg(all(test, unix))]
#[path = "session_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "session_windows_tests.rs"]
mod windows_tests;

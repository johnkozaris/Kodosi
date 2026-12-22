use std::{
    collections::VecDeque,
    future::{Future, ready},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use bytes::Bytes;
use futures_util::future::BoxFuture;
use kodosi_pty::{Foreground, KodosiPty, PtyReader, ShutdownStage, Transfer, WaitOutcome};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::SentFile;
use super::context::{Contexts, LocalMachine};
use super::emulator::{SessionTerminal, SessionTerminalHandle, TerminalEffect};
use super::mailbox::{Answer, MOST_WAITING_INPUT, Mailbox, refused, reserve};
use super::status::ProgramStatusRecords;
use super::subscribers::{MAX_RAW_BYTES, Subscribers};
use super::title::titles_look_same;
use super::views::Views;
use super::{
    AgentRuns, BlockedKind, CellPixels, ChatAgent, Checkpoint, ControlFrame, DataFrame, NO_AGENT,
    ProgramState, Said, SessionChange, SessionView, Subscription, TERMINAL_TITLE_MAX_BYTES, TYPING,
    Terminal, TerminalFace, TerminalLook, TerminalMetadata, TerminalSize, ViewSize, agent_asks,
    someone_typing,
};
use crate::{
    Error, Result,
    agents::Agent,
    canvas::{Canvas, CanvasHandle, screen::ScreenState},
    chat::{ChatHandle, SessionChat},
    network::{CheckpointCut, FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    text::Text,
};

mod host_requests;
mod input;
mod launch;
mod report;
mod size;

pub(crate) use launch::NewSession;

use input::{Done, Line, PendingWrite, StartLine, TypedLine};
use size::Controller;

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

/// What the task of a session does with its own state.
type Step = Box<dyn for<'a> FnOnce(&'a mut LocalActor) -> BoxFuture<'a, ()> + Send>;

#[derive(Clone)]
pub(crate) struct TerminalSession {
    pub incarnation_id: Uuid,
    pub(crate) process: Option<kodosi_os::process::Identity>,
    pub canvas: CanvasHandle,
    pub chat: ChatHandle,
    pub record: watch::Sender<TerminalMetadata>,
    pub prompt: watch::Receiver<bool>,
    mailbox: Mailbox<Step>,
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

    fn step(
        &self,
        work: impl for<'a> FnOnce(&'a mut LocalActor) -> BoxFuture<'a, ()> + Send + 'static,
    ) -> Result<()> {
        self.mailbox.send(Box::new(work))
    }

    /// Does the work in the session's task, unless nobody waits for its answer any more.
    fn ask<T: Send + 'static>(
        &self,
        work: impl for<'a> FnOnce(&'a mut LocalActor) -> BoxFuture<'a, Result<T>> + Send + 'static,
    ) -> Answer<T> {
        self.mailbox.ask(|reply| {
            Box::new(|actor| {
                Box::pin(async move {
                    if !reply.is_closed() {
                        drop(reply.send(work(actor).await));
                    }
                })
            })
        })
    }

    /// Hands input over. The answer comes when all of it is written.
    fn write(
        &self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
        take: impl for<'a> FnOnce(&'a mut LocalActor, PendingWrite) -> BoxFuture<'a, ()>
        + Send
        + 'static,
    ) -> Answer<()> {
        PendingWrite::new(bytes, &self.input_budget, authorization)
            .and_then(|mut write| {
                self.mailbox.post(|reply| {
                    write.done = Some(Box::new(|result| drop(reply.send(result))));
                    Box::new(|actor| take(actor, write))
                })
            })
            .unwrap_or_else(refused)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn input(&self, connection: Uuid, bytes: Bytes) -> Result<()> {
        let write = PendingWrite::new(bytes, &self.input_budget, None)?;
        self.step(move |actor| Box::pin(actor.take_typing(connection, write)))
    }

    async fn paste_here(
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
            .post(|reply| {
                let done: Done = Box::new(|result| drop(reply.send(result)));
                Box::new(|actor| Box::pin(actor.paste(None, paths, text, done)))
            })
            .map_err(Error::before_send)?
            .await
    }

    /// A message for this agent and no other.
    pub(crate) fn prompt(&self, bytes: Bytes, agent: Agent, delivery: Uuid) -> Answer<()> {
        self.send_message(bytes, delivery, Some(agent))
    }

    fn send_message(&self, bytes: Bytes, delivery: Uuid, expected: Option<Agent>) -> Answer<()> {
        self.write(bytes, None, move |actor, write| {
            Box::pin(actor.take_message(write, delivery, None, expected))
        })
    }

    pub(crate) fn await_resume(&self) -> Result<CancellationToken> {
        let token = CancellationToken::new();
        self.chat.await_resume(token.clone().drop_guard())?;
        let guard = token.clone().drop_guard();
        self.step(|actor| {
            if actor.typed_at.is_none() {
                actor.resume = Some(guard);
            }
            done()
        })?;
        Ok(token)
    }

    pub(crate) fn resume_input(
        &self,
        bytes: Bytes,
        token: CancellationToken,
        delivery: Uuid,
    ) -> Answer<()> {
        self.write(bytes, Some(token), move |actor, write| {
            Box::pin(actor.take_resume(write, delivery))
        })
    }

    pub(crate) fn primary_history(&self) -> Answer<Vec<u8>> {
        self.ask(|actor| Box::pin(actor.emulator.ask(SessionTerminal::primary_history)))
    }

    pub(crate) fn run(&self, command: String) -> Answer<()> {
        self.ask(move |actor| Box::pin(ready(actor.run_line(&command))))
    }

    /// Types this line as soon as the new shell waits at its prompt.
    pub(crate) fn start(&self, line: String) -> Result<()> {
        self.step(|actor| {
            actor.start = Some(StartLine {
                line,
                since: tokio::time::Instant::now(),
                early: VecDeque::new(),
            });
            done()
        })
    }

    pub(crate) fn offer_continue(&self) -> Result<()> {
        self.step(|actor| {
            actor.rested = false;
            actor.set_stopped(true);
            done()
        })
    }

    pub(crate) fn foreground(&self, variable: &'static str) -> Answer<Foreground> {
        self.ask(|actor| Box::pin(ready(Ok(actor.pty.foreground(variable)))))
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
}

impl Terminal for TerminalSession {
    fn subscribe(&self) -> Answer<Subscription> {
        self.ask(|actor| {
            Box::pin(async move {
                let checkpoint = actor.checkpoint().await?;
                let view =
                    actor
                        .subscribers
                        .subscribe(actor.incarnation, checkpoint, actor.sequence)?;
                actor.tell_presence();
                Ok(view)
            })
        })
    }

    fn unsubscribe(&self, connection: Uuid) {
        drop(self.step(move |actor| {
            actor.subscribers.remove(connection);
            actor.tell_presence();
            Box::pin(actor.release(Controller::Local(connection)))
        }));
    }

    fn checkpoint(&self, connection: Uuid) -> Answer<CheckpointCut> {
        self.ask(move |actor| Box::pin(actor.capture_for(connection)))
    }

    fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.ask(move |actor| {
            Box::pin(async move {
                let lifetime = actor.subscribers.authorization(connection)?;
                actor
                    .focus_view(Controller::Local(connection), lifetime, focused, !returning)
                    .await
            })
        })
    }

    fn resize(&self, connection: Uuid, size: ViewSize, claim: bool) -> Answer<()> {
        self.ask(move |actor| {
            Box::pin(async move {
                let lifetime = actor.subscribers.authorization(connection)?;
                actor
                    .apply_resize(Controller::Local(connection), lifetime, size, claim)
                    .await
            })
        })
    }

    fn read(&self, history: bool) -> Answer<String> {
        self.ask(move |actor| Box::pin(actor.emulator.ask(move |terminal| terminal.text(history))))
    }

    fn write_input(&self, connection: Uuid, bytes: Bytes, _confirm: bool) -> Answer<()> {
        self.write(bytes, None, move |actor, write| {
            Box::pin(actor.take_typing(connection, write))
        })
    }

    fn send_input(&self, bytes: Bytes) -> Answer<()> {
        self.write(bytes, None, |actor, write| {
            actor.take_keys(write);
            done()
        })
    }

    fn message(&self, text: String, delivery: Uuid) -> Answer<()> {
        self.send_message(text.into(), delivery, None)
    }

    fn paste(&self, text: String, pictures: Vec<SentFile>, files: Vec<PathBuf>) -> Answer<()> {
        let terminal = self.clone();
        Box::pin(async move {
            let there = super::all_there(files.clone()).await;
            there.map_err(Error::before_send)?;
            terminal.paste_here(pictures, files, text).await
        })
    }

    fn end(&self, closing: bool) -> Answer<()> {
        if closing {
            Box::pin(self.close())
        } else {
            self.ask(|actor| Box::pin(ready(actor.interrupt())))
        }
    }
}

fn done() -> BoxFuture<'static, ()> {
    Box::pin(ready(()))
}

struct LocalActor {
    id: Uuid,
    incarnation: Uuid,
    pty: KodosiPty,
    reader: PtyReader,
    emulator: SessionTerminalHandle,
    steps: mpsc::Receiver<Step>,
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
    /// Why the session ends after this turn.
    ends: Option<Text>,
    ended: Option<Done>,
    record: watch::Sender<TerminalMetadata>,
    published: watch::Receiver<TerminalMetadata>,
    prompt: watch::Sender<bool>,
    unheard: bool,
    clear_line: &'static str,
    shell: String,
    start: Option<StartLine>,
    typed_line: Option<TypedLine>,
    output_at: Option<tokio::time::Instant>,
    viewers: crate::canvas::Viewers,
    observed_directory: Option<PathBuf>,
    title: Option<String>,
    status: ProgramStatusRecords,
    status_program: Option<u32>,
    contexts: Contexts,
    canvas: CanvasHandle,
    canvas_state: watch::Receiver<Canvas>,
    canvas_due: bool,
    screen_state: watch::Receiver<ScreenState>,
    chat: ChatHandle,
    chat_linked: watch::Receiver<Option<ChatAgent>>,
    runs: Option<AgentRuns>,
    host_look: watch::Receiver<TerminalLook>,
    files: PathBuf,
    saving: JoinSet<()>,
    rested: bool,
    next_program_check: tokio::time::Instant,
    next_refresh: tokio::time::Instant,
}

impl LocalActor {
    fn busy(&self) -> bool {
        self.start.is_some() || !self.queue.is_empty() || self.subscribers.behind()
    }

    async fn maintain(&mut self) {
        self.subscribers.prune();
        self.tell_presence();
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
        self.tell_status();
        self.tell_context();
        self.tell_canvas();
        self.tell_screen();
        self.tell_chat();
        self.tell_title();
        self.publish();
        for controller in self.views.gone() {
            self.release(controller).await;
        }
        self.drop_cancelled_input();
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
                TerminalEffect::Title(mut title) => {
                    title.truncate(title.floor_char_boundary(TERMINAL_TITLE_MAX_BYTES));
                    self.title = (!title.trim().is_empty()).then_some(title);
                }
                TerminalEffect::Bell => {
                    self.say(Said::Bell);
                }
                TerminalEffect::ProgramStatus(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.check_status_owner(writer);
                    self.status.apply(report);
                    self.status_program = writer;
                    self.tell_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Progress(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.check_status_owner(writer);
                    self.status.apply_progress(report);
                    self.status_program = writer;
                    self.tell_status();
                    self.forget_stop_when_working();
                }
                TerminalEffect::Reset => {
                    self.line = None;
                    self.status.reset();
                    self.tell_status();
                }
                TerminalEffect::Context(signal) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.contexts.apply(signal, writer);
                    self.tell_context();
                }
                TerminalEffect::DesktopNotification { title, body } => {
                    if !self.reports_wait() {
                        self.say(Said::Notification { title, body });
                    }
                }
            }
        }
        Ok(())
    }

    async fn checkpoint(&mut self) -> Result<Checkpoint> {
        self.emulator
            .ask(|terminal| terminal.checkpoint(true, u64::MAX))
            .await
    }

    async fn capture_for(&mut self, connection: Uuid) -> Result<CheckpointCut> {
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
        let reason = loop {
            if let Some(reason) = self.ends.take() {
                break reason;
            }
            if self.cancellation.is_cancelled() {
                break text!("The session stopped.");
            }
            let input = self.pending_input();
            let kept_up = tokio::select! {
                () = self.cancellation.cancelled() => break text!("The session stopped."),
                step = self.steps.recv() => match step {
                    Some(step) => { step(&mut self).await; false }
                    None => break text!("Kodosi stopped."),
                },
                request = self.host.recv(), if host_open => {
                    match request {
                        Some(request) => self.host_request(request).await,
                        None => host_open = false,
                    }
                    false
                },
                Some(_) = self.saving.join_next(), if !self.saving.is_empty() => false,
                Ok(()) = self.canvas_state.changed() => { self.canvas_due = true; self.publish_view(); false }
                Ok(()) = self.chat_linked.changed() => { self.publish_view(); false }
                Ok(()) = self.host_look.changed() => { self.follow_look().await; false }
                // The host adds to the record too. The mark stays for the next upkeep, which sends it.
                Ok(()) = self.published.changed(), if !self.published.has_changed().unwrap_or(true) => { self.published.mark_changed(); false }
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
                () = tokio::time::sleep_until(upkeep) => { self.maintain().await; true }
            };
            self.ring();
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
        self.steps.close();
        self.host.close();
        self.queue.clear();
        while self.steps.try_recv().is_ok() {}
        while self.host.try_recv().is_ok() {}
        let completion = self.terminate(&mut buffer).await;
        if let Some(ended) = self.ended.take() {
            ended(completion.clone().map_err(Error::Text));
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
        self.ring();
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
                .send(SessionChange::Here {
                    id: self.id,
                    said: Said::Ended(reason),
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

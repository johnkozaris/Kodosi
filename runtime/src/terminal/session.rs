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
use tokio::time::Instant;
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
    ProgramState, ProgramStatus, Resize, Said, SessionChange, SessionView, Subscription,
    TERMINAL_TITLE_MAX_BYTES, TYPING, Terminal, TerminalFace, TerminalLook, TerminalMetadata,
    TerminalSize, ViewSize, agent_asks, someone_typing,
};
use crate::{
    Error, Result,
    agents::{Agent, QuietHold},
    canvas::{Canvas, CanvasHandle, screen::ScreenState},
    chat::{ChatHandle, SessionChat},
    network::{FileUse, HostFile, HostRequest, PublishedFrame, TerminalControl},
    text::Text,
};

mod host_requests;
mod launch;
mod program;
mod report;
mod screen;
mod size;
mod typing;

pub(crate) use launch::NewSession;

use program::Program;
use report::Record;
use screen::Screen;
use size::Controller;
use typing::{Done, PendingWrite, Typing};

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
const PROGRAM_CHECK: Duration = Duration::from_secs(1);
const BUSY_UPKEEP: Duration = Duration::from_millis(20);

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
            actor.typing.may_resume(guard);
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
        self.ask(|actor| Box::pin(actor.screen.ask(SessionTerminal::primary_history)))
    }

    /// Types this line at the prompt. The settings of its agent stay quiet until that ends.
    pub(crate) fn run(&self, line: String, quiet: Option<QuietHold>) -> Answer<()> {
        self.ask(move |actor| Box::pin(ready(actor.run_line(&line, quiet))))
    }

    /// Types this line as soon as the new shell waits at its prompt.
    pub(crate) fn start(&self, line: String, quiet: Option<QuietHold>) -> Result<()> {
        self.step(|actor| {
            actor.typing.starts_with(line, quiet);
            done()
        })
    }

    pub(crate) fn offer_continue(&self) -> Result<()> {
        self.step(|actor| {
            actor.offer_continue();
            done()
        })
    }

    pub(crate) fn foreground(&self, variable: &'static str) -> Answer<Foreground> {
        self.ask(|actor| Box::pin(ready(Ok(actor.pty.foreground(variable)))))
    }

    /// The settings that stay quiet for the agent in front.
    pub(crate) fn quiet_settings(&self) -> Answer<Option<PathBuf>> {
        self.ask(|actor| Box::pin(ready(Ok(actor.program.quiet_settings()))))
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
                let view = actor.screen.subscribe().await?;
                actor.tell_presence();
                Ok(view)
            })
        })
    }

    fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.ask(move |actor| {
            Box::pin(async move {
                let lifetime = actor.screen.views.authorization(connection)?;
                actor
                    .focus_view(Controller::Local(connection), lifetime, focused, !returning)
                    .await
            })
        })
    }

    fn resize(&self, connection: Uuid, size: ViewSize, claim: bool) -> Answer<()> {
        self.ask(move |actor| {
            Box::pin(async move {
                let lifetime = actor.screen.views.authorization(connection)?;
                actor
                    .apply_resize(Controller::Local(connection), lifetime, size, claim)
                    .await
            })
        })
    }

    fn read(&self, history: bool) -> Answer<String> {
        self.ask(move |actor| Box::pin(actor.screen.ask(move |terminal| terminal.text(history))))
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

/// The task of a session. It takes output, input, sizes and requests one after the other, so that
/// they keep one order. What belongs together lies in its parts, and it connects them.
struct LocalActor {
    id: Uuid,
    pty: KodosiPty,
    reader: PtyReader,
    steps: mpsc::Receiver<Step>,
    host: mpsc::Receiver<HostRequest>,
    ending: Ending,
    screen: Screen,
    controllers: Views<Controller>,
    typing: Typing,
    program: Program,
    record: Record,
    viewers: crate::canvas::Viewers,
    beside: Beside,
    linked: Linked,
    host_look: watch::Receiver<TerminalLook>,
    kept: Kept,
}

/// How the session ends: who stops it, why, and who waits to hear that it is over.
struct Ending {
    cancellation: CancellationToken,
    completed: watch::Sender<Completion>,
    /// Why the session ends after this turn.
    reason: Option<Text>,
    done: Option<Done>,
}

/// What lies beside the terminal: its canvas and the screen of its computer.
struct Beside {
    canvas: CanvasHandle,
    state: watch::Receiver<Canvas>,
    /// The canvas changed since the record told it last.
    due: bool,
    screen: watch::Receiver<ScreenState>,
}

/// The chat of the agent in the session: which agent is linked, and what it ran with last.
struct Linked {
    chat: ChatHandle,
    agent: watch::Receiver<Option<ChatAgent>>,
    runs: Option<AgentRuns>,
}

/// The files that people send into the session: where they lie, and the saving that still runs.
struct Kept {
    folder: PathBuf,
    saving: JoinSet<()>,
}

impl LocalActor {
    /// Whether something waits that no event brings.
    fn busy(&self) -> bool {
        !self.typing.is_empty() || self.screen.views.behind() || self.record.is_unheard()
    }

    async fn maintain(&mut self) {
        self.screen.views.prune();
        self.type_start_line();
        if let Err(error) = self.screen.refresh().await {
            tracing::warn!(id = %self.id, %error, "terminal view refresh failed; it will be tried again");
        }
        if self.program.check_due() {
            self.observe_foreground();
        }
        self.follow_look().await;
        self.report();
        for controller in self.controllers.gone() {
            self.release(controller).await;
        }
        self.typing.drop_cancelled(self.reader.write_in_flight());
    }

    async fn apply_output(&mut self, bytes: Bytes, accepting_input: bool) -> Result<()> {
        let mut writer: Option<Option<u32>> = None;
        for effect in self.screen.show(bytes).await? {
            match effect {
                TerminalEffect::PtyWrite(bytes) => {
                    if accepting_input {
                        self.typing.reply(bytes);
                    }
                }
                TerminalEffect::Cwd(path) => self.set_working_directory(path),
                TerminalEffect::Title(title) => self.program.takes_title(title),
                TerminalEffect::Bell => self.record.say(Said::Bell),
                TerminalEffect::ProgramStatus(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.hear_status(writer, |status| status.apply(report));
                }
                TerminalEffect::Progress(report) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.hear_status(writer, |status| status.apply_progress(report));
                }
                TerminalEffect::Reset => self.hear_reset(),
                TerminalEffect::Context(signal) => {
                    let writer = *writer.get_or_insert_with(|| self.pty.foreground_process_group());
                    self.hear_context(writer, signal);
                }
                TerminalEffect::DesktopNotification { title, body } => {
                    if !self.program.waits_for_a_person(&self.pty) {
                        self.record.say(Said::Notification { title, body });
                    }
                }
            }
        }
        Ok(())
    }

    async fn terminate(&mut self, buffer: &mut [u8]) -> std::result::Result<(), Text> {
        let mut readable = true;
        for (stage, grace) in [
            (ShutdownStage::Hangup, Duration::from_millis(500)),
            (ShutdownStage::Terminate, Duration::from_secs(2)),
            (ShutdownStage::Force, Duration::from_secs(2)),
        ] {
            drop(self.pty.request_shutdown(stage));
            let deadline = Instant::now() + grace;
            loop {
                tokio::select! {
                    result = self.pty.wait_within(deadline.saturating_duration_since(Instant::now())) => match result {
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
        let mut upkeep = Instant::now() + BUSY_UPKEEP;
        let mut host_open = true;
        let reason = loop {
            if let Some(reason) = self.ending.reason.take() {
                break reason;
            }
            if self.ending.cancellation.is_cancelled() {
                break text!("The session stopped.");
            }
            let input = self.typing.next(&self.pty, self.reader.write_in_flight());
            let kept_up = tokio::select! {
                () = self.ending.cancellation.cancelled() => break text!("The session stopped."),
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
                Some(_) = self.kept.saving.join_next(), if !self.kept.saving.is_empty() => false,
                () = self.screen.views.stirred() => false,
                Ok(()) = self.beside.state.changed() => { self.beside.due = true; self.publish_view(); false }
                Ok(()) = self.beside.screen.changed() => false,
                Ok(()) = self.linked.agent.changed() => { self.publish_view(); false }
                Ok(()) = self.host_look.changed() => { self.follow_look().await; false }
                () = self.record.changed() => false,
                transfer = self.reader.transfer(&mut buffer, input.as_deref()) => match transfer {
                    Ok(Transfer::Read(0)) => break text!("The session ended."),
                    Ok(Transfer::Read(count)) => {
                        let count = self.reader.read_rest(&mut buffer, count).await;
                        if let Err(error) = self.apply_output(Bytes::copy_from_slice(&buffer[..count]), true).await { break error.text(); }
                        false
                    }
                    Ok(Transfer::Wrote(count)) => { self.typing.wrote(count); false }
                    Err(error) if error.raw_os_error() == Some(5) => break text!("The session ended."),
                    Err(error) => break Text::plain(error.to_string()),
                },
                () = tokio::time::sleep_until(upkeep) => { self.maintain().await; true }
            };
            self.record.ring();
            let now = Instant::now();
            upkeep = if !kept_up {
                upkeep.min(now + BUSY_UPKEEP)
            } else if self.busy() {
                now + BUSY_UPKEEP
            } else {
                self.program.next_check()
            };
        };
        self.ending.cancellation.cancel();
        self.steps.close();
        self.host.close();
        self.typing.clear();
        while self.steps.try_recv().is_ok() {}
        while self.host.try_recv().is_ok() {}
        let completion = self.terminate(&mut buffer).await;
        if let Some(ended) = self.ending.done.take() {
            ended(completion.clone().map_err(Error::Text));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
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
        self.record.ring();
        let reason = completion.as_ref().err().map_or_else(
            || reason.clone(),
            |error| text!("{reason} {error}", reason = &reason, error = error),
        );
        self.screen.close(reason.clone());
        drop(self.screen);
        drop(self.pty);
        self.kept.saving.abort_all();
        self.ending.completed.send_replace(Some(completion));
        self.record.end(reason).await;
    }
}

#[cfg(all(test, unix))]
#[path = "session_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
#[path = "session_windows_tests.rs"]
mod windows_tests;

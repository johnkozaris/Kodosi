//! The task of a session on this computer. It takes output, input, sizes and requests one after the
//! other, so that they keep one order. What belongs together lies in its parts, and it connects them.

use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use futures_util::future::BoxFuture;
use kodosi_pty::{KodosiPty, PtyReader, ShutdownStage, Transfer, WaitOutcome};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    program::Program,
    record::Record,
    screen::Screen,
    size::Controller,
    typing::{Done, Typing},
};
use crate::{
    Error, Result,
    canvas::{Canvas, CanvasHandle, Viewers},
    chat::{AgentRuns, ChatAgent, ChatHandle, Press},
    network::HostRequest,
    shared_screen::ScreenState,
    terminal::{
        Said, TerminalLook, emulator::TerminalEffect, subscribers::MAX_RAW_BYTES, views::Views,
    },
    text::Text,
};

const READ_BYTES: usize = MAX_RAW_BYTES;
const BUSY_UPKEEP: Duration = Duration::from_millis(20);

pub(super) type Completion = Option<std::result::Result<(), Text>>;

/// What the task of a session does with its own state.
pub(super) type Step = Box<dyn for<'a> FnOnce(&'a mut Task) -> BoxFuture<'a, ()> + Send>;

pub(super) struct Task {
    pub(super) id: Uuid,
    pub(super) pty: KodosiPty,
    pub(super) reader: PtyReader,
    pub(super) steps: mpsc::Receiver<Step>,
    pub(super) host: mpsc::Receiver<HostRequest>,
    pub(super) ending: Ending,
    pub(super) screen: Screen,
    pub(super) controllers: Views<Controller>,
    pub(super) typing: Typing,
    pub(super) program: Program,
    pub(super) record: Record,
    pub(super) viewers: Viewers,
    pub(super) beside: Beside,
    pub(super) linked: Linked,
    pub(super) host_look: watch::Receiver<TerminalLook>,
    pub(super) kept: Kept,
}

/// How the session ends: who stops it, why, and who waits to hear that it is over.
pub(super) struct Ending {
    pub(super) cancellation: CancellationToken,
    pub(super) completed: watch::Sender<Completion>,
    /// Why the session ends after this turn.
    pub(super) reason: Option<Text>,
    pub(super) done: Option<Done>,
}

/// What lies beside the terminal: its canvas, the window that its agent uses and the screen of its
/// computer.
pub(super) struct Beside {
    pub(super) canvas: CanvasHandle,
    pub(super) state: watch::Receiver<Canvas>,
    /// The canvas changed since the record told it last.
    pub(super) due: bool,
    pub(super) window: watch::Receiver<Option<u64>>,
    pub(super) screen: watch::Receiver<ScreenState>,
}

/// The chat of the agent in the session: which agent is linked, and what it ran with last.
pub(super) struct Linked {
    pub(super) chat: ChatHandle,
    pub(super) agent: watch::Receiver<Option<ChatAgent>>,
    pub(super) runs: Option<AgentRuns>,
    pub(super) keys: mpsc::Receiver<Press>,
}

/// The files that people send into the session: where they lie, and the saving that still runs.
pub(super) struct Kept {
    pub(super) folder: PathBuf,
    pub(super) saving: JoinSet<()>,
}

impl Task {
    /// Whether something waits that no event brings.
    fn busy(&self) -> bool {
        !self.typing.is_empty() || self.screen.views().behind() || self.record.is_unheard()
    }

    async fn maintain(&mut self) {
        self.type_start_line();
        if let Err(error) = self.screen.refresh().await {
            tracing::warn!(id = %self.id, %error, "terminal view refresh failed; it will be tried again");
        }
        if self.program.check_due() {
            self.observe_foreground();
            self.see_question().await;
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

    pub(super) async fn run(mut self) {
        let mut buffer = vec![0_u8; READ_BYTES];
        let reason = self.live(&mut buffer).await;
        self.end(&mut buffer, reason).await;
    }

    /// Goes on until something ends the session. Gives the reason.
    async fn live(&mut self, buffer: &mut [u8]) -> Text {
        let mut upkeep = Instant::now() + BUSY_UPKEEP;
        let mut host_open = true;
        loop {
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
                    Some(step) => { step(self).await; false }
                    None => break Error::Stopped.text(),
                },
                request = self.host.recv(), if host_open => {
                    match request {
                        Some(request) => self.host_request(request).await,
                        None => host_open = false,
                    }
                    false
                },
                Some(_) = self.kept.saving.join_next(), if !self.kept.saving.is_empty() => false,
                () = self.screen.views().stirred() => false,
                Ok(()) = self.beside.state.changed() => { self.beside.due = true; self.publish_view(); false }
                Ok(()) = self.beside.window.changed() => false,
                Ok(()) = self.beside.screen.changed() => false,
                Ok(()) = self.linked.agent.changed() => { self.publish_view(); false }
                Some(press) = self.linked.keys.recv() => { self.press(press).await; false }
                Ok(()) = self.host_look.changed() => { self.follow_look().await; false }
                () = self.record.changed() => false,
                transfer = self.reader.transfer(buffer, input.as_deref()) => match transfer {
                    Ok(Transfer::Read(0)) => break text!("The session ended."),
                    Ok(Transfer::Read(count)) => {
                        self.program.stirs();
                        let count = self.reader.read_rest(buffer, count).await;
                        if let Err(error) = self.apply_output(Bytes::copy_from_slice(&buffer[..count]), true).await { break error.text(); }
                        false
                    }
                    Ok(Transfer::Wrote(count)) => { self.program.stirs(); self.typing.wrote(count); false }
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
        }
    }

    /// Stops the program and shows what it still says.
    async fn end(mut self, buffer: &mut [u8], reason: Text) {
        self.ending.cancellation.cancel();
        self.steps.close();
        self.host.close();
        self.typing.clear();
        while self.steps.try_recv().is_ok() {}
        while self.host.try_recv().is_ok() {}
        let completion = self.terminate(buffer).await;
        if let Some(ended) = self.ending.done.take() {
            ended(completion.clone().map_err(Error::Text));
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match tokio::time::timeout_at(deadline, self.reader.read(buffer)).await {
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

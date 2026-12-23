//! What is typed into a terminal, in which order and for whom.

use super::*;

/// Hears once what became of input: all of it was written, or why not.
pub(super) type Done = Box<dyn FnOnce(Result<()>) + Send>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Line {
    delivery: Uuid,
    pub(super) connection: Option<Uuid>,
    group: u32,
    agent: Agent,
}

pub(super) struct PendingWrite {
    bytes: Bytes,
    offset: usize,
    recipient: Option<Line>,
    authorization: Option<CancellationToken>,
    pub(super) done: Option<Done>,
    budget: OwnedSemaphorePermit,
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        self.finish(Err(Error::Other(
            "Input delivery was interrupted; do not retry automatically.".to_owned(),
        )));
    }
}

impl PendingWrite {
    pub(super) fn new(
        bytes: Bytes,
        budget: &Arc<Semaphore>,
        authorization: Option<CancellationToken>,
    ) -> Result<Self> {
        Ok(Self {
            budget: reserve(budget, bytes.len(), 0)?,
            bytes,
            offset: 0,
            recipient: None,
            authorization,
            done: None,
        })
    }

    fn is_cancelled(&self) -> bool {
        self.authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    fn finish(&mut self, result: Result<()>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }
}

pub(super) struct StartLine {
    pub(super) line: String,
    pub(super) quiet: Option<QuietHold>,
    pub(super) since: tokio::time::Instant,
    pub(super) early: VecDeque<PendingWrite>,
}

/// An agent that a typed line starts, with settings that stay quiet until it ends.
pub(super) struct QuietAgent {
    pub(super) hold: QuietHold,
    typed_at: tokio::time::Instant,
    shell_waited: bool,
}

impl LocalActor {
    pub(super) fn reports_wait(&self) -> bool {
        self.status_program
            .is_some_and(|program| self.pty.foreground_process_group() == Some(program))
            && self
                .status
                .summary()
                .is_some_and(|status| status.state.waiting(false).is_some())
    }

    pub(super) fn enqueue(
        &mut self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
    ) -> Result<()> {
        self.queue
            .push_back(PendingWrite::new(bytes, &self.input_budget, authorization)?);
        Ok(())
    }

    pub(super) fn drop_cancelled_input(&mut self) {
        let in_flight = self.reader.write_in_flight();
        let mut index = 0;
        self.queue.retain(|write| {
            let keep = (in_flight && index == 0) || !write.is_cancelled();
            index += 1;
            keep
        });
        if let Some(start) = &mut self.start {
            start.early.retain(|write| !write.is_cancelled());
        }
    }

    pub(super) fn type_keys(&mut self, write: PendingWrite) {
        self.line = None;
        self.resume = None;
        self.typed_at = Some(tokio::time::Instant::now());
        self.set_stopped(false);
        match &mut self.start {
            Some(start) => start.early.push_back(write),
            None => self.queue.push_back(write),
        }
    }

    pub(super) fn pending_input(&mut self) -> Option<Bytes> {
        let in_flight = self.reader.write_in_flight();
        while let Some(write) = self.queue.front_mut() {
            if in_flight {
                return Some(write.bytes.slice(write.offset..));
            }
            if write.is_cancelled()
                || write.recipient.is_some_and(|line| {
                    // Finish any partially written paste in the same foreground group.
                    self.pty.foreground_process_group() != Some(line.group)
                        || (write.offset == 0
                            && self.line.is_none_or(|(owner, until)| {
                                owner != line || tokio::time::Instant::now() >= until
                            }))
                })
            {
                self.queue.pop_front();
            } else if write.offset == write.bytes.len() {
                write.finish(Ok(()));
                self.queue.pop_front();
            } else {
                return Some(write.bytes.slice(write.offset..));
            }
        }
        None
    }

    pub(super) fn wrote(&mut self, count: usize) {
        if let Some(write) = self.queue.front_mut() {
            write.offset = (write.offset + count).min(write.bytes.len());
            if write.offset == write.bytes.len() {
                if write.recipient.is_some() && write.bytes.as_ref() == b"\r" {
                    self.line = None;
                }
                write.finish(Ok(()));
                self.queue.pop_front();
            }
        }
    }

    fn typing(&self) -> bool {
        self.typed_at.is_some_and(|at| at.elapsed() < TYPING)
    }

    pub(super) fn type_start_line(&mut self) {
        let Some(start) = &self.start else {
            return;
        };
        let waited = start.since.elapsed();
        let quiet = self
            .output_at
            .is_some_and(|output| output.elapsed() >= PROMPT_QUIET);
        let prompt = self.pty.foreground_is_child()
            && (self.pty.reads_keys()
                || (kodosi_pty::CONSOLE_HOST && quiet)
                || waited >= START_PATIENCE);
        if !prompt && waited < START_LIMIT {
            return;
        }
        let Some(start) = self.start.take() else {
            return;
        };
        let line = format!("{}\r", start.line);
        if !prompt {
            tracing::info!(id = %self.id, "the start line was dropped because the shell runs another program");
        } else if let Err(error) = self.enqueue(Bytes::from(line), None) {
            tracing::warn!(id = %self.id, %error, "the start line was not typed");
        } else {
            self.stay_quiet(start.quiet);
            self.next_program_check = tokio::time::Instant::now() + PROGRAM_STARTS;
        }
        self.queue.extend(start.early);
    }

    /// The agent of the line that was typed now has quiet settings, if it holds some.
    fn stay_quiet(&mut self, hold: Option<QuietHold>) {
        // An agent that ended since the last check lets go of its own settings, not of these.
        self.see_program(self.pty.foreground_process_group());
        if let Some(hold) = hold {
            self.quiet = Some(QuietAgent {
                hold,
                typed_at: tokio::time::Instant::now(),
                shell_waited: false,
            });
        }
    }

    /// Lets the settings go when the shell waited twice since the line had time to start its agent.
    pub(super) fn end_quiet(&mut self, shell_waits: bool) {
        self.quiet.take_if(|agent| {
            let waited = std::mem::replace(&mut agent.shell_waited, shell_waits);
            shell_waits && waited && agent.typed_at.elapsed() >= LINE_STARTS_WITHIN
        });
    }

    /// What a person types in a view, which also brings its size.
    pub(super) async fn take_typing(&mut self, connection: Uuid, mut write: PendingWrite) {
        let lifetime = match self.subscribers.authorization(connection) {
            Ok(lifetime) => lifetime,
            Err(error) => return write.finish(Err(error)),
        };
        self.acted(Controller::Local(connection), lifetime.clone())
            .await;
        write.authorization = Some(lifetime);
        self.type_keys(write);
    }

    /// The keys of a command, which wait for nobody and disturb nobody who types.
    pub(super) fn take_keys(&mut self, write: PendingWrite) {
        let allowed = if self.typing() {
            Err(Error::Text(someone_typing()))
        } else {
            self.line = None;
            self.goes_on();
            Ok(())
        };
        self.queue_if(allowed, write);
    }

    pub(super) async fn take_message(
        &mut self,
        mut write: PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
    ) {
        let allowed = self
            .prepare_message(&mut write, delivery, connection, expected, false)
            .await;
        if allowed.is_ok() {
            self.goes_on();
        }
        self.queue_if(allowed, write);
    }

    /// The line that lets a restored agent continue.
    pub(super) async fn take_resume(&mut self, mut write: PendingWrite, delivery: Uuid) {
        let rests = self
            .status
            .summary()
            .is_some_and(|status| matches!(status.state, ProgramState::Idle | ProgramState::Done));
        let allowed = if write.is_cancelled() || !rests {
            Err(Error::Stale)
        } else {
            self.prepare_message(&mut write, delivery, None, None, true)
                .await
        };
        self.queue_if(allowed, write);
    }

    /// Somebody else gave the session something to do.
    fn goes_on(&mut self) {
        self.set_stopped(false);
        self.resume = None;
    }

    fn queue_if(&mut self, allowed: Result<()>, mut write: PendingWrite) {
        match allowed {
            Ok(()) => self.queue.push_back(write),
            Err(error) => write.finish(Err(error)),
        }
    }

    pub(super) fn run_line(&mut self, line: &str, quiet: Option<QuietHold>) -> Result<()> {
        if !self.at_prompt(self.live_program().as_deref()) {
            return Err(Error::Refused(text!("This session runs a program.")));
        }
        self.enqueue(Bytes::from(format!("{}{line}\r", self.clear_line)), None)?;
        self.resume = None;
        self.stay_quiet(quiet);
        Ok(())
    }

    async fn prepare_message(
        &mut self,
        write: &mut PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
        resume: bool,
    ) -> Result<()> {
        let (group, agent) = self.takes_message(expected)?;
        let line = Line {
            delivery,
            connection,
            group,
            agent,
        };
        let entering = write.bytes.as_ref() == b"\r";
        let now = tokio::time::Instant::now();
        // A lost acknowledgement must not reserve the terminal indefinitely.
        let current = self
            .line
            .filter(|(owner, until)| now < *until && owner.group == group && owner.agent == agent);
        if entering {
            if current.is_none_or(|(owner, _)| owner != line) {
                return Err(Error::EnterHeld);
            }
        } else {
            if current.is_some() {
                return Err(Error::Busy);
            }
            if !resume && !write.bytes.starts_with(b"/") {
                self.encode_message(write).await?;
            }
            self.line = Some((line, now + crate::network::CONTROL_TIMEOUT));
        }
        write.recipient = Some(line);
        Ok(())
    }

    async fn encode_message(&mut self, write: &mut PendingWrite) -> Result<()> {
        let text = std::str::from_utf8(&write.bytes)
            .map_err(|_| Error::Invalid("A message must be text.".to_owned()))?
            .to_owned();
        let bytes = self
            .emulator
            .ask(move |terminal| terminal.paste(&text))
            .await?;
        if bytes.len() > write.bytes.len() {
            write
                .budget
                .merge(reserve(&self.input_budget, bytes.len(), write.bytes.len())?);
        }
        write.bytes = bytes.into();
        Ok(())
    }

    fn takes_message(&self, expected: Option<Agent>) -> Result<(u32, Agent)> {
        if self.typing() {
            return Err(Error::Text(someone_typing()));
        }
        let group = self.pty.foreground_process_group().ok_or(Error::Stale)?;
        if self.status_program.is_some_and(|owner| owner != group) {
            return Err(Error::Stale);
        }
        let Some(agent) = self
            .program_in(Some(group))
            .and_then(|program| Agent::named(&program))
        else {
            return Err(Error::Invalid(NO_AGENT.to_owned()));
        };
        if expected.is_some_and(|expected| expected != agent) {
            return Err(Error::Stale);
        }
        match self.status_program.and_then(|_| self.status.summary()) {
            Some(status) if status.state == ProgramState::Blocked => Err(Error::Text(agent_asks())),
            // Only a prompt bound to the same foreground agent can go to a CLI without status reports.
            None if expected.is_none() => Err(Error::Invalid(NO_AGENT.to_owned())),
            _ => Ok((group, agent)),
        }
    }

    pub(super) fn interrupt(&mut self) -> Result<()> {
        self.line = None;
        self.resume = None;
        self.pty
            .request_shutdown(ShutdownStage::Interrupt)
            .map_err(Error::from)
    }

    pub(super) async fn paste(
        &mut self,
        authorization: Option<CancellationToken>,
        paths: Vec<PathBuf>,
        text: String,
        done: Done,
    ) {
        let mut paste =
            crate::terminal::paste_text(&self.shell, paths.iter().map(PathBuf::as_path));
        if !paste.is_empty() && !text.is_empty() {
            paste.push(' ');
        }
        paste.push_str(&text);
        let gone = authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        let write = if gone {
            Err(Error::Stale)
        } else {
            let pasted = self.emulator.ask(move |terminal| terminal.paste(&paste));
            pasted.await.and_then(|bytes| {
                PendingWrite::new(Bytes::from(bytes), &self.input_budget, authorization)
            })
        };
        match write {
            Ok(mut write) => {
                write.done = Some(done);
                self.type_keys(write);
            }
            // Only a refusal proves that no input reached the terminal.
            Err(error) => done(Err(Error::Refused(error.text()))),
        }
    }
}

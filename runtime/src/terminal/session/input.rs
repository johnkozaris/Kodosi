//! What is typed into a terminal, in which order and for whom.

use super::*;

pub(super) enum InputCompletion {
    Local(Reply<()>),
    Remote(oneshot::Sender<std::result::Result<serde_json::Value, Text>>),
}

impl InputCompletion {
    fn send(self, result: Result<()>) {
        match self {
            Self::Local(reply) => drop(reply.send(result)),
            Self::Remote(reply) => drop(
                reply.send(
                    result
                        .map(|()| serde_json::json!({"accepted": true}))
                        .map_err(|error| error.text()),
                ),
            ),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Line {
    delivery: Uuid,
    pub(super) connection: Option<Uuid>,
    group: u32,
    agent: crate::agents::Agent,
}

pub(super) struct PendingWrite {
    bytes: Bytes,
    offset: usize,
    recipient: Option<Line>,
    authorization: Option<CancellationToken>,
    pub(super) completion: Option<InputCompletion>,
    budget: OwnedSemaphorePermit,
}

impl Drop for PendingWrite {
    fn drop(&mut self) {
        if let Some(completion) = self.completion.take() {
            completion.send(Err(Error::Other(
                "Input delivery was interrupted; do not retry automatically.".to_owned(),
            )));
        }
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
            completion: None,
        })
    }

    fn is_cancelled(&self) -> bool {
        self.authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    fn complete(&mut self) {
        if let Some(completion) = self.completion.take() {
            completion.send(Ok(()));
        }
    }
}

pub(super) struct StartLine {
    pub(super) line: String,
    pub(super) since: tokio::time::Instant,
    pub(super) early: VecDeque<PendingWrite>,
}

pub(super) struct TypedLine {
    pub(super) at: tokio::time::Instant,
    pub(super) shell_waited: bool,
}

impl TypedLine {
    pub(super) fn now() -> Self {
        Self {
            at: tokio::time::Instant::now(),
            shell_waited: false,
        }
    }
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
                write.complete();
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
                write.complete();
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
        let Some(StartLine { line, early, .. }) = self.start.take() else {
            return;
        };
        if !prompt {
            tracing::info!(id = %self.id, "the start line was dropped because the shell runs another program");
            self.line_ended();
        } else if let Err(error) = self.enqueue(Bytes::from(format!("{line}\r")), None) {
            tracing::warn!(id = %self.id, %error, "the start line was not typed");
            self.line_ended();
        } else {
            self.typed_line = Some(TypedLine::now());
            self.next_program_check = tokio::time::Instant::now() + PROGRAM_STARTS;
        }
        self.queue.extend(early);
    }

    fn line_ended(&mut self) {
        if self
            .changes
            .try_send(SessionChange::LineEnded { id: self.id })
            .is_err()
        {
            self.typed_line = Some(TypedLine::now());
        }
    }

    pub(super) async fn accept_input(
        &mut self,
        connection: Uuid,
        mut write: PendingWrite,
    ) -> Option<Text> {
        let Ok(authorization) = self.subscribers.authorization(connection) else {
            if let Some(completion) = write.completion.take() {
                completion.send(Err(Error::Stale));
            }
            return None;
        };
        let taken = self
            .acted(Controller::Local(connection), authorization.clone())
            .await;
        write.authorization = Some(authorization);
        self.type_keys(write);
        taken.err().map(|error| {
            tracing::warn!(id = %self.id, %error, "typing did not bring the view's size");
            size_not_applied()
        })
    }

    async fn prepare_message(
        &mut self,
        write: &mut PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<crate::agents::Agent>,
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

    async fn encode_message(&self, write: &mut PendingWrite) -> Result<()> {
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

    pub(super) async fn accept_command_input(&mut self, mut write: PendingWrite, kind: InputKind) {
        let allowed = match kind {
            InputKind::Message {
                delivery,
                connection,
                expected,
            } => {
                self.prepare_message(&mut write, delivery, connection, expected, false)
                    .await
            }
            InputKind::Resume(delivery) => {
                if write.is_cancelled()
                    || !self.status.summary().is_some_and(|status| {
                        matches!(status.state, ProgramState::Idle | ProgramState::Done)
                    })
                {
                    Err(Error::Stale)
                } else {
                    self.prepare_message(&mut write, delivery, None, None, true)
                        .await
                }
            }
            InputKind::Keys if self.typing() => Err(Error::Text(someone_typing())),
            InputKind::Keys => {
                self.line = None;
                Ok(())
            }
        };
        if let Err(error) = allowed {
            if let Some(completion) = write.completion.take() {
                completion.send(Err(error));
            }
            return;
        }
        if !matches!(kind, InputKind::Resume(_)) {
            self.set_stopped(false);
            self.resume = None;
        }
        self.queue.push_back(write);
    }

    fn takes_message(
        &self,
        expected: Option<crate::agents::Agent>,
    ) -> Result<(u32, crate::agents::Agent)> {
        if self.typing() {
            return Err(Error::Text(someone_typing()));
        }
        let group = self.pty.foreground_process_group().ok_or(Error::Stale)?;
        if self.status_program.is_some_and(|owner| owner != group) {
            return Err(Error::Stale);
        }
        let Some(agent) = self
            .program_in(Some(group))
            .and_then(|program| crate::agents::Agent::named(&program))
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
        completion: InputCompletion,
    ) {
        let mut paste =
            crate::terminal::paste_text(&self.shell, paths.iter().map(PathBuf::as_path));
        if !paste.is_empty() && !text.is_empty() {
            paste.push(' ');
        }
        paste.push_str(&text);
        let write = if authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            Err(Error::Stale)
        } else {
            self.emulator
                .ask(move |terminal| terminal.paste(&paste))
                .await
                .and_then(|bytes| {
                    PendingWrite::new(Bytes::from(bytes), &self.input_budget, authorization)
                })
        };
        match write {
            Ok(mut write) => {
                write.completion = Some(completion);
                self.type_keys(write);
            }
            // Only a failure before enqueue proves that no input reached the terminal.
            Err(error) => match completion {
                InputCompletion::Remote(reply) => {
                    drop(reply.send(Ok(serde_json::json!({"refused": error.text()}))));
                }
                InputCompletion::Local(reply) => {
                    drop(reply.send(Err(Error::Refused(error.text()))))
                }
            },
        }
    }

    pub(super) fn remote_write(
        &self,
        bytes: Bytes,
        authorization: CancellationToken,
        reply: oneshot::Sender<std::result::Result<serde_json::Value, Text>>,
    ) -> Option<PendingWrite> {
        match PendingWrite::new(bytes, &self.input_budget, Some(authorization)) {
            Ok(mut write) => {
                write.completion = Some(InputCompletion::Remote(reply));
                Some(write)
            }
            Err(error) => {
                drop(reply.send(Err(error.text())));
                None
            }
        }
    }
}

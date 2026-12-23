//! What is typed into a terminal, in which order and for whom.

use tokio_util::sync::DropGuard;

use super::*;

/// Hears once what became of input: all of it was written, or why not.
pub(super) type Done = Box<dyn FnOnce(Result<()>) + Send>;

/// A message that lies in the composer of an agent. Only its sender gives it its Enter.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Line {
    delivery: Uuid,
    connection: Option<Uuid>,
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

    /// Whether its writer left before it began. What began goes in whole.
    fn is_cancelled(&self) -> bool {
        self.offset == 0
            && self
                .authorization
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    }

    fn finish(&mut self, result: Result<()>) {
        if let Some(done) = self.done.take() {
            done(result);
        }
    }

    /// Makes a paste of the text, so that its line breaks do not count as Enter.
    async fn encode(&mut self, budget: &Arc<Semaphore>, screen: &Screen) -> Result<()> {
        let text = std::str::from_utf8(&self.bytes)
            .map_err(|_| Error::Invalid("A message must be text.".to_owned()))?
            .to_owned();
        let bytes = screen.ask(move |terminal| terminal.paste(&text)).await?;
        if bytes.len() > self.bytes.len() {
            let held = self.bytes.len();
            self.budget.merge(reserve(budget, bytes.len(), held)?);
        }
        self.bytes = bytes.into();
        Ok(())
    }
}

/// The first line of a new shell, and what a person typed before the shell was ready for it.
struct StartLine {
    line: String,
    quiet: Option<QuietHold>,
    since: Instant,
    early: VecDeque<PendingWrite>,
}

pub(super) struct Typing {
    id: Uuid,
    shell: String,
    clear_line: &'static str,
    budget: Arc<Semaphore>,
    start: Option<StartLine>,
    queue: VecDeque<PendingWrite>,
    /// When a person typed last.
    typed_at: Option<Instant>,
    /// The message that waits for its Enter, and how long nobody else gets the terminal for it.
    line: Option<(Line, Instant)>,
    /// Holds the leave to tell a restored agent to go on.
    resume: Option<DropGuard>,
}

impl Typing {
    pub(super) fn new(id: Uuid, shell: &Path, budget: Arc<Semaphore>) -> Self {
        Self {
            id,
            shell: crate::agents::shell_name(shell),
            clear_line: clear_line_keys(shell),
            budget,
            start: None,
            queue: VecDeque::new(),
            typed_at: None,
            line: None,
            resume: None,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.start.is_none() && self.queue.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.start = None;
        self.queue.clear();
    }

    pub(super) fn starts_with(&mut self, line: String, quiet: Option<QuietHold>) {
        self.start = Some(StartLine {
            line,
            quiet,
            since: Instant::now(),
            early: VecDeque::new(),
        });
    }

    /// A restored agent may go on by itself, unless a person was faster.
    pub(super) fn may_resume(&mut self, leave: DropGuard) {
        if self.typed_at.is_none() {
            self.resume = Some(leave);
        }
    }

    /// Something else happens in the terminal now, so the message before it gets no Enter and a
    /// restored agent is not told to go on.
    pub(super) fn change_hands(&mut self) {
        self.line = None;
        self.resume = None;
    }

    /// The program cleared its screen, and the message in its composer with it.
    pub(super) fn forget_message(&mut self) {
        self.line = None;
    }

    pub(super) fn forget_sender(&mut self, connection: Uuid) {
        self.line
            .take_if(|(line, _)| line.connection == Some(connection));
    }

    /// Input from somebody who waits for what becomes of it. Without room for it, they hear so now.
    pub(super) fn awaited(
        &self,
        bytes: Bytes,
        authorization: CancellationToken,
        done: Done,
    ) -> Option<PendingWrite> {
        match PendingWrite::new(bytes, &self.budget, Some(authorization)) {
            Ok(mut write) => {
                write.done = Some(done);
                Some(write)
            }
            Err(error) => {
                done(Err(error));
                None
            }
        }
    }

    pub(super) fn add(
        &mut self,
        bytes: Bytes,
        authorization: Option<CancellationToken>,
    ) -> Result<()> {
        self.queue
            .push_back(PendingWrite::new(bytes, &self.budget, authorization)?);
        Ok(())
    }

    /// What the terminal itself answers its program.
    pub(super) fn reply(&mut self, bytes: Vec<u8>) {
        if let Err(error) = self.add(Bytes::from(bytes), None) {
            tracing::warn!(id = %self.id, %error, "terminal reply dropped because the input queue is full");
        }
    }

    fn add_if(&mut self, allowed: Result<()>, mut write: PendingWrite) {
        match allowed {
            Ok(()) => self.queue.push_back(write),
            Err(error) => write.finish(Err(error)),
        }
    }

    fn add_keys(&mut self, write: PendingWrite) {
        self.change_hands();
        self.typed_at = Some(Instant::now());
        match &mut self.start {
            Some(start) => start.early.push_back(write),
            None => self.queue.push_back(write),
        }
    }

    pub(super) fn drop_cancelled(&mut self, in_flight: bool) {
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

    /// What the program gets next. A message goes only to the agent that it is for.
    pub(super) fn next(&mut self, pty: &KodosiPty, in_flight: bool) -> Option<Bytes> {
        while let Some(write) = self.queue.front_mut() {
            if in_flight {
                return Some(write.bytes.slice(write.offset..));
            }
            if write.is_cancelled()
                || write.recipient.is_some_and(|line| {
                    // Finish any partially written paste in the same foreground group.
                    pty.foreground_process_group() != Some(line.group)
                        || (write.offset == 0
                            && self.line.is_none_or(|(owner, until)| {
                                owner != line || Instant::now() >= until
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

    /// Nothing comes between the keys of a person.
    fn nobody_types(&self) -> Result<()> {
        match self.typed_at {
            Some(at) if at.elapsed() < TYPING => Err(Error::Text(someone_typing())),
            _ => Ok(()),
        }
    }

    /// Binds a message, or the Enter that follows it, to the agent in front.
    async fn address(
        &mut self,
        write: &mut PendingWrite,
        line: Line,
        screen: &Screen,
        resumes: bool,
    ) -> Result<()> {
        let now = Instant::now();
        // A lost acknowledgement must not reserve the terminal indefinitely.
        let current = self.line.filter(|(owner, until)| {
            now < *until && owner.group == line.group && owner.agent == line.agent
        });
        if write.bytes.as_ref() == b"\r" {
            if current.is_none_or(|(owner, _)| owner != line) {
                return Err(Error::EnterHeld);
            }
        } else {
            if current.is_some() {
                return Err(Error::Busy);
            }
            if !resumes && !write.bytes.starts_with(b"/") {
                write.encode(&self.budget, screen).await?;
            }
            self.line = Some((line, now + crate::network::CONTROL_TIMEOUT));
        }
        write.recipient = Some(line);
        if !resumes {
            self.resume = None;
        }
        Ok(())
    }
}

impl LocalActor {
    pub(super) fn type_start_line(&mut self) {
        let Some(start) = &self.typing.start else {
            return;
        };
        let waited = start.since.elapsed();
        let prompt = self.pty.foreground_is_child()
            && (self.pty.reads_keys()
                || (kodosi_pty::CONSOLE_HOST && self.screen.is_quiet())
                || waited >= START_PATIENCE);
        if !prompt && waited < START_LIMIT {
            return;
        }
        let Some(start) = self.typing.start.take() else {
            return;
        };
        let line = format!("{}\r", start.line);
        if !prompt {
            tracing::info!(id = %self.id, "the start line was dropped because the shell runs another program");
        } else if let Err(error) = self.typing.add(Bytes::from(line), None) {
            tracing::warn!(id = %self.id, %error, "the start line was not typed");
        } else {
            self.expect_agent(start.quiet);
            self.next_program_check = Instant::now() + PROGRAM_STARTS;
        }
        self.typing.queue.extend(start.early);
    }

    pub(super) fn type_keys(&mut self, write: PendingWrite) {
        self.typing.add_keys(write);
        self.record.set_stopped(false);
    }

    /// What a person types in a view, which also brings its size.
    pub(super) async fn take_typing(&mut self, connection: Uuid, mut write: PendingWrite) {
        let lifetime = match self.screen.views.authorization(connection) {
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
        let allowed = self.typing.nobody_types();
        if allowed.is_ok() {
            self.typing.change_hands();
            self.record.set_stopped(false);
        }
        self.typing.add_if(allowed, write);
    }

    pub(super) async fn take_message(
        &mut self,
        mut write: PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
    ) {
        let allowed = self
            .address_message(&mut write, delivery, connection, expected, false)
            .await;
        if allowed.is_ok() {
            self.record.set_stopped(false);
        }
        self.typing.add_if(allowed, write);
    }

    /// The line that lets a restored agent continue.
    pub(super) async fn take_resume(&mut self, mut write: PendingWrite, delivery: Uuid) {
        let allowed = if write.is_cancelled() || !self.program.rests() {
            Err(Error::Stale)
        } else {
            self.address_message(&mut write, delivery, None, None, true)
                .await
        };
        self.typing.add_if(allowed, write);
    }

    async fn address_message(
        &mut self,
        write: &mut PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
        resumes: bool,
    ) -> Result<()> {
        self.typing.nobody_types()?;
        let (group, agent) = self.program.takes_message(&self.pty, expected)?;
        let line = Line {
            delivery,
            connection,
            group,
            agent,
        };
        self.typing
            .address(write, line, &self.screen, resumes)
            .await
    }

    pub(super) fn run_line(&mut self, line: &str, quiet: Option<QuietHold>) -> Result<()> {
        if !self.at_prompt(self.live_program().as_deref()) {
            return Err(Error::Refused(text!("This session runs a program.")));
        }
        let line = format!("{}{line}\r", self.typing.clear_line);
        self.typing.add(Bytes::from(line), None)?;
        self.typing.change_hands();
        self.expect_agent(quiet);
        Ok(())
    }

    pub(super) fn interrupt(&mut self) -> Result<()> {
        self.typing.change_hands();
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
        let paths = paths.iter().map(PathBuf::as_path);
        let mut paste = crate::terminal::paste_text(&self.typing.shell, paths);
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
            let pasted = self.screen.ask(move |terminal| terminal.paste(&paste));
            pasted.await.and_then(|bytes| {
                PendingWrite::new(Bytes::from(bytes), &self.typing.budget, authorization)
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

fn clear_line_keys(shell: &Path) -> &'static str {
    let stem = shell
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if ["pwsh", "powershell", "cmd"]
        .iter()
        .any(|windows| windows.eq_ignore_ascii_case(stem))
    {
        "\x03"
    } else {
        "\x05\x15"
    }
}

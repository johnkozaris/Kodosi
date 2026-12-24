//! What runs in front in a terminal, and what it says about itself.

use super::*;

/// An agent that a typed line starts, with settings that stay quiet until it ends.
struct QuietAgent {
    hold: QuietHold,
    typed_at: Instant,
    shell_waited: bool,
}

pub(super) struct Program {
    status: ProgramStatusRecords,
    /// The process group that the status comes from.
    reporter: Option<u32>,
    /// The agent rested after its last stop, so it works on something new from then on.
    rested: bool,
    contexts: Contexts,
    title: Option<String>,
    /// The folder that the system named last. It counts only when it changes, because the shell
    /// may name another one.
    folder: Option<PathBuf>,
    quiet: Option<QuietAgent>,
    /// When the session looks at the program in front again.
    next_check: Instant,
}

impl Program {
    pub(super) fn new() -> Self {
        Self {
            status: ProgramStatusRecords::default(),
            reporter: None,
            rested: false,
            contexts: Contexts::default(),
            title: None,
            folder: None,
            quiet: None,
            next_check: Instant::now() + PROGRAM_CHECK,
        }
    }

    /// Whether it is time to look at the program in front. The next look is a moment later.
    pub(super) fn check_due(&mut self) -> bool {
        let due = Instant::now() >= self.next_check;
        if due {
            self.next_check = Instant::now() + PROGRAM_CHECK;
        }
        due
    }

    pub(super) fn next_check(&self) -> Instant {
        self.next_check
    }

    /// An agent was started just now, so the next look comes soon.
    pub(super) fn check_soon(&mut self) {
        self.next_check = Instant::now() + PROGRAM_STARTS;
    }

    fn status(&self) -> Option<ProgramStatus> {
        self.status.summary()
    }

    fn state(&self) -> Option<ProgramState> {
        self.status().map(|status| status.state)
    }

    pub(super) fn title(&self) -> Option<&String> {
        self.title.as_ref()
    }

    pub(super) fn takes_title(&mut self, mut title: String) {
        title.truncate(title.floor_char_boundary(TERMINAL_TITLE_MAX_BYTES));
        self.title = (!title.trim().is_empty()).then_some(title);
    }

    pub(super) fn rests(&self) -> bool {
        matches!(self.state(), Some(ProgramState::Idle | ProgramState::Done))
    }

    pub(super) fn signs_in(&self) -> bool {
        self.status()
            .is_some_and(|status| status.kind == Some(BlockedKind::Auth))
    }

    /// Whether the program in front already says that it waits for a person.
    pub(super) fn waits_for_a_person(&self, pty: &KodosiPty) -> bool {
        self.reporter
            .is_some_and(|reporter| pty.foreground_process_group() == Some(reporter))
            && self
                .state()
                .is_some_and(|state| state.waiting(false).is_some())
    }

    pub(super) fn quiet_settings(&self) -> Option<PathBuf> {
        self.quiet.as_ref().map(|quiet| quiet.hold.settings.clone())
    }

    /// Lets the settings go when the shell waited twice since the line had time to start its agent.
    fn end_quiet(&mut self, shell_waits: bool) {
        self.quiet.take_if(|agent| {
            let waited = std::mem::replace(&mut agent.shell_waited, shell_waits);
            shell_waits && waited && agent.typed_at.elapsed() >= LINE_STARTS_WITHIN
        });
    }

    /// The name of the program in this process group. An agent's own word counts first.
    fn named(&self, pty: &KodosiPty, group: Option<u32>) -> Option<String> {
        self.status
            .live_program()
            .filter(|_| group.is_some() && self.reporter == group)
            .map(str::to_owned)
            .or_else(|| pty.foreground_program())
    }

    /// The agent in front and its process group, if it takes a message now.
    pub(super) fn takes_message(
        &self,
        pty: &KodosiPty,
        expected: Option<Agent>,
    ) -> Result<(u32, Agent)> {
        let group = pty.foreground_process_group().ok_or(Error::Stale)?;
        if self.reporter.is_some_and(|reporter| reporter != group) {
            return Err(Error::Stale);
        }
        let Some(agent) = self
            .named(pty, Some(group))
            .and_then(|program| Agent::named(&program))
        else {
            return Err(Error::Invalid(NO_AGENT.to_owned()));
        };
        if expected.is_some_and(|expected| expected != agent) {
            return Err(Error::Stale);
        }
        match self.reporter.and_then(|_| self.state()) {
            Some(ProgramState::Blocked) => Err(Error::Text(agent_asks())),
            // Only a prompt bound to the same foreground agent can go to a CLI without status reports.
            None if expected.is_none() => Err(Error::Invalid(NO_AGENT.to_owned())),
            _ => Ok((group, agent)),
        }
    }

    fn works_again(&mut self) -> bool {
        match self.state() {
            Some(ProgramState::Working) => self.rested,
            Some(ProgramState::Idle | ProgramState::Done | ProgramState::Blocked) => {
                self.rested = true;
                false
            }
            Some(ProgramState::Error) | None => false,
        }
    }
}

impl LocalActor {
    pub(super) fn at_prompt(&self, program: Option<&str>) -> bool {
        program.is_none() && self.pty.foreground_is_child()
    }

    pub(super) fn live_program(&self) -> Option<String> {
        self.program
            .named(&self.pty, self.pty.foreground_process_group())
    }

    pub(super) fn tell_status(&mut self) {
        let status = self.program.status();
        self.record.tell(|record| &mut record.status, status);
    }

    pub(super) fn tell_context(&mut self) {
        let context = self.program.contexts.summary(LocalMachine::get());
        self.record.tell(|record| &mut record.context, context);
    }

    /// Takes over what the program of this process group says about itself.
    pub(super) fn hear_status(
        &mut self,
        group: Option<u32>,
        hear: impl FnOnce(&mut ProgramStatusRecords),
    ) {
        self.check_reporter(group);
        hear(&mut self.program.status);
        self.program.reporter = group;
        self.tell_status();
        if self.program.works_again() {
            self.record.set_stopped(false);
        }
    }

    pub(super) fn hear_context(&mut self, group: Option<u32>, signal: ghostty_vt::ContextSignal) {
        self.program.contexts.apply(signal, group);
        self.tell_context();
    }

    /// The program cleared its screen, and starts to tell about itself from the beginning.
    pub(super) fn hear_reset(&mut self) {
        self.typing.forget_message();
        self.program.status.reset();
        self.tell_status();
    }

    /// Lets go of what a program said that is not in front any more.
    fn check_reporter(&mut self, group: Option<u32>) {
        if self.program.reporter.is_some() && self.program.reporter != group {
            self.program.reporter = None;
            self.program.status.program_exited();
            self.typing.change_hands();
            self.record.set_stopped(false);
        }
    }

    /// Offers to let a stopped agent go on, until it works again or somebody uses the session.
    pub(super) fn offer_continue(&mut self) {
        self.program.rested = false;
        self.record.set_stopped(true);
    }

    /// The line that is typed now starts an agent. Its settings stay quiet, if it holds some.
    pub(super) fn expect_agent(&mut self, quiet: Option<QuietHold>) {
        // An agent that ended since the last check lets go of its own settings, not of these.
        self.see_program(self.pty.foreground_process_group());
        if let Some(hold) = quiet {
            self.program.quiet = Some(QuietAgent {
                hold,
                typed_at: Instant::now(),
                shell_waited: false,
            });
        }
    }

    /// Asks the system for what no event tells: the folder and the program in front.
    pub(super) fn observe_foreground(&mut self) {
        if let Some(path) = self.pty.working_directory()
            && self.program.folder.as_ref() != Some(&path)
        {
            self.program.folder = Some(path.clone());
            self.set_working_directory(path);
        }
        let group = self.pty.foreground_process_group();
        self.check_reporter(group);
        self.see_program(group);
        let waits =
            self.record.is_at_prompt() && (self.pty.reads_keys() || kodosi_pty::CONSOLE_HOST);
        self.program.end_quiet(waits);
        if self.pty.foreground_is_child()
            && let Some(shell) = group
        {
            self.program.contexts.shell_in_front(shell);
        }
    }

    pub(super) fn see_program(&mut self, group: Option<u32>) {
        let program = self.program.named(&self.pty, group);
        let prompt = self.at_prompt(program.as_deref());
        let before = self.record.runs(program);
        if before.as_deref().is_some_and(crate::agents::is_agent_name) {
            self.typing.change_hands();
            self.program.quiet = None;
        }
        self.record.set_prompt(prompt);
    }

    pub(super) fn set_working_directory(&mut self, path: PathBuf) {
        if self.record.moved_to(&path) {
            self.beside.canvas.moved_to(path);
        }
    }
}

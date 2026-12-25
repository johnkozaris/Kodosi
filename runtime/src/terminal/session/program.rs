//! What runs in front in a terminal, and what it says about itself.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use ghostty_vt::ContextSignal;
use kodosi_pty::KodosiPty;
use tokio::{sync::watch, time::Instant};

use crate::{
    Error, Result,
    agents::{Agent, QuietHold},
    chat::ChatAgent,
    terminal::{
        BlockedKind, NO_AGENT, ProgramState, ProgramStatus, TERMINAL_TITLE_MAX_BYTES,
        TerminalContext, agent_asks,
        context::{Contexts, LocalMachine},
        status::ProgramStatusRecords,
    },
};

const LINE_STARTS_WITHIN: Duration = if kodosi_pty::CONSOLE_HOST {
    Duration::from_secs(15)
} else {
    Duration::from_secs(2)
};
const PROGRAM_STARTS: Duration = Duration::from_millis(200);
/// The time between two looks at the program in front: while something is typed or printed, and the
/// longest while nothing is.
const PROGRAM_CHECK: Duration = Duration::from_secs(1);
const RESTING_CHECK: Duration = Duration::from_secs(8);

/// An agent that a typed line starts, with settings that stay quiet until it ends.
struct QuietAgent {
    hold: QuietHold,
    typed_at: Instant,
    shell_waited: bool,
}

pub(super) struct Program {
    status: ProgramStatusRecords,
    chat: watch::Receiver<Option<ChatAgent>>,
    /// The question that the agent in front has on its screen and does not report.
    question: Option<&'static str>,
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
    /// When the session looked at the program in front, and how long it waits until it looks again.
    looked: Instant,
    pause: Duration,
}

impl Program {
    pub(super) fn new(chat: watch::Receiver<Option<ChatAgent>>) -> Self {
        Self {
            status: ProgramStatusRecords::default(),
            chat,
            question: None,
            reporter: None,
            rested: false,
            contexts: Contexts::default(),
            title: None,
            folder: None,
            quiet: None,
            looked: Instant::now(),
            pause: PROGRAM_CHECK,
        }
    }

    /// Whether it is time to look at the program in front. The next look comes later each time,
    /// until something stirs.
    pub(super) fn check_due(&mut self) -> bool {
        let due = Instant::now() >= self.next_check();
        if due {
            self.looked = Instant::now();
            self.pause = (self.pause * 2).min(RESTING_CHECK);
        }
        due
    }

    pub(super) fn next_check(&self) -> Instant {
        self.looked + self.pause
    }

    /// Something was typed or printed, so another program may be in front.
    pub(super) fn stirs(&mut self) {
        self.pause = self.pause.min(PROGRAM_CHECK);
    }

    /// An agent was started just now, so the next look comes soon.
    pub(super) fn check_soon(&mut self) {
        self.looked = Instant::now();
        self.pause = PROGRAM_STARTS;
    }

    /// What the program says about itself. It waits for a person too while its chat or its screen
    /// shows a question that it does not report.
    pub(super) fn status(&self) -> Option<ProgramStatus> {
        let mut status = self.status.summary()?;
        let in_chat = self.chat.borrow().as_ref().is_some_and(|agent| agent.asks);
        if (in_chat || self.question.is_some()) && status.state.is_rest() {
            status.state = ProgramState::Blocked;
            status.kind = Some(BlockedKind::Question);
            status.message = status.message.or(self.question.map(str::to_owned));
        }
        Some(status)
    }

    /// Whether the program says that it rests. Its screen may ask something all the same.
    pub(super) fn says_it_rests(&self) -> bool {
        let status = self.status.summary();
        status.is_some_and(|status| status.state.is_rest())
    }

    pub(super) const fn asks_on_screen(&mut self, question: Option<&'static str>) {
        self.question = question;
    }

    /// Where the program runs: in a container, on another machine, or here.
    pub(super) fn context(&self) -> Option<TerminalContext> {
        self.contexts.summary(LocalMachine::get())
    }

    /// Takes over what the program of this process group says about itself.
    pub(super) fn hear(
        &mut self,
        group: Option<u32>,
        hear: impl FnOnce(&mut ProgramStatusRecords),
    ) {
        hear(&mut self.status);
        self.reporter = group;
    }

    pub(super) fn hear_context(&mut self, group: Option<u32>, signal: ContextSignal) {
        self.contexts.apply(signal, group);
    }

    /// The program cleared its screen, and tells about itself from the beginning.
    pub(super) fn starts_over(&mut self) {
        self.status.reset();
    }

    /// Lets go of what a program said, unless it is the one of this process group. Says whether
    /// there was another one.
    pub(super) fn loses_reporter(&mut self, group: Option<u32>) -> bool {
        let another = self.reporter.is_some() && self.reporter != group;
        if another {
            self.reporter = None;
            self.status.program_exited();
        }
        another
    }

    /// The agent was stopped. What it does next is new work only after it rested.
    pub(super) const fn stopped(&mut self) {
        self.rested = false;
    }

    /// The folder that the system names for the program. Says whether it is another one than
    /// before.
    pub(super) fn moved_to(&mut self, folder: &Path) -> bool {
        let moved = self.folder.as_deref() != Some(folder);
        if moved {
            self.folder = Some(folder.to_owned());
        }
        moved
    }

    /// The shell of this process group is in front, so no program that it started is.
    pub(super) fn shell_in_front(&mut self, shell: u32) {
        self.contexts.shell_in_front(shell);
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
        self.state().is_some_and(ProgramState::is_rest)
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

    /// The line that is typed now starts an agent whose settings stay quiet until it ends.
    pub(super) fn keep_quiet(&mut self, hold: QuietHold) {
        self.quiet = Some(QuietAgent {
            hold,
            typed_at: Instant::now(),
            shell_waited: false,
        });
    }

    /// The agent ended, and its settings are let go.
    pub(super) fn agent_ended(&mut self) {
        self.quiet = None;
    }

    /// Lets the settings go when the shell waited twice since the line had time to start its agent.
    pub(super) fn end_quiet(&mut self, shell_waits: bool) {
        self.quiet.take_if(|agent| {
            let waited = std::mem::replace(&mut agent.shell_waited, shell_waits);
            shell_waits && waited && agent.typed_at.elapsed() >= LINE_STARTS_WITHIN
        });
    }

    /// The name of the program in this process group. An agent's own word counts first.
    pub(super) fn named(&self, pty: &KodosiPty, group: Option<u32>) -> Option<String> {
        self.status
            .live_program()
            .filter(|_| group.is_some() && self.reporter == group)
            .map(str::to_owned)
            .or_else(|| pty.foreground_program())
    }

    /// The agent in front and its process group.
    fn in_front(&self, pty: &KodosiPty, expected: Option<Agent>) -> Result<(u32, Agent)> {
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
        Ok((group, agent))
    }

    /// The agent in front and its process group, if it takes a message now.
    pub(super) fn takes_message(
        &self,
        pty: &KodosiPty,
        expected: Option<Agent>,
    ) -> Result<(u32, Agent)> {
        let there = self.in_front(pty, expected)?;
        match self.reporter.and_then(|_| self.state()) {
            Some(ProgramState::Blocked) => Err(Error::Text(agent_asks())),
            // Only a prompt bound to the same foreground agent can go to a CLI without status reports.
            None if expected.is_none() => Err(Error::Invalid(NO_AGENT.to_owned())),
            _ => Ok(there),
        }
    }

    /// Whether the agent in front is this one and has no question open.
    pub(super) fn takes_escape(&self, pty: &KodosiPty, expected: Option<Agent>) -> bool {
        let kind = self.status().and_then(|status| status.kind);
        self.in_front(pty, expected).is_ok()
            && !matches!(kind, Some(BlockedKind::Permission | BlockedKind::Question))
    }

    /// Whether the agent works on something new, after it rested.
    pub(super) fn works_again(&mut self) -> bool {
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

//! What a terminal tells about itself: its program, title, folder, status and viewers.

use super::*;

pub(super) fn folder_of(repository: Option<PathBuf>) -> Option<String> {
    repository
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|folder| crate::terminal::is_valid_folder(folder))
}

impl LocalActor {
    /// Changes the record. The host hears of it after this turn, the viewers at the next upkeep.
    fn change(&mut self, change: impl FnOnce(&mut TerminalMetadata) -> bool) {
        self.unheard |= self.record.send_if_modified(change);
    }

    fn tell<T: PartialEq>(&mut self, fact: impl FnOnce(&mut TerminalMetadata) -> &mut T, now: T) {
        self.change(|record| {
            let fact = fact(record);
            let new = *fact != now;
            if new {
                *fact = now;
            }
            new
        });
    }

    /// Tells the host that the record has news. A full queue hears it after a later turn.
    pub(super) fn ring(&mut self) {
        if self.unheard {
            self.unheard = self.changes.try_send(self.words(Said::News)).is_err();
        }
    }

    const fn words(&self, said: Said) -> SessionChange {
        SessionChange::Here { id: self.id, said }
    }

    /// Tells the host something after the news that came before it.
    pub(super) fn send(&mut self, said: Said) -> Result<()> {
        self.ring();
        if self.unheard {
            return Err(Error::Busy);
        }
        let words = self.words(said);
        self.changes.try_send(words).map_err(|_| Error::Busy)
    }

    /// Tells the host something that nobody misses when it has no room.
    pub(super) fn say(&mut self, said: Said) {
        drop(self.send(said));
    }

    pub(super) fn connected_users(&self) -> Vec<String> {
        self.viewers
            .users()
            .chain(
                self.viewers
                    .owner()
                    .filter(|_| self.subscribers.has_active()),
            )
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(crate::protocol::TERMINAL_VIEWERS_MOST)
            .collect()
    }

    pub(super) fn tell_presence(&mut self) {
        self.viewers.prune();
        let users = self.connected_users();
        self.tell(|record| &mut record.connected_users, users);
    }

    pub(super) fn forget_stop_when_working(&mut self) {
        match self.status.summary().map(|status| status.state) {
            Some(ProgramState::Working) if self.rested => self.set_stopped(false),
            Some(ProgramState::Idle | ProgramState::Done | ProgramState::Blocked) => {
                self.rested = true;
            }
            _ => {}
        }
    }

    pub(super) fn set_stopped(&mut self, stopped: bool) {
        self.tell(|record| &mut record.stopped, stopped);
    }

    pub(super) async fn follow_look(&mut self) {
        let look = *self.host_look.borrow();
        if look == self.record.borrow().look {
            return;
        }
        match self
            .emulator
            .ask(move |terminal| terminal.change_look(look))
            .await
        {
            Ok(report) => {
                self.tell(|record| &mut record.look, look);
                if let Err(error) = self.enqueue(Bytes::from(report), None) {
                    tracing::warn!(id = %self.id, %error, "the program did not hear the new look");
                }
            }
            Err(error) => {
                tracing::debug!(id = %self.id, %error, "the terminal takes its new look at a later upkeep");
            }
        }
    }

    pub(super) fn face(&self) -> Option<TerminalFace> {
        let face = self.chat_linked.borrow().as_ref()?.face;
        let signs_in = face == TerminalFace::Chat
            && self
                .status
                .summary()
                .is_some_and(|status| status.kind == Some(BlockedKind::Auth));
        Some(if signs_in {
            TerminalFace::Terminal
        } else {
            face
        })
    }

    pub(super) fn tell_chat(&mut self) {
        let face = self.face();
        self.tell(|record| &mut record.face, face);
        let (helpers, runs) = self
            .chat_linked
            .borrow()
            .as_ref()
            .map_or((0, None), |agent| (agent.helpers, agent.runs.clone()));
        self.tell(|record| &mut record.helpers, helpers);
        if self.runs != runs {
            if let Some(runs) = &runs {
                self.change(|record| {
                    let same = record.program.as_deref() == Some(runs.agent.name());
                    if same {
                        let settings = record.settings.get_or_insert_default();
                        **settings = settings.ran(&runs.settings);
                    }
                    same
                });
            }
            self.runs = runs;
        }
    }

    pub(super) fn tell_canvas(&mut self) {
        if std::mem::take(&mut self.canvas_due) {
            let canvas = self.canvas.current().map(Box::new);
            self.tell(|record| &mut record.canvas, canvas);
        }
    }

    /// Sends the record to the viewers when it changed, with the program that is in front now.
    pub(super) fn publish(&mut self) {
        if self.published.has_changed().unwrap_or(false) {
            self.see_program(self.pty.foreground_process_group());
            let record = self.published.borrow_and_update().clone();
            drop(self.output.send(PublishedFrame::Metadata(record)));
        }
    }

    /// Sends a new face or canvas view at once. Everything else waits for the next upkeep.
    pub(super) fn publish_view(&mut self) {
        let view = SessionView::new(self.face(), Some(&self.canvas_state.borrow()));
        if view != self.record.borrow().view() {
            self.tell_canvas();
            self.tell_chat();
            self.publish();
        }
    }

    pub(super) fn tell_screen(&mut self) {
        let available = self.screen_state.borrow().is_available();
        self.tell(|record| &mut record.screen_available, available);
    }

    pub(super) fn tell_title(&mut self) {
        if !titles_look_same(self.title.as_deref(), self.record.borrow().title.as_deref()) {
            let title = self.title.clone();
            self.tell(|record| &mut record.title, title);
        }
    }

    pub(super) fn tell_context(&mut self) {
        let context = self.contexts.summary(LocalMachine::get());
        self.tell(|record| &mut record.context, context);
    }

    pub(super) fn tell_status(&mut self) {
        let status = self.status.summary();
        self.tell(|record| &mut record.status, status);
    }

    pub(super) fn metadata_checkpoint(&self, mut checkpoint: Checkpoint) -> Checkpoint {
        checkpoint.metadata = Some(Box::new(self.record.borrow().clone()));
        checkpoint
    }

    pub(super) fn observe_foreground(&mut self) {
        if let Some(path) = self.pty.working_directory()
            && self.observed_directory.as_ref() != Some(&path)
        {
            self.observed_directory = Some(path.clone());
            self.set_working_directory(path);
        }
        let group = self.pty.foreground_process_group();
        self.check_status_owner(group);
        self.see_program(group);
        let waits = *self.prompt.borrow() && (self.pty.reads_keys() || kodosi_pty::CONSOLE_HOST);
        if let Some(typed) = &mut self.typed_line {
            let ended = waits && typed.shell_waited && typed.at.elapsed() >= LINE_STARTS_WITHIN;
            typed.shell_waited = waits;
            if ended && self.send(Said::LineEnded).is_ok() {
                self.typed_line = None;
            }
        }
        if self.pty.foreground_is_child()
            && let Some(shell) = group
        {
            self.contexts.shell_in_front(shell);
        }
    }

    fn see_program(&mut self, group: Option<u32>) {
        let program = self.program_in(group);
        let prompt = self.at_prompt(program.as_deref());
        let mut before = None;
        self.change(|record| {
            let new = record.program != program;
            if new {
                before = std::mem::replace(&mut record.program, program);
                record.account = None;
                record.settings = None;
                record.pending = None;
            }
            new
        });
        if before.as_deref().is_some_and(crate::agents::is_agent_name) {
            self.resume = None;
        }
        self.unheard |= self
            .prompt
            .send_if_modified(|held| std::mem::replace(held, prompt) != prompt);
    }

    pub(super) fn check_status_owner(&mut self, group: Option<u32>) {
        if self.status_program.is_some() && self.status_program != group {
            self.status_program = None;
            self.line = None;
            self.status.program_exited();
            self.resume = None;
            self.set_stopped(false);
        }
    }

    pub(super) fn live_program(&self) -> Option<String> {
        self.program_in(self.pty.foreground_process_group())
    }

    pub(super) fn program_in(&self, group: Option<u32>) -> Option<String> {
        self.status
            .live_program()
            .filter(|_| group.is_some() && self.status_program == group)
            .map(str::to_owned)
            .or_else(|| self.pty.foreground_program())
    }

    pub(super) fn set_working_directory(&mut self, path: PathBuf) {
        let directory = path.to_string_lossy().into_owned();
        if self.record.borrow().directory.as_deref() == Some(&directory) {
            return;
        }
        let repository = folder_of(crate::worktree::main_repository(&path));
        self.change(|record| {
            record.directory = Some(directory);
            record.repository_dir = repository;
            true
        });
        self.canvas.moved_to(path);
    }

    pub(super) fn at_prompt(&self, program: Option<&str>) -> bool {
        program.is_none() && self.pty.foreground_is_child()
    }

    pub(super) fn change_agent(&mut self, change: crate::agents::AgentSettings) -> Result<()> {
        let agent = self
            .live_program()
            .and_then(|program| crate::agents::Agent::named(&program))
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        agent
            .live_lines(
                &change,
                self.face(),
                self.record
                    .borrow()
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.permissions),
            )
            .map_err(Error::Invalid)?;
        self.send(Said::Agent(change))
    }
}

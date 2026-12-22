//! What a terminal tells about itself: its program, title, folder, status and viewers.

use super::*;

impl LocalActor {
    pub(super) fn connected_users(&self) -> Vec<String> {
        self.viewers
            .users()
            .chain(self.viewers.owner().filter(|_| self.local_view))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(crate::protocol::TERMINAL_VIEWERS_MOST)
            .collect()
    }

    pub(super) fn refresh_presence(&mut self) {
        let showing = self.subscribers.has_active();
        let changed = std::mem::replace(&mut self.local_view, showing) != showing;
        if self.viewers.prune() || self.presence_due || (changed && self.viewers.owner().is_some())
        {
            self.publish_presence();
        }
    }

    pub(super) fn publish_presence(&mut self) {
        self.metadata_dirty = true;
        self.presence_due = self
            .changes
            .try_send(SessionChange::Presence {
                id: self.id,
                users: self.connected_users(),
            })
            .is_err();
    }

    fn metadata(&self) -> crate::terminal::TerminalMetadata {
        crate::terminal::TerminalMetadata {
            connected_users: self.connected_users(),
            directory: Some(self.working_directory.to_string_lossy().into_owned()),
            repository_dir: self
                .repository_directory
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .filter(|folder| crate::terminal::is_valid_folder(folder)),
            title: self
                .title
                .as_ref()
                .map(|title| title.chars().take(1024).collect()),
            program: self.live_program(),
            account: self.account,
            settings: self.agent.settings.clone().map(Box::new),
            pending: self.agent.pending.clone().map(Box::new),
            status: self.status.summary(),
            context: self.published_context.clone(),
            canvas: self.canvas.current().map(Box::new),
            screen_available: self.screen_state.borrow().is_available(),
            face: self.face(),
            helpers: self.helpers(),
            look: self.look,
            stopped: self.stopped,
            changes: self.branch_changes,
        }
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
        if self.stopped != stopped
            && self
                .changes
                .try_send(SessionChange::Stopped {
                    id: self.id,
                    stopped,
                })
                .is_ok()
        {
            self.stopped = stopped;
            self.metadata_dirty = true;
        }
    }

    pub(super) async fn follow_look(&mut self) {
        let look = *self.host_look.borrow();
        if look == self.look {
            return;
        }
        match self
            .emulator
            .ask(move |terminal| terminal.change_look(look))
            .await
        {
            Ok(report) => {
                self.look = look;
                self.metadata_dirty = true;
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

    fn helpers(&self) -> u8 {
        self.chat_linked
            .borrow()
            .as_ref()
            .map_or(0, |agent| agent.helpers)
    }

    pub(super) fn publish_chat(&mut self) {
        let (face, helpers) = (self.face(), self.helpers());
        let (published_face, published_helpers, published_runs) = &self.published_chat;
        let same_runs = self
            .chat_linked
            .borrow()
            .as_ref()
            .and_then(|agent| agent.runs.as_ref())
            == published_runs.as_ref();
        if same_runs && (face, helpers) == (*published_face, *published_helpers) {
            return;
        }
        let runs = self
            .chat_linked
            .borrow()
            .as_ref()
            .and_then(|agent| agent.runs.clone());
        self.metadata_dirty = true;
        if self
            .changes
            .try_send(SessionChange::Chat {
                id: self.id,
                face,
                helpers,
                runs: runs.clone(),
            })
            .is_ok()
        {
            self.published_chat = (face, helpers, runs);
        }
    }

    pub(super) fn publish_canvas(&mut self) {
        if !self.canvas_due && !self.canvas_state.has_changed().unwrap_or(false) {
            return;
        }
        self.published_canvas = self.canvas_state.borrow_and_update().view();
        self.metadata_dirty = true;
        self.canvas_due = self
            .changes
            .try_send(SessionChange::Canvas { id: self.id })
            .is_err();
    }

    pub(super) fn publish_metadata(&mut self) {
        if self.metadata_dirty {
            self.metadata_dirty = false;
            drop(self.output.send(PublishedFrame::Metadata(self.metadata())));
        }
    }

    pub(super) fn publish_screen(&mut self) {
        if self.screen_state.has_changed().unwrap_or(false) {
            self.screen_state.mark_unchanged();
            self.metadata_dirty = true;
        }
    }

    pub(super) fn publish_context(&mut self) {
        let context = self.contexts.summary(LocalMachine::get());
        if context != self.published_context
            && self
                .changes
                .try_send(SessionChange::Context {
                    id: self.id,
                    context: context.clone(),
                })
                .is_ok()
        {
            self.published_context = context;
            self.metadata_dirty = true;
        }
    }

    pub(super) fn publish_status(&mut self) {
        let status = self.status.summary();
        if status != self.published_status
            && self
                .changes
                .try_send(SessionChange::Status {
                    id: self.id,
                    status: status.clone(),
                })
                .is_ok()
        {
            self.published_status = status;
            self.metadata_dirty = true;
        }
    }

    pub(super) fn metadata_checkpoint(&self, mut checkpoint: Checkpoint) -> Checkpoint {
        checkpoint.metadata = Some(Box::new(self.metadata()));
        checkpoint
    }

    pub(super) fn observe_foreground(&mut self) {
        if let Some(path) = self.pty.working_directory()
            && self.observed_directory.as_ref() != Some(&path)
            && self.set_working_directory(path.clone())
        {
            self.observed_directory = Some(path);
        }
        let group = self.pty.foreground_process_group();
        self.check_status_owner(group);
        let program = self.program_in(group);
        let prompt = self.at_prompt(program.as_deref());
        if program != self.program
            && self
                .changes
                .try_send(SessionChange::Program {
                    id: self.id,
                    program: program.clone(),
                })
                .is_ok()
        {
            if self
                .program
                .as_deref()
                .is_some_and(crate::agents::is_agent_name)
            {
                self.resume = None;
            }
            self.program = program;
            self.account = None;
            self.agent.settings = None;
            self.agent.pending = None;
            self.metadata_dirty = true;
        }
        if prompt != self.prompt
            && self
                .changes
                .try_send(SessionChange::Prompt {
                    id: self.id,
                    prompt,
                })
                .is_ok()
        {
            self.prompt = prompt;
        }
        let waits = prompt && (self.pty.reads_keys() || kodosi_pty::CONSOLE_HOST);
        if let Some(typed) = &mut self.typed_line {
            let ended = waits && typed.shell_waited && typed.at.elapsed() >= LINE_STARTS_WITHIN;
            typed.shell_waited = waits;
            if ended
                && self
                    .changes
                    .try_send(SessionChange::LineEnded { id: self.id })
                    .is_ok()
            {
                self.typed_line = None;
            }
        }
        if self.pty.foreground_is_child()
            && let Some(shell) = group
        {
            self.contexts.shell_in_front(shell);
        }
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

    pub(super) fn set_working_directory(&mut self, path: PathBuf) -> bool {
        if path == self.working_directory {
            return true;
        }
        let repository_dir = crate::worktree::main_repository(&path);
        if self
            .changes
            .try_send(SessionChange::Cwd {
                id: self.id,
                repository_dir: repository_dir.clone(),
                path: path.clone(),
            })
            .is_err()
        {
            return false;
        }
        self.canvas.moved_to(path.clone());
        self.working_directory = path;
        self.repository_directory = repository_dir;
        self.metadata_dirty = true;
        true
    }

    pub(super) fn at_prompt(&self, program: Option<&str>) -> bool {
        program.is_none() && self.pty.foreground_is_child()
    }

    pub(super) fn change_agent(&self, change: crate::agents::AgentSettings) -> Result<()> {
        let agent = self
            .live_program()
            .and_then(|program| crate::agents::Agent::named(&program))
            .ok_or_else(|| Error::Invalid(crate::agents::NO_RUNNING_AGENT.to_owned()))?;
        agent
            .live_lines(
                &change,
                self.face(),
                self.agent
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.permissions),
            )
            .map_err(Error::Invalid)?;
        self.changes
            .try_send(SessionChange::AgentChange {
                id: self.id,
                change,
            })
            .map_err(|_| Error::Busy)
    }
}

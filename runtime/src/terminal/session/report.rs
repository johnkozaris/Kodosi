//! What a terminal tells about itself: its program, title, folder, status and viewers.

use super::*;

pub(super) fn folder_of(repository: Option<PathBuf>) -> Option<String> {
    repository
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|folder| crate::terminal::is_valid_folder(folder))
}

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
        let users = self.connected_users();
        self.presence_due = self
            .changes
            .try_send(SessionChange::Presence {
                id: self.id,
                users: users.clone(),
            })
            .is_err();
        self.record
            .send_modify(|record| record.connected_users = users);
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
        if self.record.borrow().stopped != stopped
            && self
                .changes
                .try_send(SessionChange::Stopped {
                    id: self.id,
                    stopped,
                })
                .is_ok()
        {
            self.record.send_modify(|record| record.stopped = stopped);
        }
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
                self.record.send_modify(|record| record.look = look);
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
        let runs = self
            .chat_linked
            .borrow()
            .as_ref()
            .and_then(|agent| agent.runs.clone());
        let same = {
            let record = self.record.borrow();
            (record.face, record.helpers) == (face, helpers)
        };
        if (!same || self.runs != runs)
            && self
                .changes
                .try_send(SessionChange::Chat {
                    id: self.id,
                    face,
                    helpers,
                    runs: runs.clone(),
                })
                .is_ok()
        {
            self.record.send_modify(|record| {
                record.face = face;
                record.helpers = helpers;
            });
            self.runs = runs;
        }
    }

    pub(super) fn publish_canvas(&mut self) {
        if !self.canvas_due {
            return;
        }
        self.canvas_state.mark_unchanged();
        let canvas = self.canvas.current().map(Box::new);
        self.record.send_modify(|record| record.canvas = canvas);
        self.canvas_due = self
            .changes
            .try_send(SessionChange::Canvas { id: self.id })
            .is_err();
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
            self.publish_canvas();
            self.publish_chat();
            self.publish();
        }
    }

    pub(super) fn publish_screen(&mut self) {
        let available = self.screen_state.borrow().is_available();
        if available != self.record.borrow().screen_available {
            self.record
                .send_modify(|record| record.screen_available = available);
        }
    }

    pub(super) fn publish_title(&mut self) {
        if !titles_look_same(self.title.as_deref(), self.record.borrow().title.as_deref())
            && self
                .changes
                .try_send(SessionChange::Title {
                    id: self.id,
                    title: self.title.clone(),
                })
                .is_ok()
        {
            self.record
                .send_modify(|record| record.title.clone_from(&self.title));
        }
    }

    pub(super) fn publish_context(&mut self) {
        let context = self.contexts.summary(LocalMachine::get());
        if context != self.record.borrow().context
            && self
                .changes
                .try_send(SessionChange::Context {
                    id: self.id,
                    context: context.clone(),
                })
                .is_ok()
        {
            self.record.send_modify(|record| record.context = context);
        }
    }

    pub(super) fn publish_status(&mut self) {
        let status = self.status.summary();
        if status != self.record.borrow().status
            && self
                .changes
                .try_send(SessionChange::Status {
                    id: self.id,
                    status: status.clone(),
                })
                .is_ok()
        {
            self.record.send_modify(|record| record.status = status);
        }
    }

    pub(super) fn metadata_checkpoint(&self, mut checkpoint: Checkpoint) -> Checkpoint {
        checkpoint.metadata = Some(Box::new(self.record.borrow().clone()));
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
        self.see_program(group);
        let waits = self.prompt && (self.pty.reads_keys() || kodosi_pty::CONSOLE_HOST);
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

    fn see_program(&mut self, group: Option<u32>) {
        let program = self.program_in(group);
        let prompt = self.at_prompt(program.as_deref());
        if program != self.record.borrow().program
            && self
                .changes
                .try_send(SessionChange::Program {
                    id: self.id,
                    program: program.clone(),
                })
                .is_ok()
        {
            let mut before = None;
            self.record.send_modify(|record| {
                before = std::mem::replace(&mut record.program, program);
                record.account = None;
                record.settings = None;
                record.pending = None;
            });
            if before.as_deref().is_some_and(crate::agents::is_agent_name) {
                self.resume = None;
            }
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
        let directory = path.to_string_lossy().into_owned();
        if self.record.borrow().directory.as_deref() == Some(&directory) {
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
        self.canvas.moved_to(path);
        self.record.send_modify(|record| {
            record.directory = Some(directory);
            record.repository_dir = folder_of(repository_dir);
        });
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
                self.record
                    .borrow()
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

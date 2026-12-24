//! What a terminal tells its host and its viewers.

use super::*;

pub(super) fn folder_of(repository: Option<PathBuf>) -> Option<String> {
    repository
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|folder| crate::terminal::is_valid_folder(folder))
}

/// The one record of a session, and who has heard of its changes.
pub(super) struct Record {
    id: Uuid,
    now: watch::Sender<TerminalMetadata>,
    /// Sees what the viewers do not have yet.
    published: watch::Receiver<TerminalMetadata>,
    prompt: watch::Sender<bool>,
    host: mpsc::Sender<SessionChange>,
    /// The host has not heard of the last change.
    unheard: bool,
}

impl Record {
    pub(super) fn new(
        id: Uuid,
        now: watch::Sender<TerminalMetadata>,
        prompt: watch::Sender<bool>,
        host: mpsc::Sender<SessionChange>,
    ) -> Self {
        Self {
            id,
            published: now.subscribe(),
            now,
            prompt,
            host,
            unheard: false,
        }
    }

    pub(super) fn read(&self) -> watch::Ref<'_, TerminalMetadata> {
        self.now.borrow()
    }

    pub(super) fn is_at_prompt(&self) -> bool {
        *self.prompt.borrow()
    }

    /// Changes the record. The host hears of it after this turn, the viewers at the next upkeep.
    fn change(&mut self, change: impl FnOnce(&mut TerminalMetadata) -> bool) {
        self.unheard |= self.now.send_if_modified(change);
    }

    pub(super) fn tell<T: PartialEq>(
        &mut self,
        fact: impl FnOnce(&mut TerminalMetadata) -> &mut T,
        now: T,
    ) {
        self.change(|record| {
            let fact = fact(record);
            let new = *fact != now;
            if new {
                *fact = now;
            }
            new
        });
    }

    /// Another program is in front. Returns the one before it.
    pub(super) fn runs(&mut self, program: Option<String>) -> Option<String> {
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
        before
    }

    /// Whether the session offers to let its stopped agent go on.
    pub(super) fn set_stopped(&mut self, stopped: bool) {
        self.tell(|record| &mut record.stopped, stopped);
    }

    pub(super) fn set_prompt(&mut self, prompt: bool) {
        self.unheard |= self
            .prompt
            .send_if_modified(|held| std::mem::replace(held, prompt) != prompt);
    }

    pub(super) fn moved_to(&mut self, path: &Path) -> bool {
        let directory = path.to_string_lossy().into_owned();
        if self.read().directory.as_deref() == Some(&directory) {
            return false;
        }
        let repository = folder_of(crate::worktree::main_repository(path));
        self.change(|record| {
            record.directory = Some(directory);
            record.repository_dir = repository;
            true
        });
        true
    }

    /// Waits for a change that waits to be published. The host adds to the record too.
    pub(super) async fn changed(&mut self) {
        if !self.has_news() && self.published.changed().await.is_ok() {
            self.published.mark_changed();
        } else {
            std::future::pending().await
        }
    }

    fn has_news(&self) -> bool {
        self.published.has_changed().unwrap_or(false)
    }

    pub(super) const fn is_unheard(&self) -> bool {
        self.unheard
    }

    /// Tells the host that the record has news. A full queue hears it after a later turn.
    pub(super) fn ring(&mut self) {
        if self.unheard {
            self.unheard = self.host.try_send(self.words(Said::News)).is_err();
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
        self.host
            .try_send(self.words(said))
            .map_err(|_| Error::Busy)
    }

    /// Tells the host something that nobody misses when it has no room.
    pub(super) fn say(&mut self, said: Said) {
        drop(self.send(said));
    }

    /// Tells the host the last word of the session.
    pub(super) async fn end(self, reason: Text) {
        drop(self.host.send(self.words(Said::Ended(reason))).await);
    }
}

impl LocalActor {
    fn connected_users(&self) -> Vec<String> {
        self.viewers
            .users()
            .chain(
                self.viewers
                    .owner()
                    .filter(|_| self.screen.views().has_active()),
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
        self.record
            .tell(|record| &mut record.connected_users, users);
    }

    pub(super) async fn follow_look(&mut self) {
        let look = *self.host_look.borrow();
        if look == self.record.read().look {
            return;
        }
        match self
            .screen
            .ask(move |terminal| terminal.change_look(look))
            .await
        {
            Ok(report) => {
                self.record.tell(|record| &mut record.look, look);
                self.typing.reply(report);
            }
            Err(error) => {
                tracing::debug!(id = %self.id, %error, "the terminal takes its new look at a later upkeep");
            }
        }
    }

    pub(super) fn face(&self) -> Option<TerminalFace> {
        let face = self.linked.agent.borrow().as_ref()?.face;
        Some(if face == TerminalFace::Chat && self.program.signs_in() {
            TerminalFace::Terminal
        } else {
            face
        })
    }

    fn tell_chat(&mut self) {
        let face = self.face();
        self.record.tell(|record| &mut record.face, face);
        let (helpers, runs) = self
            .linked
            .agent
            .borrow()
            .as_ref()
            .map_or((0, None), |agent| (agent.helpers, agent.runs.clone()));
        self.record.tell(|record| &mut record.helpers, helpers);
        if self.linked.runs != runs {
            if let Some(runs) = &runs {
                self.record.change(|record| {
                    let same = record.program.as_deref() == Some(runs.agent.name());
                    if same {
                        let settings = record.settings.get_or_insert_default();
                        **settings = settings.ran(&runs.settings);
                    }
                    same
                });
            }
            self.linked.runs = runs;
        }
    }

    fn tell_canvas(&mut self) {
        if std::mem::take(&mut self.beside.due) {
            let canvas = self.beside.canvas.current().map(Box::new);
            self.record.tell(|record| &mut record.canvas, canvas);
        }
    }

    /// Brings the record up to date, and the viewers with it.
    pub(super) fn report(&mut self) {
        self.tell_presence();
        self.tell_status();
        self.tell_context();
        self.tell_canvas();
        self.tell_chat();
        let available = self.beside.screen.borrow().is_available();
        self.record
            .tell(|record| &mut record.screen_available, available);
        let title = self.program.title();
        if !titles_look_same(
            title.map(String::as_str),
            self.record.read().title.as_deref(),
        ) {
            self.record.tell(|record| &mut record.title, title.cloned());
        }
        self.publish();
    }

    /// Sends the record to the viewers when it changed, with the program that is in front now.
    fn publish(&mut self) {
        if self.record.has_news() {
            self.see_program(self.pty.foreground_process_group());
            let record = self.record.published.borrow_and_update().clone();
            self.screen.publish(PublishedFrame::Metadata(record));
        }
    }

    /// Sends a new face or canvas view at once. Everything else waits for the next upkeep.
    pub(super) fn publish_view(&mut self) {
        let view = SessionView::new(self.face(), Some(&self.beside.state.borrow()));
        if view != self.record.read().view() {
            self.tell_canvas();
            self.tell_chat();
            self.publish();
        }
    }
}

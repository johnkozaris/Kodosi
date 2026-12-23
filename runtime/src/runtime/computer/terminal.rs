//! What the terminals here say, and how the rest of the runtime reaches them.

use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    sync::Arc,
};

use uuid::Uuid;

use super::{MAX_SESSIONS, Runtime, entry, target::Target};
use crate::{
    EventBody,
    agents::{Agent, AgentSettings},
    canvas::{CanvasAnswer, CanvasHandle, CanvasRequest, PipeEnds},
    chat::ChatHandle,
    network::TerminalStatus,
    protocol::SessionDetail,
    runtime::session_change::{apply, newcomer},
    terminal::{Answer, Board, ProgramState, ProgramStatus, Said, SentFile},
};

impl Runtime {
    /// Takes over what a terminal here says about itself, and does what follows from it.
    pub(in crate::runtime) fn hear_terminal(&mut self, id: Uuid) {
        if self.sync_dosi_canvas(id) {
            return;
        }
        let Some(local) = self.here.local.get_mut(&id) else {
            return;
        };
        let before = local.entry.clone();
        let mut record = local.terminal.record.borrow().clone();
        // The terminal takes these two over in its own time, and the list shows them at once.
        record.canvas = local.terminal.canvas.current().map(Box::new);
        record.look = self.here.look.now();
        apply(&mut local.entry, record);
        let entry = &mut local.entry;
        entry.repository = entry.repository_dir.is_some();
        entry.prompt = *local.terminal.prompt.borrow();
        let (then, now) = (&before.connected_users, &entry.connected_users);
        if let joined @ Some(_) = newcomer(then, now, self.scope.user.as_deref()) {
            entry.joined = joined;
        }
        let other_program = entry.program != before.program;
        if other_program {
            let ended_quiet = (before.program.as_deref() == Some(Agent::Copilot.name()))
                .then(|| self.here.launcher.quiet.held_by(id))
                .flatten();
            local.conversation.program_changed(
                entry.program.is_none(),
                tokio::time::Instant::now(),
                ended_quiet.clone(),
            );
            if ended_quiet.is_some() {
                self.here.launcher.quiet.release(id);
            }
            local.terminal.chat.forget_app_plan();
            local
                .terminal
                .canvas
                .desktop
                .copilot(&self.here.launcher, None);
            local.account_folder = None;
            local.changed = AgentSettings::default();
            entry.program_outside = false;
            entry.program_note = None;
            self.here.agent_changes.forget(id);
        }
        if entry.face.is_some() {
            entry.program_note = None;
        }
        if *entry == before {
            return;
        }
        let works = |status: Option<&ProgramStatus>| {
            status.is_some_and(|status| status.state == ProgramState::Working)
        };
        let other_status = entry.program_status != before.program_status;
        let ended_turn =
            works(before.program_status.as_ref()) && !works(entry.program_status.as_ref());
        self.publish_catalog();
        if other_program {
            self.find_account(id);
        }
        if other_status {
            self.tell_mentions();
            self.type_agent_changes();
            self.continue_restored();
        }
        if ended_turn {
            self.count_branch(id);
        }
    }

    /// Does what follows from the words of a terminal here.
    pub(in crate::runtime) fn terminal_said(&mut self, id: Uuid, said: Said) {
        let key = id.to_string();
        let unwatched = |runtime: &Self| !runtime.watched().contains(&key);
        match said {
            Said::News => self.hear_terminal(id),
            Said::Agent(change) => {
                if let Err(error) = self.change_agent_here(id, &change) {
                    tracing::debug!(%id, error = %error.text(), "a change of the agent stays undone");
                }
            }
            Said::LineEnded => {
                let program = self.local_entry(id).map(|entry| entry.program.as_deref());
                if program.is_some_and(|program| program != Some(Agent::Copilot.name())) {
                    self.here.launcher.quiet.release(id);
                }
            }
            Said::Bell => {
                self.emit(EventBody::TerminalBell {
                    session_id: key.clone(),
                });
                if self.local_entry(id).is_some_and(entry::calls)
                    && !self.attention.signed(&key)
                    && unwatched(self)
                {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                }
            }
            Said::Seen => {
                if self.attention.seen_elsewhere(&key) {
                    self.publish_catalog();
                }
            }
            Said::ShowChanges => self.show_changes_here(id),
            Said::Notification { title, body } => {
                let Some(local) = self.here.local.get(&id) else {
                    return;
                };
                let incarnation = local.terminal.incarnation_id;
                if self.attention.marked(&key) || !unwatched(self) {
                    return;
                }
                self.attention.mark_here(&key);
                self.publish_catalog();
                if let Some(cue) = self.attention.notification_cue(tokio::time::Instant::now()) {
                    self.emit(EventBody::TerminalNotification {
                        session_id: key,
                        runtime_incarnation_id: incarnation.to_string(),
                        title,
                        body,
                        cue,
                    });
                }
            }
            Said::Ended(reason) => {
                self.ended(id);
                tracing::info!(%id, %reason, "session ended");
            }
        }
    }

    pub(super) fn share_statuses(&self) {
        for (id, local) in &self.here.local {
            let status = TerminalStatus::of(&local.terminal.record.borrow())
                .marked(self.attention.marked_state(&id.to_string()));
            local.shared.send_if_modified(|shared| {
                let new = *shared != status;
                *shared = status;
                new
            });
        }
    }

    pub(super) fn session_details(&self) -> Vec<SessionDetail> {
        self.here
            .local
            .iter()
            .map(|(id, local)| SessionDetail {
                session_id: id.to_string(),
                working_dir: local
                    .entry
                    .working_dir
                    .clone()
                    .filter(|folder| crate::terminal::is_valid_folder(folder)),
                repository_dir: local
                    .entry
                    .repository_dir
                    .clone()
                    .filter(|folder| crate::terminal::is_valid_folder(folder)),
                summary: super::entry::activity(&local.entry).and_then(|words| {
                    crate::terminal::display_text(&words, SessionDetail::MOST_CHARS)
                }),
                program: local.entry.program.clone(),
            })
            .take(MAX_SESSIONS)
            .collect()
    }

    pub(super) fn note_details(&self, details: &[SessionDetail]) -> u64 {
        let mut hasher = DefaultHasher::new();
        details.hash(&mut hasher);
        let version = hasher.finish();
        self.here
            .details
            .send_if_modified(|current| std::mem::replace(current, version) != version);
        version
    }

    pub(in crate::runtime) fn target_here(&self, id: Uuid) -> Option<Target> {
        let local = self.here.local.get(&id)?;
        Some(Arc::new(local.terminal.clone()))
    }

    pub(in crate::runtime) fn board_here(&self, id: Uuid) -> Option<Arc<dyn Board>> {
        let dosi = self.here.dosi_canvas.as_ref().filter(|dosi| dosi.id == id);
        let (canvas, chat) = if let Some(dosi) = dosi {
            (&dosi.place.canvas, None)
        } else {
            let terminal = &self.here.local.get(&id)?.terminal;
            (&terminal.canvas, Some(terminal.chat.clone()))
        };
        Some(Arc::new(OwnBoard {
            canvas: canvas.clone(),
            chat,
            person: self.scope.user.clone(),
        }))
    }
}

/// The canvas of a session here, and its chat.
struct OwnBoard {
    canvas: CanvasHandle,
    chat: Option<ChatHandle>,
    person: Option<String>,
}

impl Board for OwnBoard {
    fn attach(&self, file: SentFile, page: bool) -> Answer<String> {
        let canvas = self.canvas.clone();
        Box::pin(async move { Ok(canvas.attach(file, page).await?) })
    }

    fn ask(&self, request: CanvasRequest) -> Answer<CanvasAnswer> {
        let canvas = self.canvas.clone();
        Box::pin(async move { Ok(canvas.request(request).await?) })
    }

    fn open(&self, _pipe: Uuid, view: Uuid, key: String, name: String) -> Answer<PipeEnds> {
        let (canvas, chat) = (self.canvas.clone(), self.chat.clone());
        let view = view.to_string();
        let person = self.person.clone().unwrap_or_else(|| view.clone());
        Box::pin(async move {
            if let Some(chat) = chat.filter(|_| key == crate::chat::CHAT_PIPE) {
                return Ok(chat.attach(person, name).await?);
            }
            let owner = Some(crate::desktop::Viewer::Local);
            Ok(canvas.document(&key, view, person, name, owner).await?)
        })
    }
}

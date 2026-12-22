//! What a session reports about itself.

use serde_json::json;

use super::Runtime;
#[cfg(feature = "host")]
use super::entry::calls;
use crate::terminal::SessionChange;

impl Runtime {
    pub(super) fn change(&mut self, change: SessionChange) {
        match change {
            SessionChange::RemoteEnded { id, instance_id } => {
                if self
                    .views
                    .get(&id)
                    .is_some_and(|view| view.instance() == Some(instance_id))
                {
                    self.forget_view(id);
                    self.listed.remove(&id);
                    self.remotes.remove(&id);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Presence { id, users } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.connected_users = users;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Cwd {
                id,
                path,
                repository_dir,
            } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.repository = repository_dir.is_some();
                    local.entry.repository_dir =
                        repository_dir.map(|folder| folder.to_string_lossy().into_owned());
                    local.entry.working_dir = Some(path.to_string_lossy().into_owned());
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Program { id, program } => {
                if let Some(local) = self.local.get_mut(&id) {
                    let copilot = Some(crate::agents::Agent::Copilot.name());
                    let ended_quiet = (local.entry.program.as_deref() == copilot
                        && program.as_deref() != copilot)
                        .then(|| self.launcher.quiet_settings_of(id))
                        .flatten();
                    local.conversation.program_changed(
                        program.is_none(),
                        tokio::time::Instant::now(),
                        ended_quiet.clone(),
                    );
                    if ended_quiet.is_some() {
                        self.launcher.release_quiet(id);
                    }
                    local.entry.program.clone_from(&program);
                    local.terminal.chat.forget_app_plan();
                    local.entry.program_account = None;
                    local.account_folder = None;
                    local.terminal.canvas.desktop.copilot(&self.launcher, None);
                    local.entry.program_outside = false;
                    local.entry.program_note = None;
                    local.entry.program_settings = None;
                    local.entry.program_live =
                        crate::agents::live_of(program.as_deref(), local.entry.face, None);
                    local.entry.program_pending = None;
                    local.changed = crate::agents::AgentSettings::default();
                    self.agent_changes.forget(id);
                    self.publish_catalog();
                    self.find_account(id, program.as_deref());
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Account { id, account } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.program_account = account;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Settings { id, settings } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.program_live = crate::agents::live_of(
                        local.entry.program.as_deref(),
                        local.entry.face,
                        Some(&settings),
                    );
                    local.entry.program_settings = Some(settings);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::AgentChange { id, change } => {
                if let Err(error) = self.change_agent_here(id, &change) {
                    tracing::debug!(%id, error = %error.text(), "a change of the agent stays undone");
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Prompt { id, prompt } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.prompt = prompt;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::LineEnded { id } => {
                let copilot = Some(crate::agents::Agent::Copilot.name());
                if self
                    .local
                    .get(&id)
                    .is_some_and(|local| local.entry.program.as_deref() != copilot)
                {
                    self.launcher.release_quiet(id);
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Title { id, title } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.title = title;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Bell { id } => {
                self.emit(json!({"type":"term.bell", "sessionId":id}));
                let key = id.to_string();
                if self.local.get(&id).is_some_and(|local| calls(&local.entry))
                    && !self.attention.signed(&key)
                    && !self.watched().contains(&key)
                {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Seen { id } => {
                if self.attention.seen_elsewhere(&id.to_string()) {
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Status { id, status } => {
                if let Some(local) = self.local.get_mut(&id) {
                    let working = |status: Option<&crate::terminal::ProgramStatus>| {
                        status.is_some_and(|status| {
                            status.state == crate::terminal::ProgramState::Working
                        })
                    };
                    let ended_turn =
                        working(local.entry.program_status.as_ref()) && !working(status.as_ref());
                    local.entry.program_status = status;
                    self.publish_catalog();
                    self.tell_mentions();
                    self.type_agent_changes();
                    self.continue_restored();
                    if ended_turn {
                        self.count_branch(id);
                    }
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Context { id, context } => {
                if let Some(local) = self.local.get_mut(&id) {
                    local.entry.context = context;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Canvas { id } => self.sync_canvas(&id.to_string()),
            #[cfg(feature = "host")]
            SessionChange::Stopped { id, stopped } => {
                if let Some(local) = self.local.get_mut(&id)
                    && local.entry.stopped != stopped
                {
                    local.entry.stopped = stopped;
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::ShowChanges { id } => self.show_changes_here(id),
            #[cfg(feature = "host")]
            SessionChange::Chat {
                id,
                face,
                helpers,
                runs,
            } => {
                let Some(local) = self.local.get_mut(&id) else {
                    return;
                };
                let shown = (local.entry.face, local.entry.helpers) != (face, helpers);
                if shown {
                    local.entry.face = face;
                    local.entry.helpers = helpers;
                    local.entry.program_live = crate::agents::live_of(
                        local.entry.program.as_deref(),
                        face,
                        local.entry.program_settings.as_ref(),
                    );
                    if face.is_some() {
                        local.entry.program_note = None;
                    }
                }
                let ran = if local.runs == runs {
                    false
                } else {
                    local.runs = runs;
                    local.take_runs()
                };
                if shown || ran {
                    self.publish_catalog();
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Notification { id, title, body } => {
                let key = id.to_string();
                if let Some(incarnation) = self
                    .local
                    .get(&id)
                    .map(|local| local.terminal.incarnation_id)
                    && !self.attention.marked(&key)
                    && !self.watched().contains(&key)
                {
                    self.attention.mark_here(&key);
                    self.publish_catalog();
                    if let Some(cue) = self.attention.notification_cue(tokio::time::Instant::now())
                    {
                        self.emit(json!({"type":"term.notification", "sessionId":id,
                            "runtimeIncarnationId":incarnation, "title":title, "body":body,
                            "cue":cue}));
                    }
                }
            }
            #[cfg(feature = "host")]
            SessionChange::Ended { id, reason } => {
                self.ended(id);
                tracing::info!(%id, %reason, "session ended");
            }
            SessionChange::Metadata {
                id,
                incarnation,
                instance_id,
                metadata,
            } => {
                if self.current(id, incarnation, instance_id)
                    && let Some(entry) = self.remotes.get_mut(&id)
                {
                    entry.connected_users = metadata.connected_users;
                    entry.working_dir = metadata.directory;
                    entry.repository_dir = metadata.repository_dir;
                    entry.title = metadata.title;
                    entry.title_program.clone_from(&metadata.program);
                    entry.program_live = crate::agents::live_of(
                        metadata.program.as_deref(),
                        metadata.face,
                        metadata.settings.as_deref(),
                    );
                    entry.program = metadata.program;
                    entry.program_account = metadata.account;
                    entry.program_settings = metadata.settings.map(|settings| *settings);
                    entry.program_pending = metadata.pending.map(|pending| *pending);
                    entry.program_status = metadata.status;
                    entry.context = metadata.context;
                    let owner = entry.is_owner;
                    entry.shows_screen = owner && metadata.screen_available;
                    entry.canvas = metadata.canvas.map(|canvas| crate::canvas::Canvas {
                        screen: canvas.screen.filter(|_| owner),
                        desktop_revision: canvas.desktop_revision.filter(|_| owner),
                        ..*canvas
                    });
                    entry.face = metadata.face;
                    entry.helpers = metadata.helpers;
                    entry.look = metadata.look;
                    entry.stopped = metadata.stopped;
                    entry.changes = metadata.changes;
                    self.publish_catalog();
                }
            }
            SessionChange::RemoteInterrupted {
                id,
                incarnation,
                instance_id,
                loss,
            } => self.remote_lost(id, incarnation, instance_id, loss, true),
            SessionChange::RemotePaused {
                id,
                incarnation,
                instance_id,
            } => self.remote_paused(id, incarnation, instance_id),
            SessionChange::RemoteResumed {
                id,
                incarnation,
                instance_id,
            } => self.remote_resumed(id, incarnation, instance_id),
            SessionChange::PipeEnded {
                pipe,
                attempt,
                carried,
            } => self.document_ended(pipe, attempt, carried),
            SessionChange::ChatSent {
                pipe,
                id,
                destination,
                refusal,
            } => {
                self.message_answered(pipe, &id, &destination, refusal);
            }
            SessionChange::ChatPicture {
                pipe,
                attempt,
                part,
            } => self.picture_arrived(pipe, attempt, part),
            SessionChange::ChatNamed { pipe, key, reply } => {
                drop(reply.send(self.unsent_message(pipe, &key)));
            }
            SessionChange::RemoteRoute {
                id,
                incarnation,
                instance_id,
            } => {
                let route = self.route(id);
                if self.current(id, incarnation, instance_id)
                    && let Some(entry) = self
                        .remotes
                        .get_mut(&id)
                        .filter(|entry| (entry.stalled, entry.direct) != route)
                {
                    (entry.stalled, entry.direct) = route;
                    self.publish_catalog();
                }
            }
            SessionChange::RemoteWanted {
                id,
                incarnation,
                instance_id,
            } => self.remote_wanted(id, incarnation, instance_id),
            SessionChange::RemoteClosed {
                id,
                incarnation,
                instance_id,
                loss,
            } => self.remote_lost(id, incarnation, instance_id, loss, false),
            SessionChange::File {
                id,
                incarnation,
                instance_id,
                name,
                state,
                sent,
                total,
                message,
            } => {
                if self.current(id, incarnation, instance_id) {
                    self.emit(json!({"type":"session.file", "sessionId":id, "name":name,
                        "state":state, "sent":sent, "total":total, "message":message}));
                }
            }
        }
    }
}

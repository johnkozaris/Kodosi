//! What a session reports about itself.

use serde_json::json;
#[cfg(feature = "host")]
use uuid::Uuid;

use super::Runtime;
#[cfg(feature = "host")]
use super::entry::calls;
#[cfg(feature = "host")]
use crate::{
    agents::{Agent, AgentSettings},
    terminal::{ProgramState, ProgramStatus},
};
use crate::{
    protocol::{SessionEntry, SessionKind},
    terminal::{SessionChange, TerminalMetadata},
};

/// Puts what a terminal says about itself into its entry.
fn apply(entry: &mut SessionEntry, record: TerminalMetadata) {
    let owner = entry.is_owner;
    entry.connected_users = record.connected_users;
    entry.working_dir = record.directory;
    entry.repository_dir = record.repository_dir;
    entry.title = record.title;
    entry.title_program.clone_from(&record.program);
    entry.program_live = crate::agents::live_of(
        record.program.as_deref(),
        record.face,
        record.settings.as_deref(),
    );
    entry.program = record.program;
    entry.program_account = record.account;
    entry.program_settings = record.settings.map(|settings| *settings);
    entry.program_pending = record.pending.map(|pending| *pending);
    entry.program_status = record.status;
    entry.context = record.context;
    entry.shows_screen = owner && entry.kind == SessionKind::Remote && record.screen_available;
    entry.canvas = record.canvas.map(|canvas| crate::canvas::Canvas {
        screen: canvas.screen.filter(|_| owner),
        desktop_revision: canvas.desktop_revision.filter(|_| owner),
        ..*canvas
    });
    entry.face = record.face;
    entry.helpers = record.helpers;
    entry.look = record.look;
    entry.stopped = record.stopped;
    entry.changes = record.changes;
}

impl Runtime {
    /// Takes over what a terminal here says about itself, and does what follows from it.
    #[cfg(feature = "host")]
    pub(super) fn hear_terminal(&mut self, id: Uuid) {
        if self.sync_dosi_canvas(id) {
            return;
        }
        let Some(local) = self.local.get_mut(&id) else {
            return;
        };
        let before = local.entry.clone();
        let mut record = local.terminal.record.borrow().clone();
        // The terminal takes these two over in its own time, and the list shows them at once.
        record.canvas = local.terminal.canvas.current().map(Box::new);
        record.look = self.look.now();
        apply(&mut local.entry, record);
        local.entry.repository = local.entry.repository_dir.is_some();
        local.entry.prompt = *local.terminal.prompt.borrow();
        let entry = &mut local.entry;
        let other_program = entry.program != before.program;
        if other_program {
            let ended_quiet = (before.program.as_deref() == Some(Agent::Copilot.name()))
                .then(|| self.launcher.quiet_settings_of(id))
                .flatten();
            local.conversation.program_changed(
                entry.program.is_none(),
                tokio::time::Instant::now(),
                ended_quiet.clone(),
            );
            if ended_quiet.is_some() {
                self.launcher.release_quiet(id);
            }
            local.terminal.chat.forget_app_plan();
            local.terminal.canvas.desktop.copilot(&self.launcher, None);
            local.account_folder = None;
            local.changed = AgentSettings::default();
            entry.program_outside = false;
            entry.program_note = None;
            self.agent_changes.forget(id);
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
            SessionChange::Changed { id } => self.hear_terminal(id),
            #[cfg(feature = "host")]
            SessionChange::AgentChange { id, change } => {
                if let Err(error) = self.change_agent_here(id, &change) {
                    tracing::debug!(%id, error = %error.text(), "a change of the agent stays undone");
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
            SessionChange::ShowChanges { id } => self.show_changes_here(id),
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
                    let before = entry.clone();
                    apply(entry, metadata);
                    if *entry != before {
                        self.publish_catalog();
                    }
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

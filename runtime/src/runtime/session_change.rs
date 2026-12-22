//! What a session reports about itself.

use super::{Runtime, remote_views::View};
use crate::{
    protocol::{SessionEntry, SessionKind},
    terminal::{SessionChange, TerminalMetadata, Told},
};
use serde_json::json;
use uuid::Uuid;

/// Puts what a terminal says about itself into its entry.
pub(super) fn apply(entry: &mut SessionEntry, record: TerminalMetadata) {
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
    pub(super) fn change(&mut self, change: SessionChange) {
        match change {
            #[cfg(feature = "host")]
            SessionChange::Here { id, said } => self.terminal_said(id, said),
            SessionChange::There { id, instance, told } => {
                let view = self.views.get(&id).and_then(View::instance);
                if view == Some(instance) {
                    self.remote_told(id, told);
                }
            }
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
        }
    }

    fn remote_told(&mut self, id: Uuid, told: Told) {
        match told {
            Told::Metadata(metadata) => {
                if let Some(entry) = self.remotes.get_mut(&id) {
                    let before = entry.clone();
                    apply(entry, metadata);
                    if *entry != before {
                        self.publish_catalog();
                    }
                }
            }
            Told::Route => {
                let route = self.route(id);
                if let Some(entry) = self
                    .remotes
                    .get_mut(&id)
                    .filter(|entry| (entry.stalled, entry.direct) != route)
                {
                    (entry.stalled, entry.direct) = route;
                    self.publish_catalog();
                }
            }
            Told::File {
                name,
                state,
                sent,
                total,
                message,
            } => self.emit(json!({"type":"session.file", "sessionId":id, "name":name,
                "state":state, "sent":sent, "total":total, "message":message})),
            Told::Paused => self.remote_paused(id),
            Told::Wanted => self.remote_wanted(id),
            Told::Resumed => self.remote_resumed(id),
            Told::Interrupted(loss) => self.remote_lost(id, loss, true),
            Told::Closed(loss) => self.remote_lost(id, loss, false),
            Told::Ended => {
                self.forget_view(id);
                self.listed.remove(&id);
                self.remotes.remove(&id);
                self.publish_catalog();
            }
        }
    }
}

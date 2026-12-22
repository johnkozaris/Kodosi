//! The sessions of other computers in the list, and commands for those computers.

use std::{
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use serde_json::Value;
use uuid::Uuid;

use super::{Runtime, completion::Completion, entry::forget_stale_title};
use crate::{
    Command, Error, Result,
    network::{RemoteSession, TerminalStatus},
    protocol::{ConnectionState, SessionEntry, SessionKind, SessionStatus},
};

const STARTING: Duration = Duration::from_secs(20);

pub(super) struct Starting {
    pub(super) answer: Value,
    pub(super) until: tokio::time::Instant,
    pub(super) opens_chat: bool,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminalNotice {
    session_id: Uuid,
    incarnation_id: Uuid,
    online: bool,
    status: Option<TerminalStatus>,
}

impl Runtime {
    pub(super) fn replace_remotes(&mut self, remotes: Vec<RemoteSession>) {
        let remotes = self.end_orphaned_publications(remotes);
        #[cfg(feature = "host")]
        for remote in &remotes {
            if let Some(local) = self
                .local
                .get_mut(&remote.id)
                .filter(|local| local.terminal.incarnation_id == remote.incarnation_id)
                && !self.publications.administering.contains(&remote.id)
                && !self.publications.publishing.contains(&remote.id)
            {
                local.entry.project_name = remote.project_name.clone().filter(|_| {
                    local.entry.project_id == remote.project_id.map(|id| id.to_string())
                });
                self.rename_here(remote.id, &remote.name);
            }
        }
        let desired = remotes
            .iter()
            .map(|entry| (entry.id, entry.incarnation_id))
            .collect::<HashMap<_, _>>();
        let returned = remotes
            .iter()
            .filter(|remote| remote.online && !self.host_online(remote.id))
            .map(|remote| remote.id)
            .collect::<Vec<_>>();
        self.reconcile_views(&desired);
        let listed = &self.listed;
        self.inputs.retain(|id| {
            listed
                .get(id)
                .is_some_and(|old| desired.get(id) == Some(&old.incarnation_id))
        });
        let marked = remotes
            .iter()
            .filter(|remote| remote.marked_unread)
            .map(|remote| remote.id.to_string())
            .collect();
        let live = self.attention.listed(self.network.inner.link.connects());
        let looked = if live {
            self.watched()
        } else {
            BTreeSet::new()
        };
        self.unread.listed(marked, &looked);
        let remotes = remotes
            .into_iter()
            .filter(|entry| !self.serves(&entry.id))
            .collect::<Vec<_>>();
        for remote in remotes
            .iter()
            .filter(|remote| remote.online && !remote.dosi)
        {
            if self.scope.user.as_ref() == Some(&remote.owner_user_id) {
                self.attention
                    .report(&remote.id.to_string(), remote.status.as_ref(), live);
            }
        }
        self.listed = remotes
            .iter()
            .map(|entry| (entry.id, entry.clone()))
            .collect();
        self.remotes = remotes
            .into_iter()
            .map(|entry| (entry.id, self.remote_entry(entry)))
            .collect();
        for id in returned {
            self.reconnect_now(id);
        }
        self.publish_catalog();
        self.started_remotes();
    }

    pub(super) fn started_remotes(&mut self) {
        let now = tokio::time::Instant::now();
        let shown = self
            .starting
            .iter()
            .filter(|(id, starting)| {
                starting.until <= now || self.listed.get(id).is_some_and(|listed| listed.online)
            })
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in shown {
            if let Some(starting) = self.starting.remove(&id) {
                if starting.opens_chat {
                    self.faces.start_chat(&id.to_string());
                    self.publish_catalog();
                }
                self.emit(starting.answer);
            }
        }
    }

    pub(super) fn terminal_changed(&mut self, event: &Value) {
        let Ok(notice) = serde_json::from_value::<TerminalNotice>(event.clone()) else {
            tracing::warn!("a terminal notice was unreadable");
            return;
        };
        let id = notice.session_id;
        let Some(listed) = self
            .listed
            .get_mut(&id)
            .filter(|listed| listed.incarnation_id == notice.incarnation_id)
        else {
            return;
        };
        let returned = notice.online && !listed.online;
        let own = self.scope.user.as_ref() == Some(&listed.owner_user_id);
        listed.online = notice.online;
        listed.status = notice.status;
        listed.hidden &= !notice.online;
        let hidden = listed.hidden;
        self.started_remotes();
        let status = self.remote_status(id, notice.online);
        let Some(entry) = self
            .remotes
            .get_mut(&id)
            .filter(|entry| entry.incarnation_id == notice.incarnation_id.to_string())
        else {
            return;
        };
        entry.status = status;
        entry.hidden = hidden;
        if !notice.online {
            entry.program_status = None;
            entry.helpers = 0;
            entry.stopped = false;
            entry.changes = None;
        }
        if !self.streams(id) {
            self.show_shared_status(id);
        }
        if returned {
            self.reconnect_now(id);
        }
        if own && notice.online {
            let live = self
                .attention
                .hears_live(self.network.inner.link.connects());
            let status = self
                .listed
                .get(&id)
                .and_then(|listed| listed.status.as_ref());
            self.attention.report(&id.to_string(), status, live);
        }
        self.publish_catalog();
    }

    pub(super) fn host_online(&self, id: Uuid) -> bool {
        self.listed.get(&id).is_none_or(|remote| remote.online)
    }

    pub(super) fn remote_status(&self, id: Uuid, online: bool) -> SessionStatus {
        if !online {
            SessionStatus::Offline
        } else if self.recovering(id) {
            SessionStatus::Reconnecting
        } else {
            SessionStatus::Running
        }
    }

    pub(super) fn show_shared_status(&mut self, id: Uuid) {
        let shared = self
            .listed
            .get(&id)
            .filter(|listed| listed.online)
            .map(|listed| (listed.incarnation_id.to_string(), listed.status.clone()));
        if let Some(entry) = self.remotes.get_mut(&id) {
            let status = shared
                .filter(|(incarnation, _)| *incarnation == entry.incarnation_id)
                .and_then(|(_, status)| status);
            forget_stale_title(entry, status.as_ref());
            entry.program = status.as_ref().and_then(|status| status.program.clone());
            entry.program_account = status.as_ref().and_then(|status| status.account);
            entry.program_status = status.as_ref().and_then(TerminalStatus::program_status);
            entry.helpers = status.as_ref().map_or(0, |status| status.helpers);
        }
    }

    fn end_orphaned_publications(&mut self, remotes: Vec<RemoteSession>) -> Vec<RemoteSession> {
        let Some(identity) = self.network.identity() else {
            return remotes;
        };
        let (orphaned, remotes): (Vec<_>, Vec<_>) = remotes.into_iter().partition(|remote| {
            remote.host_device_id == identity.device_id && !self.serves(&remote.id)
        });
        for remote in orphaned {
            if remote.owner_user_id != identity.user_id
                || self.publications.unpublishing.contains(&remote.id)
                || self.job_capacity().is_err()
            {
                continue;
            }
            self.publications.unpublishing.insert(remote.id);
            let network = self.network.clone();
            let generation = self.scope.network_generation;
            self.spawn(async move {
                let result = if network.generation() == generation {
                    network
                        .end_hosted(remote.id, remote.incarnation_id)
                        .await
                        .map_err(Error::from)
                } else {
                    Err(Error::Stale)
                };
                Completion::Unpublished {
                    id: remote.id,
                    result,
                }
            });
        }
        remotes
    }

    pub(super) fn remote_entry(&self, remote: RemoteSession) -> SessionEntry {
        let is_owner = self.scope.user.as_deref() == Some(remote.owner_user_id.as_str());
        let connection_state = self.remote_state(remote.id);
        let (stalled, direct) = self.route(remote.id);
        let previous = self
            .remotes
            .get(&remote.id)
            .filter(|entry| entry.incarnation_id == remote.incarnation_id.to_string());
        let live = connection_state == ConnectionState::Connected;
        let streaming = self.streams(remote.id);
        let shared = remote.status.as_ref().filter(|_| remote.online);
        let program = if streaming {
            previous.and_then(|entry| entry.program.clone())
        } else {
            shared.and_then(|status| status.program.clone())
        };
        let face = previous.filter(|_| live).and_then(|entry| entry.face);
        let settings = previous
            .filter(|_| streaming)
            .and_then(|entry| entry.program_settings.clone());
        let mut entry = SessionEntry {
            attention: false,
            unread: false,
            connected_users: if streaming {
                previous.map_or_else(Vec::new, |entry| entry.connected_users.clone())
            } else {
                vec![]
            },
            program_live: crate::agents::live_of(program.as_deref(), face, settings.as_ref()),
            program_settings: settings,
            program_pending: previous
                .filter(|_| streaming)
                .and_then(|entry| entry.program_pending.clone()),
            program,
            program_account: if streaming {
                previous.and_then(|entry| entry.program_account)
            } else {
                shared.and_then(|status| status.account)
            },
            program_outside: false,
            program_note: None,
            prompt: false,
            repository: false,
            title: previous.and_then(|entry| entry.title.clone()),
            title_program: previous.and_then(|entry| entry.title_program.clone()),
            program_status: if streaming {
                previous
                    .filter(|_| remote.online)
                    .and_then(|entry| entry.program_status.clone())
            } else {
                shared.and_then(TerminalStatus::program_status)
            },
            working: false,
            waiting: None,
            activity: None,
            context: previous
                .filter(|_| live)
                .and_then(|entry| entry.context.clone()),
            canvas: previous
                .filter(|_| live)
                .and_then(|entry| entry.canvas.clone()),
            face,
            shown_face: crate::terminal::TerminalFace::Terminal,
            starting_chat: false,
            helpers: previous
                .filter(|_| remote.online)
                .map_or(0, |entry| entry.helpers),
            look: previous.map_or_default(|entry| entry.look),
            id: remote.id.to_string(),
            incarnation_id: remote.incarnation_id.to_string(),
            kind: SessionKind::Remote,
            name: remote.name,
            working_dir: previous.and_then(|entry| entry.working_dir.clone()),
            repository_dir: previous.and_then(|entry| entry.repository_dir.clone()),
            owner_user_id: Some(remote.owner_user_id),
            owner_name: Some(remote.owner_name),
            host_device_id: Some(remote.host_device_id),
            host_name: Some(remote.host_name),
            is_owner,
            status: self.remote_status(remote.id, remote.online),
            connection_state,
            stalled,
            direct,
            shows_screen: previous
                .filter(|_| live)
                .is_some_and(|entry| entry.shows_screen),
            hidden: remote.hidden && !remote.online,
            message: previous.and_then(|entry| entry.message.clone()),
            project_id: remote.project_id.map(|id| id.to_string()),
            project_name: remote.project_name,
            shared_with: remote.shared_with,
            restored_from: remote.restored_from.map(|id| id.to_string()),
            stopped: previous.filter(|_| live).is_some_and(|entry| entry.stopped),
            changes: previous.filter(|_| live).and_then(|entry| entry.changes),
            dosi: remote.dosi,
        };
        if !streaming {
            forget_stale_title(&mut entry, shared);
            entry.helpers = shared.map_or(0, |status| status.helpers);
        }
        entry
    }
}

impl Runtime {
    pub(super) fn ask_computer(&mut self, command: &Command, computer: String) -> Result<()> {
        if !command.runs_on_other_computers() {
            return Err(Error::Refused(text!("Do this on the computer itself.")));
        }
        self.job_capacity()?;
        let request = serde_json::to_value(command)?;
        let network = self.network.clone();
        let command = command.clone();
        self.spawn(async move {
            let result = network
                .ask_computer(&computer, request)
                .await
                .map_err(Error::from);
            Completion::Asked {
                command,
                computer,
                result,
            }
        });
        Ok(())
    }

    pub(super) fn asked(&mut self, command: &Command, computer: &str, answer: Value) -> Result<()> {
        let event = self
            .event(answer.clone())
            .map_err(|_| Error::Text(crate::protocol::other_version()))?;
        if event.event.request_id() != Some(command.request_id()) || !event.event.is_answer() {
            return Err(Error::Text(crate::protocol::other_version()));
        }
        if let (Command::KeepAwake { keep_awake, .. }, crate::EventBody::PowerResult { .. }) =
            (command, &event.event)
        {
            self.kept_awake(computer, *keep_awake);
        }
        let started = match (command, &event.event) {
            (
                Command::CreateSession { .. },
                crate::EventBody::SessionResult {
                    session_id: Some(id),
                    ..
                },
            ) => Uuid::parse_str(id).ok(),
            _ => None,
        };
        match started {
            Some(id) => {
                self.starting.insert(
                    id,
                    Starting {
                        answer,
                        until: tokio::time::Instant::now() + STARTING,
                        opens_chat: matches!(command, Command::CreateSession { agent: Some(agent), .. } if agent.chat == Some(true)),
                    },
                );
                self.started_remotes();
            }
            None => self.emit(answer),
        }
        Ok(())
    }
}

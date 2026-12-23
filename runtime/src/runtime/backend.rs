//! What the server reports and what the runtime asks of it.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Command, Error, EventBody, Result,
    network::{Answered, BackendEvent, BackendReply, NetworkEvent},
};

/// Changes of the server's list of sessions that are on their way.
#[derive(Default)]
pub(super) struct Publications {
    pub(super) publishing: BTreeSet<Uuid>,
    pub(super) retiring: BTreeSet<Uuid>,
    pub(super) unpublishing: BTreeSet<Uuid>,
    pub(super) administering: BTreeSet<Uuid>,
}

impl Runtime {
    pub(super) fn network_event(&mut self, reported: BackendEvent) {
        if let NetworkEvent::App(answer) = &reported.event
            && let Some(request) = answer.request_id()
        {
            let problem = match answer {
                EventBody::CommandError { message, .. } => Some(message.clone()),
                _ => None,
            };
            self.sign_in.answered(request, problem);
            self.tell_account();
            self.emit(answer.clone());
            return;
        }
        if reported.generation != self.network.generation()
            || reported.user_id != self.network.identity().map(|identity| identity.user_id)
        {
            return;
        }
        if self.synchronize_account().is_err() {
            return;
        }
        self.dosi_account(false);
        self.notes_account();
        match reported.event {
            NetworkEvent::App(event) => self.app_event(event),
            NetworkEvent::Account(news) => {
                self.sign_in.hear(news, self.is_trusted());
                self.tell_account();
            }
            NetworkEvent::Projects { list, marked } => self.hear_projects(list, marked),
            NetworkEvent::Sessions(remotes) => self.replace_remotes(remotes),
            #[cfg(feature = "host")]
            NetworkEvent::Sharing(sharing) => self.sharing_changed(sharing),
            NetworkEvent::Terminal(notice) => self.terminal_changed(notice),
            NetworkEvent::Hosts(online) => self.hosts_heard(online),
            NetworkEvent::Elsewhere(Some(elsewhere)) => {
                self.attention.hear_elsewhere(elsewhere);
                self.person_changed();
            }
            NetworkEvent::Elsewhere(None) => self.attention.lose_elsewhere(),
            NetworkEvent::Dosi(sequence) => self.dosi_chat_mut().nudge(sequence),
            NetworkEvent::Notes(sequence) => self.notes.project_changed(sequence),
            NetworkEvent::Speech => self.speech_refresh(),
        }
    }

    fn hear_projects(&mut self, mut list: EventBody, marked: BTreeSet<String>) {
        if let EventBody::ProjectsSnapshot {
            projects,
            projects_truncated,
            ..
        } = &mut list
        {
            self.take_project_marks(projects, *projects_truncated, marked);
            for project in projects {
                self.projects.note(project);
            }
        }
        self.lists.keep(list.clone());
        self.emit(list);
    }

    fn app_event(&mut self, event: EventBody) {
        if matches!(
            event,
            EventBody::FriendsSnapshot { .. }
                | EventBody::DevicesList { .. }
                | EventBody::DeviceLinksSnapshot { .. }
                | EventBody::SystemUpdateRequired {}
        ) {
            self.lists.keep(event.clone());
        }
        match event {
            EventBody::DeviceLinksSnapshot { requests } => {
                self.sign_in.hear_requests(!requests.is_empty());
                self.emit(EventBody::DeviceLinksSnapshot { requests });
            }
            EventBody::DevicesList { .. } => {
                self.devices_listed();
                self.emit(event);
                self.remotes.name_own_computers(&self.lists.device_names());
                self.publish_catalog();
            }
            EventBody::ProjectSnapshot { content } => {
                self.emit(EventBody::ProjectSnapshot {
                    content: content.clone(),
                });
                self.note_mentions(&content);
                self.content_changed(&content);
            }
            event => self.emit(event),
        }
    }

    fn network_reply(&mut self, reply: BackendReply) -> Answered {
        for event in reply.events {
            self.network_event(BackendEvent {
                generation: reply.generation,
                user_id: reply.user_id.clone(),
                event,
            });
        }
        reply.answer
    }
}

impl Runtime {
    pub(super) fn administer(&mut self, id: Uuid, command: Command) -> Result<()> {
        self.job_capacity()?;
        if self.publications.administering.contains(&id)
            || self.publications.publishing.contains(&id)
        {
            return Err(Error::Busy);
        }
        self.publications.administering.insert(id);
        self.network_command(command);
        Ok(())
    }

    pub(super) fn network_command(&mut self, command: Command) {
        self.sign_in.asks(&command);
        self.backend_command(command, true, None);
    }

    pub(super) fn refresh(&mut self, command: Command) {
        self.backend_command(command, false, None);
    }

    pub(super) fn befriend(&mut self, command: Command, account: String) -> Result<()> {
        self.job_capacity()?;
        self.backend_command(command, true, Some(account));
        Ok(())
    }

    fn backend_command(&mut self, command: Command, requested: bool, account: Option<String>) {
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        let scope = self.scope.clone();
        let asked = command.clone();
        let work = async move {
            let result = if network.generation() == generation {
                let done = network.execute(&command, account.as_deref()).await;
                done.map_err(Error::from)
            } else {
                Err(Error::Stale)
            };
            (network.generation(), result)
        };
        self.spawn(work, move |runtime, (generation, result), _| {
            runtime.network_completed(&scope, &asked, requested, generation, result);
        });
    }

    pub(super) fn network_completed(
        &mut self,
        scope: &Scope,
        command: &Command,
        requested: bool,
        generation: u64,
        result: Result<BackendReply>,
    ) {
        let changes_account = matches!(
            command,
            Command::Login { .. } | Command::Logout { .. } | Command::DeleteAccount { .. }
        );
        if changes_account {
            self.sign_in.change_ended();
        }
        let current = self.in_scope(scope);
        let own_retirement = (changes_account || matches!(command, Command::CancelLogin { .. }))
            && scope.network_generation.checked_add(1) == Some(generation)
            && generation == self.network.generation();
        if !current && !own_retirement {
            self.network_refused(command, &result.err().unwrap_or(Error::Stale));
            return;
        }
        if let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) {
            self.publications.administering.remove(&id);
        }
        match result {
            Ok(reply)
                if reply.generation == self.network.generation()
                    && reply.user_id
                        == self.network.identity().map(|identity| identity.user_id) =>
            {
                self.apply_metadata(command);
                let answer = self.network_reply(reply);
                if matches!(command, Command::RefreshDevices { .. }) {
                    self.emit(self.wakes.hosts_event());
                }
                let reply = match answer {
                    Answered::Later => return,
                    Answered::Done => None,
                    Answered::With(reply) => Some(reply),
                };
                self.sign_in.answered(command.request_id(), None);
                self.tell_account();
                self.finish(command, reply);
            }
            Ok(_) => self.network_refused(command, &Error::Stale),
            Err(error) if requested => self.network_refused(command, &error),
            Err(Error::Stale | Error::Stopped) => {}
            Err(error) => {
                tracing::warn!(operation = command.operation(), %error, "a refresh of the runtime failed");
            }
        }
    }

    fn network_refused(&mut self, command: &Command, error: &Error) {
        self.sign_in
            .answered(command.request_id(), Some(error.text()));
        self.tell_account();
        self.error(command, error);
    }

    fn apply_metadata(&mut self, command: &Command) {
        let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) else {
            return;
        };
        self.changed_here(id, command);
        match command {
            Command::LeaveSession { session_id, .. } | Command::CloseSession { session_id, .. } => {
                self.drafts.forget(session_id);
                self.remotes.forget(id);
                self.forget_view(id);
            }
            Command::HideSession { .. } => {
                if let Some(remote) = self.remotes.get_mut(id) {
                    remote.listed.hidden = true;
                }
            }
            _ => {}
        }
        self.publish_catalog();
    }
}

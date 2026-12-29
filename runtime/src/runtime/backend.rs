//! What the server reports and what the runtime asks of it.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Command, Error, EventBody, Result,
    network::{Answered, BackendEvent, BackendReply, NetworkEvent},
};

impl Runtime {
    pub(super) fn network_event(&mut self, reported: BackendEvent) {
        let event = match reported.event {
            NetworkEvent::App(said) if said.request_id().is_some() => {
                return self.tell_who_asked(said);
            }
            event => event,
        };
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
        match event {
            NetworkEvent::App(event) => self.app_event(event),
            NetworkEvent::Account(news) => {
                self.sign_in.hear(news, self.is_trusted());
                self.tell_account();
            }
            NetworkEvent::Projects { list, marked } => self.hear_projects(list, marked),
            NetworkEvent::ProjectMark { project, unread } => self.project_mark(project, unread),
            NetworkEvent::Sessions(remotes) => self.replace_remotes(remotes),
            #[cfg(feature = "host")]
            NetworkEvent::Sharing(sharing) => self.sharing_changed(sharing),
            #[cfg(feature = "host")]
            NetworkEvent::FriendsRemoved(users) => self.cancel_mentions_from(&users),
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

    /// What only the one who asked hears, also when another person signed in meanwhile.
    fn tell_who_asked(&mut self, said: EventBody) {
        if let Some(request) = said.request_id().filter(|_| said.is_answer()) {
            let problem = match &said {
                EventBody::CommandError { message, .. } => Some(message.clone()),
                _ => None,
            };
            self.sign_in.answered(request, problem);
            self.tell_account();
        }
        self.emit(said);
    }

    fn hear_projects(&mut self, mut list: EventBody, marked: BTreeSet<String>) {
        if let EventBody::ProjectsSnapshot { projects, .. } = &mut list {
            self.take_project_marks(projects, marked);
            for project in projects {
                self.projects.note(project);
            }
        }
        self.lists.keep(list.clone());
        self.emit(list);
        self.publish_catalog();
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
            EventBody::FriendsSnapshot { ref blocked, .. } if !blocked.is_empty() => {
                let users = blocked
                    .iter()
                    .filter_map(|entry| Uuid::parse_str(&entry.user_id).ok())
                    .collect();
                self.projects.hide_blocked(&users);
                self.tell_project_news();
                self.emit(event);
            }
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
                for message in &content.messages {
                    self.drafts.left(&message.id, true);
                }
                self.emit(EventBody::ProjectSnapshot {
                    content: content.clone(),
                });
                self.note_mentions(&content);
                self.content_changed(&content);
            }
            event => self.emit(event),
        }
    }

    /// Hears what the network told so far. An answer comes after the news of what it did.
    fn catch_up_with_network(&mut self) {
        while let Ok(told) = self.told.try_recv() {
            self.network_event(told);
        }
    }
}

impl Runtime {
    pub(super) fn administer(&mut self, id: Uuid, command: Command) -> Result<()> {
        self.job_capacity()?;
        if !self.publications.administer(id) {
            return Err(Error::Busy);
        }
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
        self.drafts.left(command.request_id(), result.is_ok());
        let current = self.in_scope(scope);
        let own_retirement = (changes_account || matches!(command, Command::CancelLogin { .. }))
            && scope.network_generation.checked_add(1) == Some(generation)
            && generation == self.network.generation();
        if !current && !own_retirement {
            self.network_refused(command, &result.err().unwrap_or(Error::Stale));
            return;
        }
        if let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) {
            self.publications.administered(id);
        }
        match result {
            Ok(reply)
                if reply.generation == self.network.generation()
                    && reply.user_id
                        == self.network.identity().map(|identity| identity.user_id) =>
            {
                self.apply_metadata(command);
                self.catch_up_with_network();
                let reply = match reply.answer {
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

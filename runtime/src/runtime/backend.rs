//! What the server reports and what the runtime asks of it.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Command, Error, EventBody, Result,
    network::{Answered, BackendEvent, BackendReply, NetworkEvent},
    protocol::{AuthRequiredReason, DeviceEntry},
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
    /// Keeps the newest list of its kind for an app that starts later.
    pub(super) fn keep_list(&mut self, list: EventBody) {
        self.lists.insert(list.kind(), list);
    }

    pub(super) fn devices(&self) -> &[DeviceEntry] {
        match self.lists.get("devices.list") {
            Some(EventBody::DevicesList { devices, .. }) => devices.as_slice(),
            _ => &[],
        }
    }

    pub(super) fn network_event(&mut self, reported: BackendEvent) {
        if let NetworkEvent::App(answer) = &reported.event
            && answer.request_id().is_some()
        {
            let ends_sign_in = matches!(
                answer,
                EventBody::CommandDone { operation, .. }
                    | EventBody::CommandError { operation, .. }
                    if operation.starts_with("auth.")
            ) && self.latest_auth.take().is_some();
            self.emit(answer.clone());
            if ends_sign_in {
                self.emit(self.auth_event());
            }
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
        if let NetworkEvent::App(EventBody::AuthRequired {
            reason: AuthRequiredReason::AccountDeleted,
        }) = reported.event
        {
            self.notes_orphan();
        }
        self.dosi_account(false);
        self.notes_account();
        match reported.event {
            NetworkEvent::App(event) => self.app_event(event),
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

    fn hear_projects(&mut self, list: EventBody, marked: BTreeSet<String>) {
        if let EventBody::ProjectsSnapshot {
            projects,
            projects_truncated,
            ..
        } = &list
        {
            self.take_project_marks(projects, *projects_truncated, marked);
        }
        self.keep_list(list);
        self.publish_projects();
    }

    fn app_event(&mut self, event: EventBody) {
        match &event {
            EventBody::AuthFinalizing {} | EventBody::AuthRestoring { .. } => {
                self.latest_auth = Some(event.clone());
            }
            EventBody::AuthRequired {
                reason: AuthRequiredReason::AccountBanned,
            } => {
                self.latest_auth = Some(event.clone());
                self.person = None;
            }
            EventBody::AuthRequired { .. } => {
                self.latest_auth = None;
                self.person = None;
            }
            EventBody::AuthReady { display_name, .. } => {
                self.latest_auth = None;
                self.person.clone_from(display_name);
            }
            _ => {}
        }
        if matches!(
            event,
            EventBody::FriendsSnapshot { .. }
                | EventBody::DevicesList { .. }
                | EventBody::DeviceLinksSnapshot { .. }
                | EventBody::SystemUpdateRequired {}
        ) {
            self.keep_list(event.clone());
        }
        match event {
            EventBody::DevicesList { .. } => {
                self.devices_listed();
                self.emit(event);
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
            self.auth_pending = false;
        }
        let current = self.in_scope(scope);
        let own_retirement = (changes_account || matches!(command, Command::CancelLogin { .. }))
            && scope.network_generation.checked_add(1) == Some(generation)
            && generation == self.network.generation();
        if !current && !own_retirement {
            self.error(command, &Error::Stale);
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
                if matches!(command, Command::RefreshDevices { .. })
                    && let Some(hosts) = self.lists.get("devices.hosts").cloned()
                {
                    self.emit(hosts);
                }
                match answer {
                    Answered::Later => {}
                    Answered::Done => self.finish(command, None),
                    Answered::With(reply) => self.finish(command, Some(reply)),
                }
            }
            Ok(_) => self.error(command, &Error::Stale),
            Err(error) if requested => self.error(command, &error),
            Err(Error::Stale | Error::Stopped) => {}
            Err(error) => {
                tracing::warn!(operation = command.operation(), %error, "a refresh of the runtime failed");
            }
        }
    }

    fn apply_metadata(&mut self, command: &Command) {
        let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) else {
            return;
        };
        self.changed_here(id, command);
        match command {
            Command::LeaveSession { session_id, .. } | Command::CloseSession { session_id, .. } => {
                self.drafts.forget(session_id);
                self.remotes.remove(&id);
                self.forget_view(id);
            }
            Command::HideSession { .. } => {
                if let Some(remote) = self.remotes.get_mut(&id) {
                    remote.listed.hidden = true;
                }
            }
            _ => {}
        }
        self.publish_catalog();
    }
}

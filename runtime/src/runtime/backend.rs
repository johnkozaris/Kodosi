//! What the server reports and what the runtime asks of it.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Command, Error, EventBody, Result,
    network::{BackendEvent, BackendReply, NetworkEvent},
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

/// An event that the network still builds as loose data.
pub(super) fn typed(mut event: Value) -> Option<EventBody> {
    let kind = event["type"].as_str().unwrap_or_default();
    match kind.rsplit_once('.') {
        Some((_, "error")) => event["type"] = json!("command.error"),
        Some((_, "result")) => {
            event["type"] = json!("command.result");
            // A command that brought nothing back has no reply of its own.
            if serde_json::from_value::<EventBody>(event.clone()).is_err() {
                let field = |name: &str| event[name].as_str().unwrap_or_default();
                return Some(EventBody::done(field("requestId"), field("operation")));
            }
        }
        _ => {}
    }
    serde_json::from_value(event)
        .inspect_err(|error| tracing::error!(%error, "invalid event of the network"))
        .ok()
}

/// Takes the projects that the server marks as unread out of its list.
fn marked_projects(list: &mut Value) -> BTreeSet<String> {
    let projects = list["projects"].as_array_mut().into_iter().flatten();
    projects
        .filter_map(|project| {
            let marked = project.as_object_mut()?.remove("markedUnread")? == true;
            marked.then(|| project["id"].as_str().map(str::to_owned))?
        })
        .collect()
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
        let mut event = match reported.event {
            NetworkEvent::App(answer) if answer.get("requestId").is_some() => {
                let Some(answer) = typed(answer) else {
                    return;
                };
                let ends_sign_in = matches!(
                    &answer,
                    EventBody::CommandDone { operation, .. }
                        | EventBody::CommandError { operation, .. }
                        if operation.starts_with("auth.")
                ) && self.latest_auth.take().is_some();
                self.emit(answer);
                if ends_sign_in {
                    self.emit(self.auth_event());
                }
                return;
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
        let mut marked = BTreeSet::new();
        let for_apps = match &mut event {
            NetworkEvent::App(event) => {
                marked = marked_projects(event);
                typed(event.take())
            }
            _ => None,
        };
        if let Some(EventBody::AuthRequired {
            reason: AuthRequiredReason::AccountDeleted,
        }) = for_apps
        {
            self.notes_orphan();
        }
        self.dosi_account(false);
        self.notes_account();
        match event {
            NetworkEvent::App(_) => {
                if let Some(event) = for_apps {
                    self.app_event(event, marked);
                }
            }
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

    fn app_event(&mut self, mut event: EventBody, marked: BTreeSet<String>) {
        match &mut event {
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
            EventBody::ProjectsSnapshot {
                projects,
                projects_truncated,
                ..
            } => {
                self.take_project_marks(projects, *projects_truncated, marked);
                self.mark_unread(projects);
            }
            _ => {}
        }
        if matches!(
            event,
            EventBody::FriendsSnapshot { .. }
                | EventBody::DevicesList { .. }
                | EventBody::DeviceLinksSnapshot { .. }
                | EventBody::ProjectsSnapshot { .. }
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

    /// Answers with what the network brought back, which it still builds as loose data.
    fn finish_with(&mut self, command: &Command, fields: Value) {
        let Value::Object(mut answer) = fields else {
            return self.finish(command);
        };
        answer.insert("type".to_owned(), json!("command.result"));
        answer.insert("requestId".to_owned(), json!(command.request_id()));
        answer.insert("operation".to_owned(), json!(command.operation()));
        if let Some(answer) = typed(Value::Object(answer)) {
            self.emit(answer);
        }
    }

    fn network_reply(&mut self, reply: BackendReply) {
        for event in reply.events {
            self.network_event(BackendEvent {
                generation: reply.generation,
                user_id: reply.user_id.clone(),
                event,
            });
        }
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
            Ok(mut reply)
                if reply.generation == self.network.generation()
                    && reply.user_id
                        == self.network.identity().map(|identity| identity.user_id) =>
            {
                self.apply_metadata(command);
                let answer = reply.answer.take();
                self.network_reply(reply);
                if matches!(command, Command::RefreshDevices { .. })
                    && let Some(hosts) = self.lists.get("devices.hosts").cloned()
                {
                    self.emit(hosts);
                }
                if let Some(fields) = answer {
                    self.finish_with(command, fields);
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

//! What the server reports and what the runtime asks of it.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Command, Error, Result,
    network::{BackendEvent, BackendReply, NetworkEvent},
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
        let event = match reported.event {
            NetworkEvent::App(answer) if answer.get("requestId").is_some() => {
                let kind = answer["type"].as_str();
                let ends_sign_in = matches!(kind, Some("auth.result" | "auth.error"))
                    && self.latest_auth.take().is_some();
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
        if let NetworkEvent::App(event) = &event
            && event["type"] == "auth.required"
            && event["reason"] == "accountDeleted"
        {
            self.notes_orphan();
        }
        self.dosi_account(false);
        self.notes_account();
        match event {
            NetworkEvent::App(event) => self.app_event(event),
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

    fn app_event(&mut self, event: Value) {
        let kind = event["type"].as_str().unwrap_or_default().to_owned();
        let kind = kind.as_str();
        match kind {
            "auth.finalizing" | "auth.restoring" => {
                self.latest_auth = Some(event.clone());
            }
            "auth.required" if event["reason"] == "accountBanned" => {
                self.latest_auth = Some(event.clone());
                self.person = None;
            }
            "auth.ready" | "auth.required" | "auth.error" => {
                self.latest_auth = None;
                self.person = event["displayName"].as_str().map(str::to_owned);
            }
            _ => {}
        }
        let event = if kind == "projects.snapshot" {
            let event = self.take_project_marks(event);
            self.with_unread(event)
        } else {
            event
        };
        if matches!(
            kind,
            "friends.snapshot"
                | "devices.list"
                | "devices.link.snapshot"
                | "projects.snapshot"
                | "system.updateRequired"
        ) {
            self.cached_events.insert(kind.to_owned(), event.clone());
        }
        let content = (kind == "project.snapshot").then(|| event["content"].clone());
        if kind == "devices.list" {
            self.devices_listed();
        }
        self.emit(event);
        if let Some(content) = content {
            self.note_mentions(&content);
            self.content_changed(&content);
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
                match serde_json::to_value(&command) {
                    Ok(mut args) => {
                        if let Some(account) = account {
                            args["userId"] = json!(account);
                        }
                        network
                            .execute(command.operation(), args)
                            .await
                            .map_err(Error::from)
                    }
                    Err(error) => Err(Error::from(error)),
                }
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
                let later = reply.answered_later;
                self.network_reply(reply);
                if matches!(command, Command::RefreshDevices { .. })
                    && let Some(hosts) = self.cached_events.get("devices.hosts").cloned()
                {
                    self.emit(hosts);
                }
                if !later {
                    self.finish(command);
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

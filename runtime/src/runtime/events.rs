//! Events to the clients, and who waits for which answer.

use std::collections::HashMap;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, catalog};
use crate::{Command, Error, Event, Result, protocol::ErrorCause};

pub(super) struct Answer {
    pub(super) consumer: Uuid,
    pub(super) lifetime: CancellationToken,
    #[cfg(feature = "host")]
    pub(super) recorder: Option<Uuid>,
}

pub(super) fn answer(command: &Command, outcome: std::result::Result<(), &Error>) -> Value {
    let operation = command.operation();
    let area = operation.split('.').next().unwrap_or(operation);
    let mut value = match outcome {
        Ok(()) => {
            json!({"type":format!("{area}.result"), "requestId":command.request_id(), "operation":operation})
        }
        Err(error) => {
            let mut value = json!({"type":format!("{area}.error"), "requestId":command.request_id(), "operation":operation, "message":error.text()});
            if let Some(cause) = cause(command, error) {
                value["cause"] = json!(cause);
            }
            value
        }
    };
    if let Some(session) = command.session_id() {
        value["sessionId"] = json!(session);
    }
    match command {
        Command::ActInProject { project_id, .. }
        | Command::RenameProject { project_id, .. }
        | Command::DeleteProject { project_id, .. }
        | Command::OpenProject { project_id, .. }
        | Command::MarkProject { project_id, .. }
        | Command::InviteProject { project_id, .. }
        | Command::RemoveProjectMember { project_id, .. }
        | Command::LeaveProject { project_id, .. } => value["projectId"] = json!(project_id),
        _ => {}
    }
    value
}

fn cause(command: &Command, error: &Error) -> Option<ErrorCause> {
    match (command, error) {
        (_, Error::NotAllowed(_)) => Some(ErrorCause::Declined),
        (
            Command::ChatSend { .. } | Command::DosiSend { .. } | Command::Paste { .. },
            Error::Refused(_),
        ) => Some(ErrorCause::NotSent),
        (
            Command::ListSessions { .. }
            | Command::ListProjects { .. }
            | Command::RefreshAuth { .. }
            | Command::RefreshDevices { .. }
            | Command::RefreshFriends { .. }
            | Command::ChatPicture { .. },
            _,
        ) => Some(ErrorCause::Refresh),
        _ => None,
    }
}

pub(super) const MAX_ANSWERS: usize = 256;

impl Runtime {
    pub(super) fn event(&self, value: Value) -> Result<Event> {
        Event::new(self.scope.user.clone(), self.scope.epoch, value)
    }

    pub(super) fn emit(&self, value: Value) {
        match self.event(value) {
            Ok(mut event) => {
                if let Some(request) = event.event.request_id() {
                    if event.event.is_answer() {
                        self.lane.ended(request);
                    }
                    let mut answers = self.answers();
                    let Some(answer) = answers.get(request) else {
                        tracing::debug!(
                            kind = event.event.kind(),
                            "an answer for a client that left was dropped"
                        );
                        return;
                    };
                    event.recipient = Some(answer.consumer);
                    if event.event.is_answer() {
                        answers.remove(request);
                    }
                }
                if matches!(
                    &event.event,
                    crate::EventBody::CanvasResult {
                        answer: crate::canvas::CanvasAnswer::DesktopTool { .. }
                            | crate::canvas::CanvasAnswer::Desktop { .. },
                        ..
                    }
                ) {
                    if let Some(queue) = event.recipient.and_then(|id| self.direct.get(&id)) {
                        drop(queue.try_send(event));
                    }
                    return;
                }
                self.send_event(event);
            }
            Err(error) => tracing::error!(%error, "invalid runtime event"),
        }
    }

    pub(super) fn send_event(&self, event: Event) {
        self.send_waiting_list();
        drop(self.events.send(event));
    }

    pub(super) fn send_waiting_list(&self) {
        self.send_list(catalog::Catalog::take);
    }

    pub(super) fn send_list(
        &self,
        list: impl FnOnce(&mut catalog::Catalog, tokio::time::Instant) -> Option<Event>,
    ) {
        let list = list(&mut self.catalog(), tokio::time::Instant::now());
        if let Some(list) = list {
            drop(self.events.send(list));
        }
    }

    pub(super) fn answers(&self) -> std::sync::MutexGuard<'_, HashMap<String, Answer>> {
        self.answers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn expect_answer(
        &self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        let request = command.request_id();
        let mut answers = self.answers();
        if answers.contains_key(request) {
            return Err(Error::Invalid(
                "That request is already in progress.".to_owned(),
            ));
        }
        if answers
            .values()
            .filter(|answer| answer.consumer == consumer)
            .count()
            >= MAX_ANSWERS
        {
            return Err(Error::Busy);
        }
        answers.insert(
            request.to_owned(),
            Answer {
                consumer,
                lifetime,
                #[cfg(feature = "host")]
                recorder: None,
            },
        );
        drop(answers);
        Ok(())
    }

    pub(super) fn refuse(&self, command: &Command, consumer: Uuid, error: &Error) {
        self.tell(consumer, answer(command, Err(error)));
    }

    pub(super) fn tell(&self, consumer: Uuid, value: Value) {
        match self.event(value) {
            Ok(mut event) => {
                event.recipient = Some(consumer);
                self.send_event(event);
            }
            Err(error) => tracing::error!(%error, "invalid runtime event"),
        }
    }

    pub(super) fn prune_answers(&mut self) {
        self.answers()
            .retain(|_, answer| !answer.lifetime.is_cancelled());
        self.visible
            .retain(|_, shown| !shown.lifetime.is_cancelled());
    }

    pub(super) fn error(&self, command: &Command, error: &Error) {
        let error = match error {
            Error::Stopped => &Error::NotFound,
            error => error,
        };
        self.emit(answer(command, Err(error)));
    }

    pub(super) fn result(&self, command: &Command) {
        self.emit(answer(command, Ok(())));
    }

    pub(super) fn finish(&self, command: &Command) {
        self.lane.ended(command.request_id());
        if self.answers().contains_key(command.request_id()) {
            self.result(command);
        }
    }

    pub(super) fn ready_event(&self) -> Value {
        json!({"type":"system.ready", "protocolVersion":crate::protocol::VERSION, "host":self.host,
            "awaySeconds":crate::protocol::PRESENCE_AWAY_SECONDS})
    }

    pub(super) fn snapshot_events(&self) -> Result<Vec<Event>> {
        let mut events = Vec::new();
        for value in [
            self.ready_event(),
            self.auth_event(),
            self.connection_event(),
        ] {
            events.push(self.event(value)?);
        }
        events.push(self.listing(self.entries()).event());
        events.push(self.event(self.dosi.snapshot())?);
        #[cfg(feature = "host")]
        events.push(self.event(self.meeting_state())?);
        #[cfg(feature = "talk")]
        if let Some(state) = self.talk.snapshot() {
            events.push(self.event(state)?);
        }
        events.push(self.dosi_canvases_event(self.dosi_canvases().into_iter().cloned().collect()));
        events.push(self.event(self.power_event())?);
        events.push(self.event(self.notes_state())?);
        events.push(self.event(self.speech.state())?);
        for value in self.cached_events.values() {
            events.push(self.event(value.clone())?);
        }
        Ok(events)
    }
}

//! Events to the clients, and who waits for which answer.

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
    match (area, command.session_id(), command.project_id()) {
        ("project", _, Some(project)) => value["projectId"] = json!(project),
        ("chat", ..) | (_, None, _) => {}
        (_, Some(session), _) => value["sessionId"] = json!(session),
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

    pub(super) fn emit(&mut self, value: Value) {
        let mut event = match self.event(value) {
            Ok(event) => event,
            Err(error) => return tracing::error!(%error, "invalid runtime event"),
        };
        if let Some(request) = event.event.request_id() {
            let last = event.event.is_answer();
            if last {
                self.lane.ended(request);
            }
            let Some(consumer) = self.answers.get(request).map(|answer| answer.consumer) else {
                return tracing::debug!(
                    kind = event.event.kind(),
                    "an answer for a client that left was dropped"
                );
            };
            if last {
                self.answers.remove(request);
            }
            event.recipient = Some(consumer);
        }
        let of_the_desktop = matches!(
            &event.event,
            crate::EventBody::CanvasResult {
                answer: crate::canvas::CanvasAnswer::DesktopTool { .. }
                    | crate::canvas::CanvasAnswer::Desktop { .. },
                ..
            }
        );
        if !of_the_desktop {
            self.send_event(event);
        } else if let Some(queue) = event.recipient.and_then(|id| self.direct.get(&id)) {
            drop(queue.try_send(event));
        }
    }

    pub(super) fn send_event(&mut self, event: Event) {
        self.send_waiting_list();
        drop(self.events.send(event));
    }

    pub(super) fn send_waiting_list(&mut self) {
        self.send_list(catalog::Catalog::take);
    }

    pub(super) fn send_list(
        &mut self,
        list: impl FnOnce(&mut catalog::Catalog, tokio::time::Instant) -> Option<Event>,
    ) {
        let list = list(&mut self.catalog, tokio::time::Instant::now());
        if let Some(list) = list {
            drop(self.events.send(list));
        }
    }

    pub(super) fn expect_answer(
        &mut self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        let request = command.request_id();
        let answers = &mut self.answers;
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
        Ok(())
    }

    pub(super) fn refuse(&mut self, command: &Command, consumer: Uuid, error: &Error) {
        self.tell(consumer, answer(command, Err(error)));
    }

    pub(super) fn tell(&mut self, consumer: Uuid, value: Value) {
        match self.event(value) {
            Ok(mut event) => {
                event.recipient = Some(consumer);
                self.send_event(event);
            }
            Err(error) => tracing::error!(%error, "invalid runtime event"),
        }
    }

    pub(super) fn prune_answers(&mut self) {
        self.answers
            .retain(|_, answer| !answer.lifetime.is_cancelled());
        self.visible
            .retain(|_, shown| !shown.lifetime.is_cancelled());
    }

    pub(super) fn error(&mut self, command: &Command, error: &Error) {
        let error = match error {
            Error::Stopped => &Error::NotFound,
            error => error,
        };
        self.emit(answer(command, Err(error)));
    }

    pub(super) fn result(&mut self, command: &Command) {
        self.emit(answer(command, Ok(())));
    }

    /// Answers a command that worked, with the fields of the object `fields`.
    pub(super) fn result_with(&mut self, command: &Command, fields: Value) {
        let mut value = answer(command, Ok(()));
        if let (Some(value), Value::Object(fields)) = (value.as_object_mut(), fields) {
            value.extend(fields);
        }
        self.emit(value);
    }

    pub(super) fn finish(&mut self, command: &Command) {
        self.lane.ended(command.request_id());
        if self.answers.contains_key(command.request_id()) {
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
        for value in self.events_here() {
            events.push(self.event(value)?);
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

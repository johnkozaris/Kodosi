//! Events to the clients, and who waits for which answer.

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, catalog};
use crate::{
    Command, Error, Event, EventBody, Result,
    canvas::CanvasAnswer,
    protocol::{ErrorCause, PRESENCE_AWAY_SECONDS, Reply, VERSION},
};

pub(super) struct Answer {
    pub(super) consumer: Uuid,
    pub(super) lifetime: CancellationToken,
    #[cfg(feature = "host")]
    pub(super) recorder: Option<Uuid>,
}

fn failed(command: &Command, error: &Error) -> EventBody {
    let cause = cause(command, error);
    EventBody::failed(
        command.request_id(),
        command.operation(),
        error.text(),
        cause,
    )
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
    pub(super) fn event(&self, event: EventBody) -> Event {
        Event::new(self.scope.user.clone(), self.scope.epoch, event)
    }

    pub(super) fn emit(&mut self, event: EventBody) {
        let mut event = self.event(event);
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
            EventBody::CommandResult {
                reply: Reply::CanvasDesktop { .. }
                    | Reply::CanvasAnswer {
                        answer: CanvasAnswer::Desktop { .. }
                    },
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
        self.tell(consumer, failed(command, error));
    }

    pub(super) fn tell(&mut self, consumer: Uuid, event: EventBody) {
        let mut event = self.event(event);
        event.recipient = Some(consumer);
        self.send_event(event);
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
        self.emit(failed(command, error));
    }

    pub(super) fn result(&mut self, command: &Command) {
        self.emit(EventBody::done(command.request_id(), command.operation()));
    }

    /// Answers a command that worked and brought something back.
    pub(super) fn reply(&mut self, command: &Command, reply: Reply) {
        debug_assert_eq!(reply.kind(), command.operation());
        self.emit(EventBody::CommandResult {
            request_id: command.request_id().to_owned(),
            reply,
        });
    }

    pub(super) fn finish(&mut self, command: &Command, reply: Option<Reply>) {
        self.lane.ended(command.request_id());
        if self.answers.contains_key(command.request_id()) {
            match reply {
                Some(reply) => self.reply(command, reply),
                None => self.result(command),
            }
        }
    }

    pub(super) const fn ready_event(&self) -> EventBody {
        EventBody::SystemReady {
            protocol_version: VERSION,
            host: self.host,
            away_seconds: PRESENCE_AWAY_SECONDS,
        }
    }

    /// All that an app which starts now has to know.
    pub(super) fn snapshot_events(&self) -> Vec<Event> {
        let start = [
            self.ready_event(),
            self.auth_event(),
            self.connection_event(),
        ];
        let state = [self.power_event(), self.notes_state(), self.speech.state()];
        let mut events = Vec::from(start.map(|event| self.event(event)));
        events.push(self.listing(self.entries()).event());
        events.push(self.event(self.dosi_snapshot()));
        events.extend(self.events_here().map(|event| self.event(event)));
        events.push(self.event(EventBody::DosiCanvases {
            canvases: self.dosi_canvases(),
        }));
        events.extend(state.map(|event| self.event(event)));
        events.extend(self.lists.values().map(|list| self.event(list.clone())));
        events
    }
}

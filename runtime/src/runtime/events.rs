//! Events to the clients, and who waits for which answer.

use uuid::Uuid;

use super::{Runtime, catalog};
use crate::{
    Command, Error, Event, EventBody,
    canvas::CanvasAnswer,
    protocol::{ErrorCause, PRESENCE_AWAY_SECONDS, Reply, VERSION},
};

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
            Command::ChatSend { .. }
            | Command::ChatPrompt { .. }
            | Command::DosiSend { .. }
            | Command::Paste { .. },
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

impl Runtime {
    pub(super) fn event(&self, event: EventBody) -> Event {
        Event::new(self.scope.user.clone(), self.scope.epoch, event)
    }

    pub(super) fn emit(&mut self, event: EventBody) {
        let mut event = self.event(event);
        if let Some(request) = event.event.request_id() {
            let last = event.event.is_answer();
            if last {
                self.sharing.lane.ended(request);
            }
            let Some(asker) = self.clients.asker(request, last) else {
                return tracing::debug!(
                    kind = event.event.kind(),
                    "an answer for a client that left was dropped"
                );
            };
            event.recipient = Some(asker);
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
        if of_the_desktop {
            self.clients.send_directly(event);
        } else {
            self.send_event(event);
        }
    }

    pub(super) fn send_event(&mut self, event: Event) {
        self.send_waiting_list();
        self.clients.send(event);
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
            self.clients.send(list);
        }
    }

    pub(super) fn refuse(&mut self, command: &Command, client: Uuid, error: &Error) {
        self.tell(client, failed(command, error));
    }

    pub(super) fn tell(&mut self, client: Uuid, event: EventBody) {
        let mut event = self.event(event);
        event.recipient = Some(client);
        self.send_event(event);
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
        self.sharing.lane.ended(command.request_id());
        if self.clients.awaits_answer(command.request_id()) {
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
            EventBody::Account {
                state: self.account_state(),
            },
            self.connection_event(),
        ];
        let state = [self.power_event(), self.notes_state(), self.speech.state()];
        let mut events = Vec::from(start.map(|event| self.event(event)));
        events.push(self.listing(self.entries()).event());
        events.push(self.event(EventBody::DosiStatus {
            dosi: self.dosi.status(),
        }));
        events.push(self.event(self.dosi_snapshot()));
        events.extend(self.events_here().map(|event| self.event(event)));
        events.push(self.event(EventBody::DosiCanvases {
            canvases: self.dosi_canvases(),
        }));
        events.extend(state.map(|event| self.event(event)));
        events.push(self.event(self.wakes.hosts_event()));
        events.extend(self.lists.all().map(|list| self.event(list.clone())));
        events
    }
}

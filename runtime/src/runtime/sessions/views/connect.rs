//! How a view gets the connection to its session, keeps it and tries again.

use std::{collections::HashMap, sync::Arc};

use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Link, Opening, Phase, View};
use crate::runtime::Runtime;
use crate::{
    Command, Error, Result,
    network::{self, RemoteConnection, STABLE_CONNECTION},
    runtime::{Client, sessions::attention::Shown},
    terminal::RemoteTerminal,
    text::Text,
};

const MAX_WAITING: usize = 32;
const RECONNECT_PACE: Duration = Duration::from_millis(100);

impl Runtime {
    pub(in crate::runtime) fn open_view(
        &mut self,
        id: Uuid,
        command: &Command,
        client: &Client,
    ) -> Result<()> {
        if self.here.serves(&id) {
            self.result(command);
            return Ok(());
        }
        let run = self.remotes.run(id);
        let fresh = self.views.join(id, run, client)?;
        let known = self
            .views
            .get(id)
            .is_some_and(|view| view.incarnation.is_some());
        if known && !self.views.shows(id) {
            self.result(command);
        } else if let Err(error) = self.start_open(id, Some(command)) {
            if fresh {
                self.release_view(id, client.id);
            }
            return Err(error);
        }
        Ok(())
    }

    /// Keeps a session of another computer connected for the runtime itself, as long as the client is there.
    pub(in crate::runtime) fn keep_connected(&mut self, id: Uuid, client: &Client) -> Result<()> {
        if !self.here.serves(&id) {
            self.clients.know(client);
            if self.views.join(id, self.remotes.run(id), client)? {
                self.connect(id);
            }
        }
        Ok(())
    }

    pub(in crate::runtime) fn release_view(&mut self, id: Uuid, client: Uuid) {
        if let Some(view) = self.views.open.get_mut(&id) {
            view.clients.remove(&client);
            self.settle_view(id);
        }
    }

    fn settle_view(&mut self, id: Uuid) {
        if let Some(waiting) = self.views.settle(id) {
            self.publish_catalog();
            for command in waiting {
                self.result(&command);
            }
        }
    }

    pub(in crate::runtime) fn views_lost_clients(&mut self) {
        for id in self.views.clients_left() {
            self.settle_view(id);
        }
    }

    pub(in crate::runtime) fn forget_view(&mut self, id: Uuid) {
        for command in self.views.remove(id) {
            self.error(&command, &Error::Stale);
        }
    }

    pub(in crate::runtime) fn forget_views(&mut self) {
        for id in self.views.open.keys().copied().collect::<Vec<_>>() {
            self.forget_view(id);
        }
    }

    pub(in crate::runtime) fn forget_outdated_views(&mut self, current: &HashMap<Uuid, Uuid>) {
        for id in self.views.outdated(current) {
            self.forget_view(id);
        }
    }

    pub(in crate::runtime) fn action_finished(&mut self, id: Uuid, request: &str) {
        let view = self.views.open.get_mut(&id);
        if view.is_some_and(|view| view.actions.remove(request)) {
            self.settle_view(id);
        }
    }

    pub(in crate::runtime) fn see(&mut self, client: Uuid, shown: Shown) {
        for id in self.views.see(client, shown) {
            self.connect(id);
        }
        self.publish_catalog();
        self.attend();
    }

    pub(in crate::runtime) fn view_told(&mut self, id: Uuid, change: impl FnOnce(&mut View)) {
        if let Some(view) = self.views.open.get_mut(&id) {
            change(view);
            self.publish_catalog();
        }
    }

    /// Says whether the session told about itself before over the connection that it has now.
    pub(in crate::runtime) fn view_heard(&mut self, id: Uuid) -> bool {
        let view = self.views.open.get_mut(&id);
        view.is_some_and(View::hears_again)
    }

    fn connect(&mut self, id: Uuid) {
        if self.start_open(id, None).is_err()
            && let Some(view) = self.views.open.get_mut(&id)
        {
            view.failed();
        }
    }

    pub(in crate::runtime) fn open_for_action(
        &mut self,
        id: Uuid,
        command: &Command,
    ) -> Result<()> {
        self.start_open(id, Some(command))
    }

    /// Somebody asks for the session with a command. Without one Kodosi tries by itself.
    fn start_open(&mut self, id: Uuid, command: Option<&Command>) -> Result<()> {
        if let Some(view) = self.views.open.get_mut(&id) {
            if let Phase::Opening(opening) = &mut view.phase {
                if let Some(command) = command {
                    if opening.commands.len() >= MAX_WAITING {
                        return Err(Error::Busy);
                    }
                    opening.commands.push(command.clone());
                    // From now on somebody waits for this try.
                    if opening.commands.len() == 1 {
                        self.publish_catalog();
                    }
                }
                return Ok(());
            }
            if view.streaming().is_some() {
                if let Some(command) = command {
                    self.result(command);
                }
                return Ok(());
            }
        }
        if !self.remotes.is_online(id) {
            if let Some(command) = command {
                if !matches!(command, Command::OpenRemote { .. }) {
                    return Err(self.remotes.offline(id));
                }
                self.result(command);
            }
            if let Some(view) = self.views.open.get_mut(&id)
                && !matches!(view.phase, Phase::Opening(_))
            {
                view.phase = Phase::Waiting(Instant::now());
            }
            return Ok(());
        }
        self.job_capacity()?;
        let attempt = Uuid::now_v7();
        let cancellation = CancellationToken::new();
        let run = self.remotes.run(id);
        self.start_from_known(id);
        let view = self.views.reserve(id, run)?;
        view.phase = Phase::Opening(Opening {
            attempt,
            cancellation: cancellation.clone(),
            commands: command.into_iter().cloned().collect(),
            handing_off: false,
        });
        let typing = Arc::clone(&view.typing);
        self.publish_catalog();
        self.ask_server(
            move |network| async move {
                let connecting = network.connect_remote(id, typing);
                let connected = cancellation.run_until_cancelled(connecting).await;
                connected.ok_or(network::Error::Stale)?
            },
            move |runtime, result| {
                runtime.connected(id, attempt, result.map_err(Error::from));
            },
        );
        Ok(())
    }

    pub(in crate::runtime) fn connected(
        &mut self,
        id: Uuid,
        attempt: Uuid,
        result: Result<RemoteConnection>,
    ) {
        let Some(view) = self.views.open.get_mut(&id) else {
            return;
        };
        let Phase::Opening(opening) = &mut view.phase else {
            return;
        };
        if opening.attempt != attempt || opening.handing_off {
            return;
        }
        let connection = match result {
            Ok(connection) => connection,
            Err(error) => return self.connection_failed(id, error),
        };
        let incarnation = connection.session.incarnation_id;
        if connection.session.id != id
            || view
                .incarnation
                .is_some_and(|expected| expected != incarnation)
        {
            self.connection_failed(id, Error::Stale);
            self.refresh(Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            });
            return;
        }
        view.incarnation = Some(incarnation);
        if let Some(session) = view.session.as_ref().filter(|session| !session.is_closed()) {
            // Admission is not a successful handoff. Keep the attempt until the session's
            // task reports that it has installed the replacement transport.
            if session.resume(connection) {
                opening.handing_off = true;
            } else {
                self.connection_failed(id, Error::Busy);
            }
            return;
        }
        self.remotes.meet(&connection.session);
        view.session = Some(RemoteTerminal::spawn(connection, self.changes.clone()));
        view.linked(Link::Open);
        self.opened(id);
    }

    pub(in crate::runtime) fn remote_resumed(&mut self, id: Uuid) {
        let Some(view) = self.views.open.get_mut(&id) else {
            return;
        };
        view.linked(Link::Open);
        if view.opening().is_some_and(|opening| opening.handing_off) {
            self.opened(id);
        }
    }

    fn opened(&mut self, id: Uuid) {
        let Some(view) = self.views.open.get_mut(&id) else {
            return;
        };
        let commands = view.finish_open();
        view.phase = Phase::Active(Instant::now());
        view.failure.worked();
        view.problem = None;
        self.follow_window_anew(id);
        self.publish_catalog();
        for command in commands {
            if matches!(command, Command::OpenRemote { .. }) {
                self.result(&command);
            } else if let Err(error) = self.apply(&command) {
                self.error(&command, &error);
            }
        }
        self.settle_view(id);
    }

    fn connection_failed(&mut self, id: Uuid, error: Error) {
        let Some(view) = self.views.open.get_mut(&id) else {
            return;
        };
        if view.failure.new_failure(&error) {
            tracing::warn!(%id, %error, "remote terminal connection failed");
        }
        let commands = view.finish_open();
        let blocked = matches!(error, Error::Invalid(_) | Error::Refused(_));
        if blocked {
            view.disconnect();
            view.phase = Phase::Blocked;
        } else {
            view.failed();
        }
        let kept = view.session().is_some();
        let online = self.remotes.is_online(id);
        if !kept && let Some(view) = self.views.open.get_mut(&id) {
            view.problem = (blocked || online).then(|| error.text());
        }
        self.publish_catalog();
        let error = if blocked || online {
            error
        } else {
            self.remotes.offline(id)
        };
        for command in commands {
            if !blocked && !online && matches!(command, Command::OpenRemote { .. }) {
                self.result(&command);
            } else {
                self.error(&command, &error);
            }
        }
        self.settle_view(id);
    }

    pub(in crate::runtime) fn remote_lost(&mut self, id: Uuid, reason: Text, interrupted: bool) {
        tracing::warn!(%id, %reason, interrupted, "remote terminal connection lost");
        let ends = !interrupted;
        if ends
            && self
                .views
                .get(id)
                .is_some_and(|view| view.typing.is_unconfirmed())
        {
            self.note_input_failure(id, true);
        }
        let Some(view) = self.views.open.get_mut(&id) else {
            return;
        };
        let began = view.late.unwrap_or_else(Instant::now);
        view.linked(Link::Lost(began));
        if !interrupted || view.clients.is_empty() {
            view.disconnect();
            // The session's task reports interruptions in order. A lost transport before
            // the resume receipt still belongs to the old connection.
            if view.opening().is_some_and(|opening| opening.handing_off) {
                self.connection_failed(id, Error::Text(reason));
                return;
            }
        }
        if let Phase::Active(since) = view.phase {
            if since.elapsed() >= STABLE_CONNECTION {
                view.failures = 0;
            } else {
                view.failures = view.failures.saturating_add(1);
            }
            view.wait();
        }
        let kept = view.session().is_some();
        let online = self.remotes.is_online(id);
        if let Some(view) = self.views.open.get_mut(&id) {
            view.problem = (!kept && online).then_some(reason);
        }
        self.publish_catalog();
    }

    pub(in crate::runtime) fn remote_paused(&mut self, id: Uuid) {
        self.view_told(id, |view| view.linked(Link::Paused));
        if self.views.due(id) {
            self.connect(id);
        }
    }

    pub(in crate::runtime) fn remote_wanted(&mut self, id: Uuid) {
        if self.views.get(id).is_some_and(View::due) {
            self.connect(id);
        }
    }

    pub(in crate::runtime) fn reconnect_views(&mut self) {
        let now = Instant::now();
        if now < self.views.next_reconnects {
            return;
        }
        let connects = self.network.link().connects();
        self.views.server_connected(connects);
        let ids = self
            .waiting_views()
            .filter(|(_, next)| *next <= now)
            .map(|(id, _)| id)
            .take(4)
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            self.views.next_reconnects = now + RECONNECT_PACE;
        }
        for id in ids {
            self.connect(id);
        }
    }

    pub(in crate::runtime) fn reconnect_due(&self) -> Option<Instant> {
        if self.network.link().connects() != self.views.link_connects {
            return Some(self.views.next_reconnects);
        }
        self.waiting_views()
            .map(|(_, next)| next)
            .min()
            .map(|next| next.max(self.views.next_reconnects))
    }

    fn waiting_views(&self) -> impl Iterator<Item = (Uuid, Instant)> {
        let background = self.network.link().in_background();
        self.views
            .waiting(move |id| !background && self.remotes.is_online(id))
    }
}

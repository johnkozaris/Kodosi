use std::collections::{HashMap, HashSet};
use tokio::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{MAX_SESSIONS, Runtime, attention::Shown, completion::Completion};
use crate::{
    Command, Error, Result,
    network::{RemoteConnection, RemoteLoss, STABLE_CONNECTION},
    protocol::ConnectionState,
    terminal::RemoteTerminal,
};

const MAX_WAITING: usize = 32;
const MAX_CONSUMERS: usize = 64;
const RECONNECT_PACE: Duration = Duration::from_millis(100);

// A view outlives a transport outage, but never a replacement terminal.
// The runtime actor serializes transitions. A hidden surface still owns its
// last screen, while a standalone command only owns its outstanding work.
#[derive(Default)]
pub(super) struct View {
    incarnation: Option<Uuid>,
    owners: HashMap<Uuid, CancellationToken>,
    actions: HashSet<String>,
    terminal: Option<RemoteTerminal>,
    phase: Phase,
    failures: u32,
    failure: crate::diagnostics::Repeats,
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Opening(Opening),
    Active(Instant),
    Waiting(Instant),
    Blocked,
}

struct Opening {
    attempt: Uuid,
    cancellation: CancellationToken,
    commands: Vec<Command>,
    handing_off: bool,
}

impl View {
    pub(super) fn instance(&self) -> Option<Uuid> {
        self.terminal.as_ref().map(|terminal| terminal.instance_id)
    }

    #[cfg(test)]
    pub(super) fn attempt(&self) -> Option<(Uuid, CancellationToken)> {
        self.opening()
            .map(|opening| (opening.attempt, opening.cancellation.clone()))
    }

    fn terminal(&self) -> Option<&RemoteTerminal> {
        self.terminal
            .as_ref()
            .filter(|terminal| !terminal.is_closed())
    }

    fn opening(&self) -> Option<&Opening> {
        match &self.phase {
            Phase::Opening(opening) => Some(opening),
            _ => None,
        }
    }

    fn finish_open(&mut self) -> Vec<Command> {
        if let Phase::Opening(opening) = std::mem::take(&mut self.phase) {
            opening.cancellation.cancel();
            return opening.commands;
        }
        Vec::new()
    }

    fn shown(&self, id: Uuid, visible: &HashMap<Uuid, Shown>) -> bool {
        let key = id.to_string();
        self.owners.iter().any(|(consumer, lifetime)| {
            !lifetime.is_cancelled()
                && visible
                    .get(consumer)
                    .is_none_or(|shown| shown.ids.contains(&key))
        })
    }

    fn busy(&self) -> bool {
        !self.actions.is_empty()
            || self.opening().is_some_and(|opening| {
                opening
                    .commands
                    .iter()
                    .any(|command| !matches!(command, Command::OpenRemote { .. }))
            })
    }

    fn due(&self) -> bool {
        matches!(self.phase, Phase::Idle | Phase::Active(_))
            && self.terminal().is_none_or(RemoteTerminal::is_paused)
    }

    fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
        self.wait();
    }

    fn wait(&mut self) {
        let delay = crate::network::stagger(Duration::from_millis(250 << self.failures.min(7)));
        self.phase = Phase::Waiting(Instant::now() + delay);
    }

    fn retry_now(&mut self) {
        if let Phase::Waiting(next) = &mut self.phase {
            *next = Instant::now();
            self.failures = 0;
        }
    }

    fn disconnect(&mut self) {
        if let Some(terminal) = self.terminal.take() {
            terminal.disconnect();
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.disconnect();
        if let Phase::Opening(opening) = &self.phase {
            opening.cancellation.cancel();
        }
    }
}

impl Runtime {
    pub(super) fn remote(&self, id: Uuid) -> Option<&RemoteTerminal> {
        self.views.get(&id)?.terminal()
    }

    pub(super) fn streams(&self, id: Uuid) -> bool {
        self.remote(id)
            .is_some_and(|terminal| !terminal.is_interrupted())
    }

    pub(super) fn current(&self, id: Uuid, incarnation: Uuid, instance_id: Uuid) -> bool {
        self.views
            .get(&id)
            .and_then(|view| view.terminal.as_ref())
            .is_some_and(|terminal| {
                terminal.incarnation_id == incarnation && terminal.instance_id == instance_id
            })
    }

    pub(super) fn remote_state(&self, id: Uuid) -> ConnectionState {
        let Some(view) = self.views.get(&id) else {
            return ConnectionState::Offline;
        };
        if view.terminal().is_some() {
            return ConnectionState::Connected;
        }
        match view.phase {
            Phase::Opening(_) => ConnectionState::Connecting,
            Phase::Blocked => ConnectionState::Blocked,
            _ => ConnectionState::Offline,
        }
    }

    pub(super) fn route(&self, id: Uuid) -> (bool, bool) {
        self.remote(id)
            .filter(|terminal| !terminal.is_interrupted())
            .map_or((false, false), RemoteTerminal::route)
    }

    pub(super) fn recovering(&self, id: Uuid) -> bool {
        let Some(view) = self.views.get(&id) else {
            return false;
        };
        view.terminal().is_some_and(|terminal| {
            terminal.is_interrupted() && !(terminal.is_paused() && view.opening().is_some())
        }) && view.shown(id, &self.visible)
    }

    fn reserve_view(
        views: &mut HashMap<Uuid, View>,
        id: Uuid,
        incarnation: Option<Uuid>,
    ) -> Result<&mut View> {
        if views.len() >= MAX_SESSIONS && !views.contains_key(&id) {
            return Err(Error::Busy);
        }
        let view = views.entry(id).or_default();
        view.incarnation = view.incarnation.or(incarnation);
        Ok(view)
    }

    pub(super) fn open_view(
        &mut self,
        id: Uuid,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        if self.serves(&id) {
            self.result(command);
            return Ok(());
        }
        let view = Self::reserve_view(
            &mut self.views,
            id,
            self.listed.get(&id).map(|listed| listed.incarnation_id),
        )?;
        view.owners.retain(|_, token| !token.is_cancelled());
        if view.owners.len() >= MAX_CONSUMERS && !view.owners.contains_key(&consumer) {
            return Err(Error::Busy);
        }
        let fresh = view.owners.insert(consumer, lifetime).is_none();
        let shown = view.shown(id, &self.visible);
        if let Some(terminal) = view.terminal() {
            terminal.show(shown || view.busy());
        }
        if !shown && view.incarnation.is_some() {
            self.result(command);
        } else if let Err(error) = self.start_open(id, Some(command)) {
            if fresh {
                self.release_view(id, consumer);
            }
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn release_view(&mut self, id: Uuid, consumer: Uuid) {
        if let Some(view) = self.views.get_mut(&id) {
            view.owners.remove(&consumer);
            self.release_if_idle(id);
        }
    }

    fn release_if_idle(&mut self, id: Uuid) {
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if view.owners.is_empty() && !view.busy() {
            let waiting = self.retire_view(id);
            let status = self.remote_status(id, self.host_online(id));
            if let Some(entry) = self.remotes.get_mut(&id) {
                entry.connection_state = ConnectionState::Offline;
                entry.connected_users.clear();
                entry.direct = false;
                entry.stalled = false;
                entry.status = status;
            }
            self.show_shared_status(id);
            self.publish_catalog();
            for command in waiting {
                self.result(&command);
            }
        } else if let Some(terminal) = view.terminal() {
            terminal.show(view.busy() || view.shown(id, &self.visible));
        }
    }

    pub(super) fn prune_views(&mut self) {
        let changed = self
            .views
            .iter_mut()
            .filter_map(|(id, view)| {
                let before = view.owners.len();
                view.owners.retain(|_, token| !token.is_cancelled());
                (before != view.owners.len()).then_some(*id)
            })
            .collect::<Vec<_>>();
        for id in changed {
            self.release_if_idle(id);
        }
    }

    fn retire_view(&mut self, id: Uuid) -> Vec<Command> {
        self.views
            .remove(&id)
            .map_or_else(Vec::new, |mut view| view.finish_open())
    }

    pub(super) fn forget_view(&mut self, id: Uuid) {
        for command in self.retire_view(id) {
            self.error(&command, &Error::Stale);
        }
    }

    pub(super) fn reconcile_views(&mut self, desired: &HashMap<Uuid, Uuid>) {
        let retired = self
            .views
            .iter_mut()
            .filter_map(|(&id, view)| {
                // A request from a link may precede the first listing. Once known, the
                // identity is fixed for the entire lifetime of this view.
                match desired.get(&id) {
                    Some(&current) if *view.incarnation.get_or_insert(current) == current => None,
                    _ => Some(id),
                }
            })
            .collect::<Vec<_>>();
        for id in retired {
            self.forget_view(id);
        }
    }

    pub(super) fn hold_action(&mut self, id: Uuid, command: &Command) {
        if let Some(view) = self.views.get_mut(&id) {
            view.actions.insert(command.request_id().to_owned());
        }
    }

    pub(super) fn action_finished(&mut self, id: Uuid, request: &str) {
        if self
            .views
            .get_mut(&id)
            .is_some_and(|view| view.actions.remove(request))
        {
            self.release_if_idle(id);
        }
    }

    pub(super) fn see(&mut self, consumer: Uuid, shown: Shown) {
        self.visible.insert(consumer, shown);
        let mut due = Vec::new();
        let mut changed = false;
        for (&id, view) in &self.views {
            if !view.owners.contains_key(&consumer) {
                continue;
            }
            let shown = view.shown(id, &self.visible);
            if let Some(terminal) = view.terminal() {
                terminal.show(shown || view.busy());
                if terminal.is_interrupted() {
                    let status = self.remote_status(id, self.host_online(id));
                    if let Some(entry) = self.remotes.get_mut(&id)
                        && entry.status != status
                    {
                        entry.status = status;
                        changed = true;
                    }
                }
            }
            if shown && view.due() {
                due.push(id);
            }
        }
        for id in due {
            self.connect(id);
        }
        if changed {
            self.publish_catalog();
        }
        self.attend();
    }

    pub(super) fn connect(&mut self, id: Uuid) {
        if self.start_open(id, None).is_err()
            && let Some(view) = self.views.get_mut(&id)
        {
            view.failed();
        }
    }

    pub(super) fn open_for_action(&mut self, id: Uuid, command: &Command) -> Result<()> {
        self.start_open(id, Some(command))
    }

    fn start_open(&mut self, id: Uuid, command: Option<&Command>) -> Result<()> {
        if let Some(view) = self.views.get_mut(&id) {
            if let Phase::Opening(opening) = &mut view.phase {
                if let Some(command) = command {
                    if opening.commands.len() >= MAX_WAITING {
                        return Err(Error::Busy);
                    }
                    opening.commands.push(command.clone());
                }
                return Ok(());
            }
            if view
                .terminal()
                .is_some_and(|terminal| !terminal.is_interrupted())
            {
                if let Some(command) = command {
                    self.result(command);
                }
                return Ok(());
            }
        }
        if !self.host_online(id) {
            if let Some(command) = command {
                if !matches!(command, Command::OpenRemote { .. }) {
                    return Err(self.offline(id));
                }
                self.result(command);
            }
            if let Some(view) = self.views.get_mut(&id)
                && !matches!(view.phase, Phase::Opening(_))
            {
                view.phase = Phase::Waiting(Instant::now());
            }
            return Ok(());
        }
        self.job_capacity()?;
        let attempt = Uuid::now_v7();
        let cancellation = CancellationToken::new();
        let view = Self::reserve_view(
            &mut self.views,
            id,
            self.listed.get(&id).map(|listed| listed.incarnation_id),
        )?;
        view.phase = Phase::Opening(Opening {
            attempt,
            cancellation: cancellation.clone(),
            commands: command.into_iter().cloned().collect(),
            handing_off: false,
        });
        let keeps_screen = view.terminal().is_some();
        if let Some(entry) = self.remotes.get_mut(&id) {
            if !keeps_screen {
                entry.connection_state = ConnectionState::Connecting;
            }
            entry.message = None;
        }
        self.publish_catalog();
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.spawn(async move {
            let result = if network.generation() == generation {
                tokio::select! {
                    () = cancellation.cancelled() => Err(Error::Stale),
                    result = network.connect_remote(id) => result.map_err(Error::from),
                }
            } else {
                Err(Error::Stale)
            };
            Completion::Connected {
                id,
                attempt,
                result,
            }
        });
        Ok(())
    }

    pub(super) fn connected(
        &mut self,
        id: Uuid,
        attempt: Uuid,
        result: Result<RemoteConnection>,
        current: bool,
    ) {
        let Some(view) = self.views.get_mut(&id) else {
            return;
        };
        let Phase::Opening(opening) = &mut view.phase else {
            return;
        };
        if !current || opening.attempt != attempt || opening.handing_off {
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
        if let Some(terminal) = view
            .terminal
            .as_ref()
            .filter(|terminal| !terminal.is_closed())
        {
            // Admission is not a successful handoff. Keep the attempt until this
            // actor reports that it has installed the replacement transport.
            if terminal.resume(connection) {
                opening.handing_off = true;
            } else {
                self.connection_failed(id, Error::Busy);
            }
            return;
        }
        let session = self
            .listed
            .get(&id)
            .cloned()
            .unwrap_or_else(|| connection.session.clone());
        view.terminal = Some(RemoteTerminal::spawn(connection, self.changes.clone()));
        let entry = self.remote_entry(session);
        self.remotes.insert(id, entry);
        self.opened(id);
    }

    pub(super) fn remote_resumed(&mut self, id: Uuid, incarnation: Uuid, instance_id: Uuid) {
        if self.current(id, incarnation, instance_id)
            && self.views[&id]
                .opening()
                .is_some_and(|opening| opening.handing_off)
        {
            self.opened(id);
        }
    }

    fn opened(&mut self, id: Uuid) {
        let Some(view) = self.views.get_mut(&id) else {
            return;
        };
        let commands = view.finish_open();
        view.phase = Phase::Active(Instant::now());
        view.failure.worked();
        let status = self.remote_status(id, self.host_online(id));
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.connection_state = ConnectionState::Connected;
            entry.status = status;
            entry.stalled = false;
            entry.direct = false;
            entry.message = None;
        }
        self.publish_catalog();
        for command in commands {
            if matches!(command, Command::OpenRemote { .. }) {
                self.result(&command);
            } else if let Err(error) = self.apply(&command) {
                self.error(&command, &error);
            }
        }
        self.release_if_idle(id);
    }

    fn connection_failed(&mut self, id: Uuid, error: Error) {
        let Some(view) = self.views.get_mut(&id) else {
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
        let kept = view.terminal().is_some();
        let online = self.host_online(id);
        let status = self.remote_status(id, online);
        let state = self.remote_state(id);
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.status = status;
            entry.connection_state = state;
            if !kept {
                entry.message = (blocked || online).then(|| error.text());
            }
        }
        self.publish_catalog();
        let error = if blocked || online {
            error
        } else {
            self.offline(id)
        };
        for command in commands {
            if !blocked && !online && matches!(command, Command::OpenRemote { .. }) {
                self.result(&command);
            } else {
                self.error(&command, &error);
            }
        }
        self.release_if_idle(id);
    }

    pub(super) fn remote_lost(
        &mut self,
        id: Uuid,
        incarnation: Uuid,
        instance_id: Uuid,
        loss: RemoteLoss,
        interrupted: bool,
    ) {
        if !self.current(id, incarnation, instance_id) {
            return;
        }
        let RemoteLoss {
            reason,
            input_unconfirmed,
        } = loss;
        tracing::warn!(%id, %reason, interrupted, input_unconfirmed, "remote terminal connection lost");
        if input_unconfirmed {
            self.note_input_failure(id, true);
        }
        let Some(view) = self.views.get_mut(&id) else {
            return;
        };
        if !interrupted || view.owners.is_empty() {
            view.disconnect();
            // The actor reports interruptions in order. A lost transport before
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
        let kept = view.terminal().is_some();
        let online = self.host_online(id);
        let status = self.remote_status(id, online);
        let state = self.remote_state(id);
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.connected_users.clear();
            entry.direct = false;
            entry.stalled = false;
            entry.status = status;
            entry.connection_state = state;
            entry.message = (!kept && online).then_some(reason);
        }
        if !kept {
            self.show_shared_status(id);
        }
        self.publish_catalog();
    }

    pub(super) fn remote_paused(&mut self, id: Uuid, incarnation: Uuid, instance_id: Uuid) {
        if !self.current(id, incarnation, instance_id) {
            return;
        }
        if let Some(entry) = self.remotes.get_mut(&id) {
            entry.connected_users.clear();
        }
        self.show_shared_status(id);
        self.publish_catalog();
        let view = &self.views[&id];
        if view.due() && view.shown(id, &self.visible) {
            self.connect(id);
        }
    }

    pub(super) fn remote_wanted(&mut self, id: Uuid, incarnation: Uuid, instance_id: Uuid) {
        if self.current(id, incarnation, instance_id) && self.views[&id].due() {
            self.connect(id);
        }
    }

    pub(super) fn reconnect_now(&mut self, id: Uuid) {
        if let Some(view) = self.views.get_mut(&id) {
            view.retry_now();
        }
    }

    pub(super) fn retry_views_now(&mut self) {
        for view in self.views.values_mut() {
            view.retry_now();
        }
    }

    pub(super) fn reconnect_views(&mut self) {
        let now = Instant::now();
        if now < self.next_reconnects {
            return;
        }
        let connects = self.network.inner.link.connects();
        if connects != self.link_connects {
            self.link_connects = connects;
            for (&id, view) in &mut self.views {
                if view.shown(id, &self.visible) {
                    view.retry_now();
                }
            }
        }
        let ids = self
            .waiting_views()
            .filter(|(_, next)| *next <= now)
            .map(|(id, _)| id)
            .take(4)
            .collect::<Vec<_>>();
        if !ids.is_empty() {
            self.next_reconnects = now + RECONNECT_PACE;
        }
        for id in ids {
            self.connect(id);
        }
    }

    pub(super) fn reconnect_due(&self) -> Option<Instant> {
        if self.network.inner.link.connects() != self.link_connects {
            return Some(self.next_reconnects);
        }
        self.waiting_views()
            .map(|(_, next)| next)
            .min()
            .map(|next| next.max(self.next_reconnects))
    }

    fn waiting_views(&self) -> impl Iterator<Item = (Uuid, Instant)> {
        let background = self.network.inner.link.in_background();
        self.views.iter().filter_map(move |(&id, view)| {
            let Phase::Waiting(next) = view.phase else {
                return None;
            };
            (!background && self.host_online(id) && (view.shown(id, &self.visible) || view.busy()))
                .then_some((id, next))
        })
    }
}

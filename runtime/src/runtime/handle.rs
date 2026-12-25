//! What a client of the runtime holds, and what it can ask of it.

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use serde_json::Value;
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use uuid::Uuid;

use super::{
    Ending, Runtime,
    clients::{Client, Direct},
};
#[cfg(feature = "phone")]
use super::{TalkInput, TalkLine};
use crate::{
    Command, CommandEnvelope, Error, Event, Result,
    steps::Step,
    terminal::{Subscription, TerminalSize, ViewSize, reserve},
};

type Observation = (Vec<Event>, broadcast::Receiver<Event>);

#[derive(Clone)]
pub struct RuntimeHandle {
    pub(super) steps: mpsc::Sender<Step<Runtime>>,
    pub(super) events: broadcast::Sender<Event>,
    pub(super) stopped: watch::Receiver<bool>,
    pub(super) clients: watch::Receiver<usize>,
    pub(super) input_budget: Arc<Semaphore>,
    pub(super) client: Arc<Lease>,
    #[cfg(feature = "phone")]
    pub(super) talk: Arc<TalkLine>,
}

/// The client that a handle belongs to. It leaves with the last copy of its handle.
pub(super) struct Lease(pub(super) Client);

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.lifetime.cancel();
    }
}

impl RuntimeHandle {
    #[cfg(feature = "phone")]
    pub const fn talk_line(&self) -> &Arc<TalkLine> {
        &self.talk
    }

    #[cfg(feature = "phone")]
    pub fn talk(&self, input: TalkInput) -> Result<()> {
        self.step(move |runtime| runtime.talk_input(input))
    }

    /// Hands over a command, or says at once that the runtime has no room for it.
    pub fn try_send(&self, command: CommandEnvelope) -> Result<()> {
        self.step(self.doing(command)?)
    }

    /// Hands over a command as soon as the runtime has room for it.
    pub async fn send(&self, command: CommandEnvelope) -> Result<()> {
        let step = self.doing(command)?;
        let handed = self.steps.send(Box::new(step)).await;
        handed.map_err(|_| Error::Stopped)
    }

    /// Hands over a frame for a pipe of this client, or says at once that the runtime has no room for it.
    pub fn try_send_frame(&self, pipe: Uuid, frame: Bytes) -> Result<()> {
        let client = self.client();
        self.step(move |runtime| runtime.send_frame(client, pipe, frame))
    }

    /// Hands over a frame for a pipe of this client as soon as the runtime has room for it.
    pub async fn send_frame(&self, pipe: Uuid, frame: Bytes) {
        let client = self.client();
        self.step_in_turn(move |runtime| runtime.send_frame(client, pipe, frame))
            .await;
    }

    /// The step that does this command for the client of this handle.
    fn doing(
        &self,
        command: CommandEnvelope,
    ) -> Result<impl FnOnce(&mut Runtime) + Send + 'static> {
        command.command.validate()?;
        if matches!(
            command.command,
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. }
        ) {
            return Err(Error::Invalid(
                "terminal control requires a current subscription".to_owned(),
            ));
        }
        let client = self.client.0.clone();
        Ok(move |runtime: &mut Runtime| {
            if !client.is_gone() {
                runtime.clients.know(&client);
                runtime.command(&command, client);
            }
        })
    }

    /// Admit controls in the caller's order with input. Only waiting for the
    /// terminal's answer belongs on a separate task.
    pub fn terminal_control(
        &self,
        envelope: CommandEnvelope,
        connection: Uuid,
    ) -> impl Future<Output = Result<Option<Value>>> + Send + use<> {
        let command = envelope.command.clone();
        let pending = match command {
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. }
                if !connection.is_nil() =>
            {
                Some(command.validate().and_then(|()| {
                    let (reply, response) = oneshot::channel();
                    self.step(move |runtime| {
                        runtime.terminal_command(&envelope, connection, reply);
                    })?;
                    Ok(response)
                }))
            }
            _ => None,
        };
        async move {
            let result = match pending {
                Some(Ok(response)) => response.await.unwrap_or(Err(Error::Stopped)),
                Some(Err(error)) => Err(error),
                None => {
                    return Err(Error::Invalid(
                        "expected a subscribed terminal control".into(),
                    ));
                }
            };
            Ok(crate::protocol::control_answer(&command, result))
        }
    }

    pub fn client(&self) -> Uuid {
        self.client.0.id
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn local_clients(&self) -> watch::Receiver<usize> {
        self.clients.clone()
    }

    pub async fn observe(&self) -> Result<Observation> {
        let client = self.client.0.clone();
        self.ask_in_turn(move |runtime, reply| {
            drop(reply.send(runtime.observation(&client)));
        })
        .await
    }

    pub async fn direct(&self) -> Result<mpsc::Receiver<Direct>> {
        let client = self.client.0.clone();
        self.ask_in_turn(move |runtime, reply| runtime.join(&client, reply))
            .await
    }

    pub async fn snapshot(&self) -> Result<Vec<Event>> {
        self.ask(|runtime, reply| {
            runtime.send_waiting_list();
            drop(reply.send(runtime.snapshot_events()));
        })
        .await
    }

    pub async fn subscribe_terminal(&self, session_id: Uuid) -> Result<Subscription> {
        self.ask(move |runtime, reply| runtime.subscribe(session_id, reply))
            .await?
    }

    pub async fn watch_video(&self, pipe: Uuid) -> Result<crate::video::VideoWatch> {
        self.ask(move |runtime, reply| runtime.watch_video(pipe, reply))
            .await?
    }

    pub fn input(
        &self,
        session_id: Uuid,
        incarnation_id: Uuid,
        connection_id: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = reserve(&self.input_budget, bytes.len(), 0)?;
        self.step(move |runtime| {
            runtime.input(
                session_id,
                incarnation_id,
                connection_id,
                bytes,
                permit,
                None,
            );
        })
    }

    pub async fn write_input(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = reserve(&self.input_budget, bytes.len(), 0)?;
        let written = self.ask(move |runtime, reply| {
            runtime.input(session, incarnation, connection, bytes, permit, Some(reply));
        });
        tokio::time::timeout(
            crate::network::CONTROL_TIMEOUT + Duration::from_secs(1),
            written,
        )
        .await
        .map_err(|_| {
            Error::Other("Input delivery was not confirmed; do not retry automatically.".into())
        })??
    }

    pub async fn resize(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        let grid =
            TerminalSize::new(rows, cols).map_err(|error| Error::Invalid(error.to_string()))?;
        let size = ViewSize { grid, cell: None };
        self.ask(move |runtime, reply| {
            let target = runtime
                .check_incarnation(session, incarnation)
                .and_then(|()| runtime.job_capacity())
                .and_then(|()| runtime.target(session));
            match target {
                Ok(target) => runtime.pass_on(target.resize(connection, size, true), reply),
                Err(error) => drop(reply.send(Err(error))),
            }
        })
        .await?
    }

    pub async fn stopped(&self) {
        let mut stopped = self.stopped.clone();
        drop(stopped.wait_for(|stopped| *stopped).await);
    }

    pub async fn shutdown(&self) {
        if *self.stopped.borrow() {
            return;
        }
        self.step_in_turn(|runtime| runtime.ending = Some(Ending::Now))
            .await;
        self.stopped().await;
    }

    /// Hands the runtime a step, or says at once that it has no room.
    fn step(&self, step: impl FnOnce(&mut Runtime) + Send + 'static) -> Result<()> {
        if *self.stopped.borrow() {
            return Err(Error::Stopped);
        }
        self.steps
            .try_send(Box::new(step))
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }

    /// Hands the runtime a step as soon as it has room.
    async fn step_in_turn(&self, step: impl FnOnce(&mut Runtime) + Send + 'static) {
        drop(self.steps.send(Box::new(step)).await);
    }

    pub(super) async fn ask<T: Send + 'static>(
        &self,
        step: impl FnOnce(&mut Runtime, oneshot::Sender<T>) + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        self.step(move |runtime| step(runtime, reply))?;
        answer.await.map_err(|_| Error::Stopped)
    }

    async fn ask_in_turn<T: Send + 'static>(
        &self,
        step: impl FnOnce(&mut Runtime, oneshot::Sender<T>) + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        self.step_in_turn(move |runtime| step(runtime, reply)).await;
        answer.await.map_err(|_| Error::Stopped)
    }
}

/// How many commands wait for the runtime at most. An app with many sessions asks about all of
/// them at once when it starts.
pub const WAITING_COMMANDS: usize = 1024;

impl Runtime {
    fn subscribe(&mut self, session: Uuid, reply: oneshot::Sender<Result<Subscription>>) {
        let target = self
            .job_capacity()
            .and_then(|()| self.reachable(session))
            .and_then(|()| self.target(session));
        match target {
            Ok(target) => self.spawn(target.subscribe(), move |_, result, current| {
                drop(
                    reply.send(result.and_then(|view| current.then_some(view).ok_or(Error::Stale))),
                );
            }),
            Err(error) => drop(reply.send(Err(error))),
        }
    }

    pub(super) fn observation(&mut self, client: &Client) -> Observation {
        // An app brings the sessions of the last host back, so its first list says already that they are missing.
        if !client.is_gone() {
            self.clients.know(client);
        }
        self.send_waiting_list();
        let receiver = self.clients.listen();
        let mut events = self.snapshot_events();
        events.extend(self.open_questions(client.id));
        (events, receiver)
    }

    pub(super) fn join(&mut self, client: &Client, reply: oneshot::Sender<mpsc::Receiver<Direct>>) {
        drop(reply.send(self.clients.listen_directly(client.id)));
        if !client.is_gone() {
            self.clients.know(client);
            self.show_approvals(client.id);
        }
    }

    pub(super) fn client_left(&mut self) {
        self.views_lost_clients();
        self.clients.forget_left();
        self.meeting_app_left();
    }
}

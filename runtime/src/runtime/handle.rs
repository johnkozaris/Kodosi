//! What a client of the runtime holds, and what it can ask of it.

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use serde_json::Value;
use sharing::Origin;
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Ending, Runtime, sharing, target::Target};
#[cfg(feature = "phone")]
use super::{TalkInput, TalkLine};
use crate::{
    Command, CommandEnvelope, Error, Event, Result,
    steps::Step,
    terminal::{Answer, Subscription, TerminalSize, ViewSize, reserve},
};

type Observation = (Vec<Event>, broadcast::Receiver<Event>);

#[derive(Clone)]
pub struct RuntimeHandle {
    pub(super) steps: mpsc::Sender<Step<Runtime>>,
    pub(super) events: broadcast::Sender<Event>,
    pub(super) stopped: watch::Receiver<bool>,
    pub(super) clients: watch::Receiver<usize>,
    pub(super) input_budget: Arc<Semaphore>,
    pub(super) consumer: Arc<Consumer>,
    #[cfg(feature = "phone")]
    pub(super) talk: Arc<TalkLine>,
}

pub(super) struct Consumer {
    pub(super) id: Uuid,
    pub(super) lifetime: CancellationToken,
    pub(super) origin: Origin,
}

impl Consumer {
    pub(super) fn new(origin: Origin) -> Self {
        Self {
            id: Uuid::now_v7(),
            lifetime: CancellationToken::new(),
            origin,
        }
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        self.lifetime.cancel();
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

    pub fn try_send(&self, command: CommandEnvelope) -> Result<()> {
        command.command.validate()?;
        if matches!(
            command.command,
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. }
        ) {
            return Err(Error::Invalid(
                "terminal control requires a current subscription".to_owned(),
            ));
        }
        let consumer = self.consumer.id;
        let lifetime = self.consumer.lifetime.clone();
        let origin = self.consumer.origin;
        self.step(move |runtime| {
            if !lifetime.is_cancelled() {
                runtime.know_consumer(consumer, origin, &lifetime);
                runtime.command(&command, consumer, lifetime, origin);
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

    pub fn consumer(&self) -> Uuid {
        self.consumer.id
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn local_clients(&self) -> watch::Receiver<usize> {
        self.clients.clone()
    }

    pub async fn observe(&self) -> Result<Observation> {
        let consumer = self.consumer.id;
        self.ask_in_turn(move |runtime, reply| {
            drop(reply.send(runtime.observation(consumer)));
        })
        .await?
    }

    pub async fn direct(&self) -> Result<mpsc::Receiver<Event>> {
        let consumer = self.consumer.id;
        let lifetime = self.consumer.lifetime.clone();
        let origin = self.consumer.origin;
        self.ask_in_turn(move |runtime, reply| runtime.join(consumer, &lifetime, origin, reply))
            .await
    }

    pub async fn snapshot(&self) -> Result<Vec<Event>> {
        self.ask(|runtime, reply| {
            runtime.send_waiting_list();
            drop(reply.send(runtime.snapshot_events()));
        })
        .await?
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

    pub async fn terminal_checkpoint(
        &self,
        session: Uuid,
        connection: Uuid,
    ) -> Result<crate::network::CheckpointCut> {
        self.ask(move |runtime, reply| {
            runtime.ask_terminal(session, reply, |target| target.checkpoint(connection));
        })
        .await?
    }

    pub async fn unsubscribe_terminal(&self, session_id: Uuid, connection_id: Uuid) {
        self.step_in_turn(move |runtime| {
            if let Ok(target) = runtime.target(session_id) {
                target.unsubscribe(connection_id);
            }
        })
        .await;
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
        self.ask(
            move |runtime, reply| match runtime.check_incarnation(session, incarnation) {
                Ok(()) => runtime.ask_terminal(session, reply, |target| {
                    target.resize(connection, size, true)
                }),
                Err(error) => drop(reply.send(Err(error))),
            },
        )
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

pub(super) const COMMAND_CAPACITY: usize = 128;

const DIRECT_QUEUE: usize = 256;

impl Runtime {
    fn subscribe(&mut self, session: Uuid, reply: oneshot::Sender<Result<Subscription>>) {
        let target = self
            .job_capacity()
            .and_then(|()| self.reachable(session))
            .and_then(|()| self.target(session));
        match target {
            Ok(target) => self.spawn(target.subscribe(), move |_, result, current| {
                let refused = match result {
                    Ok(subscription) if !current => {
                        target.unsubscribe(subscription.connection_id);
                        Err(Error::Stale)
                    }
                    result => result,
                };
                if let Err(Ok(subscription)) = reply.send(refused) {
                    target.unsubscribe(subscription.connection_id);
                }
            }),
            Err(error) => drop(reply.send(Err(error))),
        }
    }

    /// Asks the terminal of a session, and passes its answer on.
    fn ask_terminal<T: Send + 'static>(
        &mut self,
        session: Uuid,
        reply: oneshot::Sender<Result<T>>,
        ask: impl FnOnce(Target) -> Answer<T>,
    ) {
        match self.job_capacity().and_then(|()| self.target(session)) {
            Ok(target) => self.pass_on(ask(target), reply),
            Err(error) => drop(reply.send(Err(error))),
        }
    }

    pub(super) fn observation(&mut self, consumer: Uuid) -> Result<Observation> {
        self.send_waiting_list();
        let receiver = self.events.subscribe();
        let mut events = self.snapshot_events()?;
        events.extend(self.open_questions(consumer));
        Ok((events, receiver))
    }

    pub(super) fn join(
        &mut self,
        consumer: Uuid,
        lifetime: &CancellationToken,
        origin: Origin,
        reply: oneshot::Sender<mpsc::Receiver<Event>>,
    ) {
        let (sender, receiver) = mpsc::channel(DIRECT_QUEUE);
        self.direct.retain(|_, sender| !sender.is_closed());
        self.direct.insert(consumer, sender);
        drop(reply.send(receiver));
        if !lifetime.is_cancelled() {
            self.know_consumer(consumer, origin, lifetime);
            self.show_approvals(consumer);
        }
    }

    pub(super) fn consumer_left(&mut self) {
        self.prune_views();
        self.consumers
            .retain(|_, joined| !joined.lifetime.is_cancelled());
        self.meeting_app_left();
    }

    pub(super) fn know_consumer(
        &mut self,
        consumer: Uuid,
        origin: Origin,
        lifetime: &CancellationToken,
    ) {
        if let std::collections::hash_map::Entry::Vacant(known) = self.consumers.entry(consumer) {
            known.insert(sharing::Joined {
                origin,
                lifetime: lifetime.clone(),
            });
            self.leaving.push(lifetime.clone().cancelled_owned());
        }
    }
}

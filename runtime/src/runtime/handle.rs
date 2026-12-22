//! What a client of the runtime holds, and what it can ask of it.

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use serde_json::Value;
#[cfg(feature = "host")]
use serde_json::json;
use sharing::Origin;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, completion::Completion, sharing};
#[cfg(feature = "talk")]
use super::{TalkInput, TalkLine};
use crate::{
    Command, CommandEnvelope, Error, Event, Result,
    terminal::{Subscription, TERMINAL_INPUT_MAX_BYTES, TerminalSize},
};

type Observation = (Vec<Event>, broadcast::Receiver<Event>);

#[derive(Clone)]
pub struct RuntimeHandle {
    pub(super) commands: mpsc::Sender<Request>,
    pub(super) events: broadcast::Sender<Event>,
    pub(super) stopped: watch::Receiver<bool>,
    pub(super) clients: watch::Receiver<usize>,
    pub(super) input_budget: Arc<Semaphore>,
    pub(super) consumer: Arc<Consumer>,
    #[cfg(feature = "host")]
    pub(super) details: watch::Receiver<u64>,
    #[cfg(feature = "host")]
    pub(super) dosi_live: watch::Receiver<u64>,
    #[cfg(feature = "talk")]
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

pub(super) enum Request {
    Command {
        envelope: CommandEnvelope,
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
    },
    TerminalCommand {
        envelope: CommandEnvelope,
        connection: Uuid,
        reply: oneshot::Sender<Result<()>>,
    },
    Snapshot(oneshot::Sender<Result<Vec<Event>>>),
    Observe {
        consumer: Uuid,
        reply: oneshot::Sender<Result<Observation>>,
    },
    #[cfg(feature = "host")]
    Scope {
        reply: oneshot::Sender<(Option<String>, u64, broadcast::Receiver<Event>)>,
    },
    Direct {
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
        reply: oneshot::Sender<mpsc::Receiver<Event>>,
    },
    Subscribe {
        session: Uuid,
        reply: oneshot::Sender<Result<Subscription>>,
    },
    Checkpoint {
        session: Uuid,
        connection: Uuid,
        reply: oneshot::Sender<Result<crate::network::CheckpointCut>>,
    },
    Unsubscribe {
        session: Uuid,
        connection: Uuid,
    },
    WatchVideo {
        pipe: Uuid,
        reply: oneshot::Sender<Result<crate::video::VideoWatch>>,
    },
    Input {
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
        permit: OwnedSemaphorePermit,
        reply: Option<oneshot::Sender<Result<()>>>,
    },
    Resize {
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        size: TerminalSize,
        reply: oneshot::Sender<Result<()>>,
    },
    Shutdown,
    #[cfg(feature = "host")]
    StopHost {
        force: bool,
        update: bool,
        reply: oneshot::Sender<Result<oneshot::Sender<()>>>,
    },
    #[cfg(feature = "talk")]
    Talk(TalkInput),
}

impl RuntimeHandle {
    #[cfg(feature = "talk")]
    pub const fn talk_line(&self) -> &Arc<TalkLine> {
        &self.talk
    }

    #[cfg(feature = "talk")]
    pub fn talk(&self, input: TalkInput) -> Result<()> {
        self.send(Request::Talk(input))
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
        self.send(Request::Command {
            envelope: command,
            consumer: self.consumer.id,
            lifetime: self.consumer.lifetime.clone(),
            origin: self.consumer.origin,
        })
    }

    #[cfg(feature = "host")]
    pub(crate) fn command_client(&self, origin: Origin) -> Self {
        Self {
            consumer: Arc::new(Consumer::new(origin)),
            ..self.clone()
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn answering(self) -> crate::network::Answering {
        Arc::new(move |request| {
            let handle = self.clone();
            Box::pin(async move { handle.answer_call(request).await })
        })
    }

    #[cfg(feature = "host")]
    pub(super) async fn answer_call(&self, mut request: Value) -> Value {
        let held = match request["type"].as_str() {
            Some("session.details") => Some(self.details.clone()),
            Some("dosi.live") => Some(self.dosi_live.clone()),
            _ => None,
        };
        if let Some(mut version) = held
            && let Some(after) = request["after"].as_u64()
            && after == *version.borrow_and_update()
        {
            let _changed = tokio::time::timeout(HOLD, version.changed()).await;
        }
        let asked = request["requestId"].take();
        let operation = request["type"].as_str().unwrap_or_default().to_owned();
        let own = Uuid::now_v7().to_string();
        request["requestId"] = json!(own);
        let mut answer = match self.call_command(request, &own).await {
            Ok(answer) => answer,
            Err(error) => {
                let area = operation.split('.').next().unwrap_or_default();
                json!({"type":format!("{area}.error"),"operation":operation,"message":error.text()})
            }
        };
        answer["requestId"] = asked;
        answer
    }

    #[cfg(feature = "host")]
    async fn call_command(&self, request: Value, own: &str) -> Result<Value> {
        let command: Command = serde_json::from_value(request)
            .map_err(|_| Error::Text(crate::protocol::other_version()))?;
        command.validate()?;
        if !command.runs_on_other_computers() {
            return Err(Error::Refused(text!(
                "Your other devices cannot do this on this computer."
            )));
        }
        let (account_user_id, account_epoch, mut receiver) = self.subscribe_scope().await?;
        self.try_send(CommandEnvelope {
            account_user_id,
            account_epoch,
            computer: None,
            command,
        })?;
        tokio::time::timeout(CALL_ANSWER, async {
            loop {
                match receiver.recv().await {
                    Ok(event)
                        if event.recipient == Some(self.consumer.id)
                            && event.event.request_id() == Some(own)
                            && event.event.is_answer() =>
                    {
                        return Ok(serde_json::to_value(&event.event)?);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return Err(Error::Stopped),
                }
            }
        })
        .await
        .map_err(|_| Error::Text(text!("This computer did not finish in time.")))?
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
                    self.send(Request::TerminalCommand {
                        envelope,
                        connection,
                        reply,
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
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Request::Observe {
                consumer: self.consumer.id,
                reply,
            })
            .await
            .map_err(|_| Error::Stopped)?;
        response.await.map_err(|_| Error::Stopped)?
    }

    #[cfg(feature = "host")]
    async fn subscribe_scope(&self) -> Result<(Option<String>, u64, broadcast::Receiver<Event>)> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Scope { reply })?;
        response.await.map_err(|_| Error::Stopped)
    }

    pub async fn direct(&self) -> Result<mpsc::Receiver<Event>> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Request::Direct {
                consumer: self.consumer.id,
                lifetime: self.consumer.lifetime.clone(),
                origin: self.consumer.origin,
                reply,
            })
            .await
            .map_err(|_| Error::Stopped)?;
        response.await.map_err(|_| Error::Stopped)
    }

    pub async fn snapshot(&self) -> Result<Vec<Event>> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Snapshot(reply))?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn subscribe_terminal(&self, session_id: Uuid) -> Result<Subscription> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Subscribe {
            session: session_id,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn watch_video(&self, pipe: Uuid) -> Result<crate::video::VideoWatch> {
        let (reply, response) = oneshot::channel();
        self.send(Request::WatchVideo { pipe, reply })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub fn input(
        &self,
        session_id: Uuid,
        incarnation_id: Uuid,
        connection_id: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = self.input_permit(&bytes)?;
        self.send(Request::Input {
            session: session_id,
            incarnation: incarnation_id,
            connection: connection_id,
            bytes,
            permit,
            reply: None,
        })
    }

    pub async fn write_input(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
    ) -> Result<()> {
        let permit = self.input_permit(&bytes)?;
        let (reply, response) = oneshot::channel();
        self.send(Request::Input {
            session,
            incarnation,
            connection,
            bytes,
            permit,
            reply: Some(reply),
        })?;
        tokio::time::timeout(
            crate::network::CONTROL_TIMEOUT + Duration::from_secs(1),
            response,
        )
        .await
        .map_err(|_| {
            Error::Other("Input delivery was not confirmed; do not retry automatically.".into())
        })?
        .map_err(|_| Error::Stopped)?
    }

    pub async fn terminal_checkpoint(
        &self,
        session: Uuid,
        connection: Uuid,
    ) -> Result<crate::network::CheckpointCut> {
        let (reply, response) = oneshot::channel();
        self.send(Request::Checkpoint {
            session,
            connection,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn unsubscribe_terminal(&self, session_id: Uuid, connection_id: Uuid) {
        drop(
            self.commands
                .send(Request::Unsubscribe {
                    session: session_id,
                    connection: connection_id,
                })
                .await,
        );
    }

    pub async fn resize(
        &self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        let size =
            TerminalSize::new(rows, cols).map_err(|error| Error::Invalid(error.to_string()))?;
        let (reply, response) = oneshot::channel();
        self.send(Request::Resize {
            session,
            incarnation,
            connection,
            size,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    pub async fn stopped(&self) {
        let mut stopped = self.stopped.clone();
        drop(stopped.wait_for(|stopped| *stopped).await);
    }

    pub async fn shutdown(&self) {
        if *self.stopped.borrow() {
            return;
        }
        drop(self.commands.send(Request::Shutdown).await);
        self.stopped().await;
    }

    #[cfg(feature = "host")]
    pub(crate) async fn request_host_stop(
        &self,
        force: bool,
        update: bool,
    ) -> Result<oneshot::Sender<()>> {
        let (reply, response) = oneshot::channel();
        self.send(Request::StopHost {
            force,
            update,
            reply,
        })?;
        response.await.map_err(|_| Error::Stopped)?
    }

    fn input_permit(&self, bytes: &Bytes) -> Result<OwnedSemaphorePermit> {
        if bytes.len() > TERMINAL_INPUT_MAX_BYTES {
            return Err(Error::Invalid("terminal input exceeds 1 MiB".to_owned()));
        }
        let permits = u32::try_from(bytes.len()).map_err(|_| Error::Busy)?;
        Arc::clone(&self.input_budget)
            .try_acquire_many_owned(permits)
            .map_err(|_| Error::Busy)
    }

    pub(super) fn send(&self, request: Request) -> Result<()> {
        if *self.stopped.borrow() {
            return Err(Error::Stopped);
        }
        self.commands
            .try_send(request)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }
}

pub(super) const COMMAND_CAPACITY: usize = 128;

pub(super) const MAX_QUEUED_INPUT_BYTES: usize = 4 * 1024 * 1024;

#[cfg(feature = "host")]
const CALL_ANSWER: Duration = Duration::from_secs(20);

#[cfg(feature = "host")]
const HOLD: Duration = Duration::from_secs(15);

const DIRECT_QUEUE: usize = 256;

impl Runtime {
    pub(super) fn request(&mut self, request: Request) {
        match request {
            #[cfg(feature = "talk")]
            Request::Talk(input) => self.talk_input(input),
            Request::Snapshot(reply) => {
                self.send_waiting_list();
                drop(reply.send(self.snapshot_events()));
            }
            Request::Observe { consumer, reply } => drop(reply.send(self.observation(consumer))),
            #[cfg(feature = "host")]
            Request::Scope { reply } => drop(reply.send((
                self.scope.user.clone(),
                self.scope.epoch,
                self.events.subscribe(),
            ))),
            Request::Direct {
                consumer,
                lifetime,
                origin,
                reply,
            } => self.join(consumer, &lifetime, origin, reply),
            Request::Subscribe { session, reply } => {
                let target = self
                    .job_capacity()
                    .and_then(|()| self.reachable(session))
                    .and_then(|()| self.target(session));
                match target {
                    Ok(target) => {
                        let response = target.subscribe();
                        self.spawn(async move {
                            let result = response.await;
                            Completion::Subscribed {
                                target,
                                reply,
                                result,
                            }
                        });
                    }
                    Err(error) => {
                        drop(reply.send(Err(error)));
                    }
                }
            }
            Request::Checkpoint {
                session,
                connection,
                reply,
            } => match self.job_capacity().and_then(|()| self.target(session)) {
                Ok(target) => {
                    let response = target.checkpoint(connection);
                    self.spawn(async move {
                        Completion::Checkpoint {
                            reply,
                            result: response.await,
                        }
                    });
                }
                Err(error) => {
                    drop(reply.send(Err(error)));
                }
            },
            Request::Unsubscribe {
                session,
                connection,
            } => {
                if let Ok(target) = self.target(session) {
                    target.unsubscribe(connection);
                }
            }
            Request::WatchVideo { pipe, reply } => self.watch_video(pipe, reply),
            Request::Input {
                session,
                incarnation,
                connection,
                bytes,
                permit,
                reply,
            } => self.input(session, incarnation, connection, bytes, permit, reply),
            Request::Resize {
                session,
                incarnation,
                connection,
                size,
                reply,
            } => {
                let target = self
                    .job_capacity()
                    .and_then(|()| self.check_incarnation(session, incarnation))
                    .and_then(|()| self.target(session));
                match target {
                    Ok(target) => {
                        let response = target.resize(connection, size, None, true);
                        self.spawn(async move {
                            Completion::HeadlessControl {
                                reply,
                                result: response.await,
                            }
                        });
                    }
                    Err(error) => {
                        drop(reply.send(Err(error)));
                    }
                }
            }
            Request::Command { .. } | Request::TerminalCommand { .. } | Request::Shutdown => {}
            #[cfg(feature = "host")]
            Request::StopHost { .. } => {}
        }
    }

    fn observation(&self, consumer: Uuid) -> Result<Observation> {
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
        #[cfg(feature = "host")]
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

//! What the person's other devices, and the clients on this computer, ask of the host.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot, watch};
use uuid::Uuid;

use super::{
    super::{Ending, clients::Client, handle::Lease},
    Here, Origin, RuntimeHandle,
};
use crate::{Command, CommandEnvelope, Error, Event, EventBody, Result};

const CALL_ANSWER: Duration = Duration::from_secs(20);
const HOLD: Duration = Duration::from_secs(15);

/// Answers other devices. A device that already knows the newest version waits a while for news.
#[derive(Clone)]
struct Desk {
    handle: RuntimeHandle,
    details: watch::Receiver<Option<u64>>,
    dosi_live: watch::Receiver<Option<u64>>,
}

pub(super) fn answering(handle: &RuntimeHandle, here: &Here) -> crate::network::Answering {
    let desk = Desk::new(handle.command_client(Origin::Device), here);
    Arc::new(move |request| {
        let desk = desk.clone();
        Box::pin(async move { desk.answer(request).await })
    })
}

impl Desk {
    fn new(handle: RuntimeHandle, here: &Here) -> Self {
        Self {
            handle,
            details: here.details.subscribe(),
            dosi_live: here.dosi_live.subscribe(),
        }
    }

    async fn answer(&self, mut request: Value) -> Value {
        let held = match request["type"].as_str() {
            Some("session.details") => Some(self.details.clone()),
            Some("dosi.live") => Some(self.dosi_live.clone()),
            _ => None,
        };
        if let Some(mut version) = held {
            let known = request["after"].as_u64();
            let news = version.wait_for(|newest| newest.is_some() && *newest != known);
            let _news = tokio::time::timeout(HOLD, news).await;
        }
        let asked = request["requestId"].take();
        let operation = request["type"].as_str().unwrap_or_default().to_owned();
        let own = Uuid::now_v7().to_string();
        request["requestId"] = json!(own);
        let answer = match self.call_command(request, &own).await {
            Ok(answer) => answer,
            Err(error) => EventBody::failed(&own, &operation, error.text(), None),
        };
        let mut answer = json!(answer);
        answer["requestId"] = asked;
        answer
    }

    async fn call_command(&self, request: Value, own: &str) -> Result<EventBody> {
        let command: Command = serde_json::from_value(request)
            .map_err(|_| Error::Text(crate::error::other_version()))?;
        command.validate()?;
        if !command.runs_on_other_computers() {
            return Err(Error::Refused(text!(
                "Your other devices cannot do this on this computer."
            )));
        }
        let (account_user_id, account_epoch, mut receiver) = self.handle.subscribe_scope().await?;
        self.handle.try_send(CommandEnvelope {
            account_user_id,
            account_epoch,
            computer: None,
            command,
        })?;
        tokio::time::timeout(CALL_ANSWER, async {
            loop {
                match receiver.recv().await {
                    Ok(event)
                        if event.recipient == Some(self.handle.client())
                            && event.event.request_id() == Some(own)
                            && event.event.is_answer() =>
                    {
                        return Ok(event.event);
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return Err(Error::Stopped),
                }
            }
        })
        .await
        .map_err(|_| Error::Text(text!("This computer did not finish in time.")))?
    }
}

impl RuntimeHandle {
    #[cfg(test)]
    pub(in crate::runtime) async fn answer_call(&self, request: Value) -> Value {
        let handle = self.clone();
        let desk = self.ask(move |runtime, reply| {
            drop(reply.send(Desk::new(handle, &runtime.here)));
        });
        desk.await.unwrap().answer(request).await
    }

    pub(crate) fn command_client(&self, origin: Origin) -> Self {
        Self {
            client: Arc::new(Lease(Client::new(origin))),
            ..self.clone()
        }
    }

    async fn subscribe_scope(&self) -> Result<(Option<String>, u64, broadcast::Receiver<Event>)> {
        self.ask(|runtime, reply| {
            let scope = &runtime.scope;
            drop(reply.send((scope.user.clone(), scope.epoch, runtime.clients.listen())));
        })
        .await
    }

    pub(crate) async fn request_host_stop(
        &self,
        force: bool,
        update: bool,
    ) -> Result<oneshot::Sender<()>> {
        self.ask(move |runtime, reply| {
            runtime.ending = Some(Ending::Asked {
                force,
                update,
                reply,
            });
        })
        .await?
    }
}

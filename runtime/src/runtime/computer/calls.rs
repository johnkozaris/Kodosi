//! What the person's other devices, and the clients on this computer, ask of the host.

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use tokio::sync::{broadcast, oneshot, watch};
use uuid::Uuid;

use super::{
    super::{Ending, handle::Consumer},
    Here, Origin, RuntimeHandle,
};
use crate::{Command, CommandEnvelope, Error, Event, Result};

const CALL_ANSWER: Duration = Duration::from_secs(20);
const HOLD: Duration = Duration::from_secs(15);

/// Answers other devices. A device that already knows the newest version waits a while for news.
#[derive(Clone)]
struct Desk {
    handle: RuntimeHandle,
    details: watch::Receiver<u64>,
    dosi_live: watch::Receiver<u64>,
}

pub(super) fn answering(handle: &RuntimeHandle, here: &Here) -> crate::network::Answering {
    let desk = Desk {
        handle: handle.command_client(Origin::Device),
        details: here.details.subscribe(),
        dosi_live: here.dosi_live.subscribe(),
    };
    Arc::new(move |request| {
        let desk = desk.clone();
        Box::pin(async move { desk.answer(request).await })
    })
}

impl Desk {
    async fn answer(&self, mut request: Value) -> Value {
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

    async fn call_command(&self, request: Value, own: &str) -> Result<Value> {
        let command: Command = serde_json::from_value(request)
            .map_err(|_| Error::Text(crate::protocol::other_version()))?;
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
                        if event.recipient == Some(self.handle.consumer.id)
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
}

impl RuntimeHandle {
    #[cfg(test)]
    pub(in crate::runtime) async fn answer_call(&self, request: Value) -> Value {
        let news = watch::channel(0).1;
        let desk = Desk {
            handle: self.clone(),
            details: news.clone(),
            dosi_live: news,
        };
        desk.answer(request).await
    }

    pub(crate) fn command_client(&self, origin: Origin) -> Self {
        Self {
            consumer: Arc::new(Consumer::new(origin)),
            ..self.clone()
        }
    }

    async fn subscribe_scope(&self) -> Result<(Option<String>, u64, broadcast::Receiver<Event>)> {
        self.ask(|runtime, reply| {
            let scope = &runtime.scope;
            drop(reply.send((scope.user.clone(), scope.epoch, runtime.events.subscribe())));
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

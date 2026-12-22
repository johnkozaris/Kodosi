use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

use crate::{Error, socket::Connection};

const CALL_LIMIT: Duration = Duration::from_secs(10);
const OUTGOING: usize = 1024;
const MOST_HEARD: usize = 4096;

#[derive(Debug)]
pub(crate) struct Event {
    pub session: Option<String>,
    pub method: String,
    pub params: Value,
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, Error>>>>>;
/// The sessions of the agents, each with the queue of the agent that hears it.
type Agents = Arc<Mutex<HashMap<String, mpsc::Sender<String>>>>;

pub(crate) struct Answer {
    pending: Pending,
    id: u64,
    result: oneshot::Receiver<Result<Value, Error>>,
}

impl Answer {
    pub(crate) async fn wait(mut self) -> Result<Value, Error> {
        (&mut self.result).await.map_err(|_| Error::Stopped)?
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

pub(crate) type Slot = mpsc::OwnedPermit<String>;

#[derive(Clone)]
pub(crate) struct Devtools {
    outgoing: mpsc::Sender<String>,
    pending: Pending,
    agents: Agents,
    next: Arc<AtomicU64>,
}

/// A session of the browser for one agent. Its commands, their numbers and its events stay apart from Kodosi's own
/// and from those of other agents, as on a connection of its own.
pub(crate) struct Session {
    devtools: Devtools,
    id: String,
    heard: mpsc::Receiver<String>,
}

#[derive(Deserialize)]
struct Head<'a> {
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(rename = "sessionId", borrow)]
    session: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct Reply {
    id: Option<u64>,
    result: Option<Value>,
    error: Option<ReplyError>,
    method: Option<String>,
    params: Option<Value>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
}

#[derive(Deserialize)]
struct ReplyError {
    code: Option<i64>,
    message: String,
}

impl Devtools {
    pub(crate) fn over(socket: Connection) -> (Self, mpsc::UnboundedReceiver<Event>) {
        let (mut sink, mut source) = socket.split();
        let (outgoing, mut messages) = mpsc::channel::<String>(OUTGOING);
        let (events_in, events) = mpsc::unbounded_channel();
        let devtools = Self::new(outgoing);
        tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if sink.send(Message::text(message)).await.is_err() {
                    return;
                }
            }
        });
        let (replies, agents) = (Arc::clone(&devtools.pending), Arc::clone(&devtools.agents));
        tokio::spawn(async move {
            while let Some(Ok(message)) = source.next().await {
                let Message::Text(text) = message else {
                    continue;
                };
                if told(&agents, &text) {
                    continue;
                }
                let Ok(reply) = serde_json::from_str::<Reply>(&text) else {
                    continue;
                };
                if !answer(&replies, reply.id, reply.result, reply.error)
                    && let Some(method) = reply.method
                    && events_in
                        .send(Event {
                            session: reply.session,
                            method,
                            params: reply.params.unwrap_or_default(),
                        })
                        .is_err()
                {
                    break;
                }
            }
            agents
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            let waiting =
                std::mem::take(&mut *replies.lock().unwrap_or_else(PoisonError::into_inner));
            for (_, waiter) in waiting {
                drop(waiter.send(Err(Error::Stopped)));
            }
        });
        (devtools, events)
    }

    fn new(outgoing: mpsc::Sender<String>) -> Self {
        Self {
            outgoing,
            pending: Pending::default(),
            agents: Agents::default(),
            next: Arc::new(AtomicU64::new(1)),
        }
    }

    pub(crate) async fn session(&self) -> Result<Session, Error> {
        let answer = self
            .call("Target.attachToBrowserTarget", Value::default(), None)
            .await?;
        let id = answer["sessionId"].as_str().ok_or(Error::Malformed)?;
        let (hears, heard) = mpsc::channel(MOST_HEARD);
        self.agents().insert(id.to_owned(), hears);
        Ok(Session {
            devtools: self.clone(),
            id: id.to_owned(),
            heard,
        })
    }

    fn agents(&self) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::Sender<String>>> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn idle() -> (Self, mpsc::Receiver<String>) {
        let (outgoing, messages) = mpsc::channel(OUTGOING);
        (Self::new(outgoing), messages)
    }

    pub(crate) async fn call(
        &self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value, Error> {
        let room = self
            .outgoing
            .clone()
            .reserve_owned()
            .await
            .map_err(|_| Error::Stopped)?;
        let answer = self.request(room, method, &params, session);
        tokio::time::timeout(CALL_LIMIT, answer.wait())
            .await
            .map_err(|_| Error::Engine(format!("{method} did not answer")))?
    }

    pub(crate) fn send(&self, method: &str, params: &Value, session: Option<&str>) {
        if !self.try_send(method, params, session) {
            tracing::debug!(method, "the debug connection is full");
        }
    }

    pub(crate) fn try_send(&self, method: &str, params: &Value, session: Option<&str>) -> bool {
        let Ok(permit) = self.outgoing.try_reserve() else {
            return false;
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let Some(message) = command(method, params, session, id) else {
            return false;
        };
        permit.send(message);
        true
    }

    pub(crate) fn reserve(&self) -> Option<Slot> {
        self.outgoing.clone().try_reserve_owned().ok()
    }

    pub(crate) fn send_reserved(
        &self,
        room: Slot,
        method: &str,
        params: &impl Serialize,
        session: &str,
    ) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if let Some(message) = command(method, params, Some(session), id) {
            room.send(message);
        }
    }

    pub(crate) fn request(
        &self,
        room: Slot,
        method: &str,
        params: &impl Serialize,
        session: Option<&str>,
    ) -> Answer {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = oneshot::channel();
        if let Some(message) = command(method, params, session, id) {
            self.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, reply);
            room.send(message);
        } else {
            drop(reply.send(Err(Error::Malformed)));
        }
        Answer {
            pending: Arc::clone(&self.pending),
            id,
            result,
        }
    }
}

impl Session {
    /// `command` is a JSON object. One without a session is for the browser, which is this session.
    pub(crate) async fn send(&self, command: &str) -> bool {
        let own =
            serde_json::from_str::<Head<'_>>(command).is_ok_and(|head| head.session.is_none());
        let command = match command.trim_start().strip_prefix('{') {
            Some(fields) if own => format!(r#"{{"sessionId":"{}",{fields}"#, self.id),
            _ => command.to_owned(),
        };
        self.devtools.outgoing.send(command).await.is_ok()
    }

    pub(crate) async fn next(&mut self) -> Option<String> {
        let message = self.heard.recv().await?;
        let own = format!(r#","sessionId":"{}"}}"#, self.id);
        Some(match message.strip_suffix(&own) {
            Some(rest) => format!("{rest}}}"),
            None => message,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.heard.close();
        self.devtools.agents().retain(|_, hears| !hears.is_closed());
        // The browser ends the sessions that this one started with it.
        let params = serde_json::json!({ "sessionId": self.id });
        self.devtools.send("Target.detachFromTarget", &params, None);
    }
}

/// Passes a message on to the agent whose session it names. False when it is for Kodosi.
fn told(agents: &Agents, text: &str) -> bool {
    let Ok(head) = serde_json::from_str::<Head<'_>>(text) else {
        return false;
    };
    let mut agents = agents.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(hears) = head
        .session
        .and_then(|session| agents.get(&*session))
        .cloned()
    else {
        return false;
    };
    let child = |text: &str| {
        let event = serde_json::from_str::<Value>(text).ok()?;
        Some(event["params"]["sessionId"].as_str()?.to_owned())
    };
    match head.method.as_deref() {
        Some("Target.attachedToTarget") => {
            agents.extend(child(text).map(|child| (child, hears.clone())));
        }
        Some("Target.detachedFromTarget") => {
            child(text).map(|child| agents.remove(&child));
        }
        _ => {}
    }
    // An agent that stopped reading ends. It never holds up the browser.
    if hears.try_send(text.to_owned()).is_err() {
        agents.retain(|_, other| !other.same_channel(&hears));
    }
    true
}

fn command(
    method: &str,
    params: &impl Serialize,
    session: Option<&str>,
    id: u64,
) -> Option<String> {
    #[derive(Serialize)]
    struct Command<'a, P> {
        id: u64,
        method: &'a str,
        params: &'a P,
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session: Option<&'a str>,
    }

    serde_json::to_string(&Command {
        id,
        method,
        params,
        session,
    })
    .ok()
}

fn answer(
    replies: &Pending,
    id: Option<u64>,
    result: Option<Value>,
    error: Option<ReplyError>,
) -> bool {
    let Some(id) = id else {
        return false;
    };
    let waiter = replies
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
    if let Some(waiter) = waiter {
        let outcome = match error {
            Some(error) if error.code == Some(-32602) => {
                Err(Error::InvalidParameters(error.message))
            }
            Some(error) => Err(Error::Engine(error.message)),
            None => Ok(result.unwrap_or_default()),
        };
        drop(waiter.send(outcome));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn an_agent_hears_only_its_own_sessions_and_numbers_its_commands_itself() {
        let (devtools, mut messages) = Devtools::idle();
        let opening = tokio::spawn({
            let devtools = devtools.clone();
            async move { devtools.session().await }
        });
        let asked: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
        assert_eq!(asked["method"], "Target.attachToBrowserTarget");
        let given = json!({"sessionId": "agent"});
        assert!(answer(
            &devtools.pending,
            asked["id"].as_u64(),
            Some(given),
            None
        ));
        let mut agent = opening.await.unwrap().unwrap();

        assert!(agent.send(r#"{"id":1,"method":"Target.getTargets"}"#).await);
        assert!(
            agent
                .send(r#"{"id":2,"method":"Page.enable","sessionId":"page"}"#)
                .await
        );
        for session in ["agent", "page"] {
            let sent: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
            assert_eq!(sent["sessionId"], session);
        }

        let own = |text: &str| !told(&devtools.agents, text);
        assert!(own(r#"{"id":1,"result":{}}"#));
        assert!(own(
            r#"{"method":"Page.loadEventFired","params":{},"sessionId":"page"}"#
        ));
        assert!(!own(r#"{"id":1,"result":{},"sessionId":"agent"}"#));
        assert!(!own(
            r#"{"method":"Target.attachedToTarget","params":{"sessionId":"page"},"sessionId":"agent"}"#
        ));
        assert!(!own(r#"{"id":2,"result":{},"sessionId":"page"}"#));
        assert_eq!(agent.next().await.unwrap(), r#"{"id":1,"result":{}}"#);
        assert!(!agent.next().await.unwrap().contains("agent"));
        assert_eq!(
            agent.next().await.unwrap(),
            r#"{"id":2,"result":{},"sessionId":"page"}"#
        );

        drop(agent);
        assert!(devtools.agents().is_empty());
        let left: Value = serde_json::from_str(&messages.recv().await.unwrap()).unwrap();
        assert_eq!(
            (
                left["method"].as_str(),
                left["params"]["sessionId"].as_str()
            ),
            (Some("Target.detachFromTarget"), Some("agent"))
        );
    }

    #[tokio::test]
    async fn cancelled_and_late_replies_do_not_accumulate_or_resolve_another_request() {
        let (devtools, _messages) = Devtools::idle();
        let old = devtools.request(devtools.reserve().unwrap(), "first", &json!({}), None);
        let id = old.id;
        let current = devtools.request(devtools.reserve().unwrap(), "second", &json!({}), None);
        drop(old);
        assert_eq!(devtools.pending.lock().unwrap().len(), 1);
        assert!(answer(
            &devtools.pending,
            Some(id),
            Some(json!("late")),
            None
        ));
        assert!(answer(
            &devtools.pending,
            Some(current.id),
            Some(json!("ok")),
            None
        ));
        assert_eq!(current.wait().await.unwrap(), "ok");
        assert!(devtools.pending.lock().unwrap().is_empty());
    }
}

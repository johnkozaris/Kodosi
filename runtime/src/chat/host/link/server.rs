//! What the links of the agents ask over their socket, and what they hear there.

use std::{
    path::Path,
    sync::{Arc, PoisonError},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::AsyncReadExt as _,
    sync::{Semaphore, oneshot},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{MOST_EVENTS, Rooms, Variables};
use crate::chat::host::{
    LINK_VARIABLE, PIPE_VARIABLE, claude, codex_link, http,
    pictures::{self, Cache},
    room::ChatHandle,
};

const ROLE: &str = "agents";
const HOLD: Duration = Duration::from_secs(20);
const MOST_CONNECTIONS: usize = 256;
const MOST_NAME: usize = 64;
const MOST_KEPT: usize = 9 * 1024 * 1024;
const NEXT: &str = "/v1/next";

/// Listens for the links of the agents, and says under which variables they find the addresses.
pub(super) async fn listen(
    root: &Path,
    rooms: Rooms,
    stop: CancellationToken,
) -> std::io::Result<(Variables, Arc<str>)> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let namespace = crate::config::namespace(&root);
    let slots = Arc::new(Semaphore::new(MOST_CONNECTIONS));
    let mut addresses = Vec::new();
    for (variable, endpoint) in endpoints(&namespace)? {
        let address = endpoint
            .address()
            .to_str()
            .ok_or_else(|| std::io::Error::other("the address of the agents' links is not UTF-8"))?
            .to_owned();
        let listener = kodosi_os::ipc::Listener::bind(&endpoint).await?;
        tokio::spawn(accept(
            listener,
            Arc::clone(&rooms),
            Arc::clone(&slots),
            stop.clone(),
        ));
        addresses.push((variable, address));
    }
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&namespace) {
        codex_link::end_left_servers(&folder).await;
    }
    Ok((addresses, namespace.into()))
}

fn endpoints(namespace: &str) -> std::io::Result<Vec<(&'static str, kodosi_os::ipc::Endpoint)>> {
    let mut endpoints = vec![(
        LINK_VARIABLE,
        kodosi_os::ipc::Endpoint::socket_file(namespace, ROLE)?,
    )];
    if cfg!(windows) {
        endpoints.push((
            PIPE_VARIABLE,
            kodosi_os::ipc::Endpoint::new(namespace, ROLE)?,
        ));
    }
    Ok(endpoints)
}

async fn accept(
    mut listener: kodosi_os::ipc::Listener,
    rooms: Rooms,
    slots: Arc<Semaphore>,
    stop: CancellationToken,
) {
    loop {
        let stream = tokio::select! {
            () = stop.cancelled() => return,
            accepted = listener.accept() => match accepted {
                Ok(stream) => stream,
                Err(error) => {
                    tracing::warn!(%error, "the endpoint of the agents' links closed");
                    return;
                }
            },
        };
        let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
            continue;
        };
        let (rooms, stop) = (Arc::clone(&rooms), stop.clone());
        tokio::spawn(async move {
            let _slot = slot;
            tokio::select! {
                () = stop.cancelled() => {}
                () = connection(stream, rooms) => {}
            }
        });
    }
}

async fn connection(mut stream: kodosi_os::ipc::Stream, rooms: Rooms) {
    let peer = kodosi_os::ipc::peer_pid(&stream);
    let mut kept = Vec::new();
    while let Ok(Some(request)) = http::read(&mut stream, &mut kept).await {
        let mut asked = Asked::new(&rooms, request);
        let answer = match &mut asked {
            Ok(asked) => asked.answer(&mut stream, &mut kept, peer).await,
            Err(status) => Some((*status, None)),
        };
        let mut heard = false;
        if let Some((status, body)) = answer {
            let body = body.map_or_default(|body| body.to_string());
            let sent = http::answer(&mut stream, status, body.as_bytes()).await;
            heard = sent.is_ok();
        }
        if !heard {
            if let Ok(asked) = asked
                && asked.path == NEXT
            {
                asked.chat.gone(asked.link).await;
            }
            return;
        }
    }
}

/// What a link asks of the chat of its session.
struct Asked {
    chat: ChatHandle,
    pictures: Option<Arc<Cache>>,
    link: String,
    path: String,
    body: Value,
}

impl Asked {
    /// Gives the status that says what is wrong with it otherwise.
    fn new(rooms: &Rooms, request: http::Request) -> Result<Self, u16> {
        let body = serde_json::from_slice::<Value>(&request.body).map_err(|_| 400u16)?;
        if body["v"].as_u64() != Some(claude::VERSION) {
            return Err(409);
        }
        let rooms = rooms.lock().unwrap_or_else(PoisonError::into_inner);
        let session = name(&body, "terminal").and_then(|session| Uuid::parse_str(&session).ok());
        let room = session
            .and_then(|session| rooms.get(&session))
            .ok_or(404u16)?;
        Ok(Self {
            chat: room.chat.upgrade().ok_or(404u16)?,
            pictures: room.pictures.clone(),
            link: name(&body, "link").ok_or(404u16)?,
            path: request.path,
            body,
        })
    }

    /// `None` when the link does not wait for the answer any more.
    async fn answer(
        &mut self,
        stream: &mut kodosi_os::ipc::Stream,
        kept: &mut Vec<u8>,
        peer: Option<u32>,
    ) -> Option<(u16, Option<Value>)> {
        let (chat, link) = (&self.chat, self.link.clone());
        let process_session = peer.and_then(process_session_of);
        Some(match self.path.as_str() {
            "/v1/events" => {
                let Value::Array(mut events) = self.body["events"].take() else {
                    return Some((400, None));
                };
                if events.len() > MOST_EVENTS {
                    return Some((413, None));
                }
                started_with(&mut events, peer);
                if let Some(folder) = self.pictures.clone()
                    && events.iter().any(pictures::carries)
                {
                    let taken = tokio::task::spawn_blocking(move || {
                        pictures::take(&mut events, &folder.0);
                        events
                    });
                    events = taken.await.unwrap_or_default();
                }
                let batch = self.body["batch"].as_u64().unwrap_or_default();
                if chat.hear(link, batch, events, process_session).await {
                    (204, None)
                } else {
                    (410, None)
                }
            }
            "/v1/conversation" => {
                let plan = self.body.get("status").and_then(|status| {
                    crate::agents::antigravity_status(status, crate::clock::now_ms())
                });
                let shown = name(&self.body, "conversation");
                chat.shows(shown, plan, process_session).await;
                (204, None)
            }
            "/v1/enter" => (if chat.enter(link).await { 204 } else { 409 }, None),
            "/v1/ask" => {
                let Some(ask) = name(&self.body, "ask") else {
                    return Some((400, None));
                };
                let decision = chat.decision(link, ask).await;
                match wait(stream, kept, decision).await? {
                    Waited::Given(decision) => (200, Some(json!({"decision": decision}))),
                    Waited::Closed => (200, Some(json!({"closed": true}))),
                    Waited::Later => (204, None),
                }
            }
            NEXT => match wait(stream, kept, chat.next(link).await).await? {
                Waited::Given(commands) => (200, Some(json!({"commands": commands}))),
                Waited::Closed => (410, None),
                Waited::Later => (204, None),
            },
            _ => (404, None),
        })
    }
}

fn name(body: &Value, key: &str) -> Option<String> {
    let name = body[key].as_str()?;
    (1..=MOST_NAME)
        .contains(&name.len())
        .then(|| name.to_owned())
}

#[cfg(unix)]
fn process_session_of(pid: u32) -> Option<u32> {
    kodosi_pty::process_session(pid)
}

#[cfg(not(unix))]
const fn process_session_of(_pid: u32) -> Option<u32> {
    None
}

fn started_with(events: &mut [Value], peer: Option<u32>) {
    let Some(hello) = events
        .iter_mut()
        .find(|event| event.get("k").and_then(Value::as_str) == Some("hello"))
    else {
        return;
    };
    if let Some(start) = peer.and_then(kodosi_pty::process_start) {
        hello["arguments"] = json!(start.arguments);
    }
}

/// What came of a request that the chat holds until it has something to say.
enum Waited<T> {
    Given(T),
    /// The chat has nothing more to say to it.
    Closed,
    /// The agent asks again.
    Later,
}

/// `None` when the agent does not wait any more.
async fn wait<T>(
    stream: &mut kodosi_os::ipc::Stream,
    kept: &mut Vec<u8>,
    mut answer: oneshot::Receiver<T>,
) -> Option<Waited<T>> {
    let hold = tokio::time::sleep(HOLD);
    tokio::pin!(hold);
    loop {
        tokio::select! {
            biased;
            answer = &mut answer => return Some(answer.map_or(Waited::Closed, Waited::Given)),
            () = &mut hold => {
                // From here on the chat keeps what it has for the next request.
                answer.close();
                return Some(answer.try_recv().map_or(Waited::Later, Waited::Given));
            }
            read = stream.read_buf(kept) => match read {
                Ok(more) if more > 0 && kept.len() <= MOST_KEPT => {}
                _ => return None,
            },
        }
    }
}

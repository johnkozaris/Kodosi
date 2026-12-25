//! The socket over which an agent's link tells its chat, and hears what to do.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::AsyncReadExt as _,
    sync::{Semaphore, oneshot, watch},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

use super::{
    claude, http,
    mention::{Peer, Peers},
    pictures::Cache,
    room::{ChatHandle, WeakChat},
};

const ROLE: &str = "agents";
const HOLD: Duration = Duration::from_secs(20);
const MOST_CONNECTIONS: usize = 256;
pub(super) const MOST_EVENTS: usize = 4096;
const MOST_NAME: usize = 64;
const MOST_KEPT: usize = 9 * 1024 * 1024;
const NEXT: &str = "/v1/next";

type Rooms = Arc<Mutex<HashMap<Uuid, Registration>>>;
type Variables = Vec<(&'static str, String)>;

struct Registration {
    chat: WeakChat,
    pictures: Option<Arc<Cache>>,
    _stop: tokio_util::sync::DropGuard,
}

pub(crate) struct SessionChat {
    pub(crate) handle: ChatHandle,
    pub(crate) variables: Variables,
}

impl SessionChat {
    #[cfg(test)]
    pub(crate) fn alone() -> Self {
        Self {
            handle: ChatHandle::spawn(String::new(), None, None, None),
            variables: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Links {
    rooms: Rooms,
    peers: Arc<watch::Sender<Peers>>,
    pictures: Option<Arc<Path>>,
    addresses: Arc<[(&'static str, String)]>,
    codex: Option<CodexAddresses>,
    stop: CancellationToken,
    _served: Arc<tokio_util::sync::DropGuard>,
}

#[derive(Clone)]
struct CodexAddresses {
    namespace: Arc<str>,
    #[cfg(target_os = "macos")]
    packages: Arc<super::codex_link::Packages>,
    served: TaskTracker,
}

impl Links {
    pub(crate) async fn serve(root: &Path) -> Self {
        let rooms = Rooms::default();
        let stop = CancellationToken::new();
        let pictures: Arc<Path> = crate::terminal::pictures_root(root).into();
        let (addresses, codex) = match listen(root, Arc::clone(&rooms), stop.clone()).await {
            Ok((addresses, namespace)) => (addresses, CodexAddresses::new(namespace, root).await),
            Err(error) => {
                tracing::warn!(%error, "agents cannot report to the chats of their sessions");
                (Vec::new(), None)
            }
        };
        Self {
            rooms,
            peers: Arc::new(watch::Sender::new(Peers::default())),
            pictures: Some(pictures),
            addresses: addresses.into(),
            codex,
            stop: stop.clone(),
            _served: Arc::new(stop.drop_guard()),
        }
    }

    #[cfg(test)]
    pub(crate) fn unserved() -> Self {
        let stop = CancellationToken::new();
        Self {
            rooms: Rooms::default(),
            peers: Arc::new(watch::Sender::new(Peers::default())),
            pictures: None,
            addresses: Arc::new([]),
            codex: None,
            stop: stop.clone(),
            _served: Arc::new(stop.drop_guard()),
        }
    }

    pub(crate) async fn shutdown(&self) {
        self.stop.cancel();
        self.rooms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        let Some(codex) = &self.codex else {
            return;
        };
        codex.shutdown().await;
    }

    pub(crate) fn room(&self, session: Uuid, files: PathBuf) -> SessionChat {
        let pictures = self
            .pictures
            .as_ref()
            .map(|pictures| Arc::new(Cache(pictures.join(session.to_string()))));
        let handle = ChatHandle::spawn(
            session.to_string(),
            Some(self.peers.subscribe()),
            Some(files),
            pictures.clone(),
        );
        let stop = self.stop.child_token();
        let registration = Registration {
            chat: handle.downgrade(),
            pictures: pictures.clone(),
            _stop: stop.clone().drop_guard(),
        };
        self.rooms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session, registration);
        let codex = self
            .codex
            .as_ref()
            .and_then(|codex| codex.serve(session, &handle, pictures, stop))
            .map(|address| (super::CODEX_VARIABLE, address));
        SessionChat {
            variables: self.addresses.iter().cloned().chain(codex).collect(),
            handle,
        }
    }

    pub(crate) fn retire(&self, session: Uuid) {
        self.rooms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&session);
    }

    pub(crate) fn reach(&self, peers: Vec<Peer>) {
        self.peers.send_if_modified(|known| {
            let changed = **known != peers;
            if changed {
                *known = Arc::new(peers);
            }
            changed
        });
    }

    pub(crate) fn codex_servers(&self) -> Option<String> {
        let folder = kodosi_os::ipc::private_dir(&self.codex.as_ref()?.namespace).ok()?;
        super::codex_link::address(&folder.join(super::codex_link::NAME))
    }
}

impl CodexAddresses {
    async fn new(namespace: Arc<str>, _root: &Path) -> Option<Self> {
        Self::endpoints(&namespace, Uuid::max())?;
        Some(Self {
            namespace,
            #[cfg(target_os = "macos")]
            packages: super::codex_link::Packages::open(_root).await,
            served: TaskTracker::new(),
        })
    }

    fn serve(
        &self,
        session: Uuid,
        chat: &ChatHandle,
        pictures: Option<Arc<Cache>>,
        stop: CancellationToken,
    ) -> Option<String> {
        let (endpoint, server) = Self::endpoints(&self.namespace, session)?;
        let address = super::codex_link::address(endpoint.address())?;
        self.served.spawn(super::codex_link::serve(
            endpoint,
            super::codex_link::ServerAddress {
                socket: server.address().to_owned(),
                #[cfg(target_os = "macos")]
                packages: Arc::clone(&self.packages),
            },
            chat.downgrade(),
            stop,
            pictures,
        ));
        Some(address)
    }

    async fn shutdown(&self) {
        self.served.close();
        drop(tokio::time::timeout(Duration::from_secs(3), self.served.wait()).await);
    }

    fn endpoints(
        namespace: &str,
        session: Uuid,
    ) -> Option<(kodosi_os::ipc::Endpoint, kodosi_os::ipc::Endpoint)> {
        let name = session.simple().to_string();
        let name = &name[name.len() - 16..];
        let start = super::codex_link::NAME;
        Some((
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}")).ok()?,
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}-s")).ok()?,
        ))
    }
}

async fn listen(
    root: &Path,
    rooms: Rooms,
    stop: CancellationToken,
) -> std::io::Result<(Variables, Arc<str>)> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let namespace = crate::local_host::namespace(&root);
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
        super::codex_link::end_left_servers(&folder).await;
    }
    Ok((addresses, namespace.into()))
}

fn endpoints(namespace: &str) -> std::io::Result<Vec<(&'static str, kodosi_os::ipc::Endpoint)>> {
    let mut endpoints = vec![(
        super::LINK_VARIABLE,
        kodosi_os::ipc::Endpoint::socket_file(namespace, ROLE)?,
    )];
    if cfg!(windows) {
        endpoints.push((
            super::PIPE_VARIABLE,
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
                    && events.iter().any(super::pictures::carries)
                {
                    let taken = tokio::task::spawn_blocking(move || {
                        super::pictures::take(&mut events, &folder.0);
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
                    crate::agents::antigravity_status(status, crate::identity::now_ms())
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

/// Tells the chat which conversation the agent's own app shows.
pub(crate) async fn report_shown(session: &str, conversation: &str, status: &Value) {
    const REPORT_TIME: Duration = Duration::from_secs(1);
    let Some(socket) = std::env::var_os(super::LINK_VARIABLE) else {
        return;
    };
    let body = json!({
        "v": claude::VERSION,
        "terminal": session,
        "link": "title",
        "conversation": conversation,
        "status": status,
    });
    let report = async {
        let mut stream = kodosi_os::ipc::connect_file(Path::new(&socket)).await?;
        http::ask(&mut stream, "/v1/conversation", &body).await
    };
    drop(tokio::time::timeout(REPORT_TIME, report).await);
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

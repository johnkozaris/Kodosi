//! The link of Codex: Kodosi is a second client of the server that runs for the session.

mod addresses;
mod server;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    task::JoinSet,
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use tokio_util::{io::InspectReader, sync::CancellationToken};
use uuid::Uuid;

use crate::{
    agents::Agent,
    chat::host::{
        agents::codex::{has_pictures, take_pictures},
        asks::ask_name,
        pictures::Cache,
        room::{ChatHandle, WeakChat},
    },
};

pub(super) use addresses::Addresses;
#[cfg(target_os = "macos")]
use server::Packages;
#[cfg(unix)]
pub(super) use server::end_left_servers;
use server::{Server, ServerAddress};

const START: Duration = Duration::from_secs(15);
const END: Duration = Duration::from_secs(2);
const MOST_GREETING: usize = 16 * 1024;

const NAME: &str = "codex-";

fn address(socket: &Path) -> Option<String> {
    socket.to_str().map(|path| format!("unix://{path}"))
}

async fn serve(
    endpoint: kodosi_os::ipc::Endpoint,
    server: ServerAddress,
    chat: WeakChat,
    stop: CancellationToken,
    pictures: Option<Arc<Cache>>,
) {
    let mut listener = match kodosi_os::ipc::Listener::bind(&endpoint).await {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!(%error, "a session has no address for Codex's server");
            return;
        }
    };
    loop {
        let first = tokio::select! {
            () = stop.cancelled() => return,
            () = chat.ended() => return,
            accepted = listener.accept() => match accepted {
                Ok(stream) => stream,
                Err(_) => return,
            },
        };
        let Some(room) = chat.upgrade() else {
            return;
        };
        session(first, &mut listener, &server, room, pictures.clone(), &stop).await;
    }
}

async fn session(
    first: kodosi_os::ipc::Stream,
    listener: &mut kodosi_os::ipc::Listener,
    address: &ServerAddress,
    room: ChatHandle,
    pictures: Option<Arc<Cache>>,
    stop: &CancellationToken,
) {
    let Some(start) = kodosi_os::ipc::peer_pid(&first).and_then(kodosi_pty::process_start) else {
        return;
    };
    let server = tokio::select! {
        () = stop.cancelled() => return,
        started = Server::start(&start, address) => match started {
            Ok(server) => server,
            Err(error) => {
                tracing::warn!(%error, "Codex's server did not start for a session");
                return;
            }
        }
    };
    let socket = &address.socket;
    let mut relays = JoinSet::new();
    let greeted = CancellationToken::new();
    relays.spawn(relay(first, socket.to_owned(), greeted.clone()));
    let left = stop.child_token();
    let mut ours = JoinSet::new();
    ours.spawn(follow(
        socket.to_owned(),
        room,
        left.clone(),
        pictures,
        greeted.clone(),
    ));
    let mut listens = true;
    while !relays.is_empty() {
        tokio::select! {
            () = stop.cancelled() => break,
            accepted = listener.accept(), if listens => match accepted {
                Ok(stream) => {
                    relays.spawn(relay(stream, socket.to_owned(), greeted.clone()));
                }
                Err(_) => listens = false,
            },
            _ = relays.join_next() => {}
        }
    }
    relays.abort_all();
    left.cancel();
    drop(tokio::time::timeout(END, ours.join_next()).await);
    ours.abort_all();
    server.stop().await;
}

/// Passes on what Codex and its server say to each other, and tells once the server has answered.
async fn relay(mut codex: kodosi_os::ipc::Stream, socket: PathBuf, greeted: CancellationToken) {
    let Ok(server) = kodosi_os::ipc::connect_file(&socket).await else {
        return;
    };
    let mut said = Vec::new();
    let mut server = InspectReader::new(server, |more: &[u8]| {
        if !greeted.is_cancelled() {
            said.extend_from_slice(more);
            if said.len() > MOST_GREETING || answers(&said) {
                greeted.cancel();
            }
        }
    });
    drop(tokio::io::copy_bidirectional(&mut codex, &mut server).await);
}

/// Whether the server said more than that it speaks WebSocket.
fn answers(said: &[u8]) -> bool {
    let head = said.windows(4).position(|end| end == b"\r\n\r\n");
    head.is_some_and(|head| said.len() > head + 4)
}

async fn follow(
    socket: PathBuf,
    room: ChatHandle,
    left: CancellationToken,
    pictures: Option<Arc<Cache>>,
    greeted: CancellationToken,
) {
    // The server takes the first program that greets it for its user, so Codex comes first.
    tokio::select! {
        biased;
        () = left.cancelled() => return,
        () = greeted.cancelled() => {}
    }
    let Ok(stream) = kodosi_os::ipc::connect_file(&socket).await else {
        return;
    };
    report(stream, room, left, pictures).await;
}

struct Reports {
    room: ChatHandle,
    link: String,
    batch: u64,
    pictures: Option<Arc<Cache>>,
}

impl Reports {
    async fn tell(&mut self, mut event: Value) -> bool {
        if let Some(folder) = &self.pictures
            && has_pictures(&event)
        {
            let folder = folder.clone();
            event = tokio::task::spawn_blocking(move || {
                take_pictures(&mut event, &folder.0);
                event
            })
            .await
            .unwrap_or_default();
        }
        event["t"] = crate::clock::now_ms().into();
        self.batch += 1;
        let link = self.link.clone();
        self.room.hear(link, self.batch, vec![event], None).await
    }
}

pub(super) async fn report<S>(
    stream: S,
    room: ChatHandle,
    left: CancellationToken,
    pictures: Option<Arc<Cache>>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let Some((mut server, mut reports)) = greet(stream, room.clone()).await else {
        return;
    };
    reports.pictures = pictures;
    let mut commands = room.next(reports.link.clone()).await;
    let mut decisions = JoinSet::new();
    'link: loop {
        tokio::select! {
            () = left.cancelled() => break,
            message = server.next() => {
                let Some(Ok(message)) = message else {
                    break;
                };
                let Some((event, request)) = heard(&message) else {
                    continue;
                };
                if !reports.tell(event).await {
                    break;
                }
                if let Some(id) = request
                    && let Some(ask) = ask_name(&id)
                {
                    let decision = room.decision(reports.link.clone(), ask).await;
                    decisions.spawn(async move { Some((id, decision.await.ok()?)) });
                }
            }
            given = &mut commands => {
                let Ok(given) = given else {
                    break;
                };
                for command in given {
                    if say(&mut server, &call(command)).await.is_err() {
                        break 'link;
                    }
                }
                commands = room.next(reports.link.clone()).await;
            }
            Some(decided) = decisions.join_next() => {
                if let Ok(Some((id, decision))) = decided
                    && say(&mut server, &json!({"id": id, "result": decision})).await.is_err()
                {
                    break;
                }
            }
        }
    }
    reports.tell(json!({"k": "end"})).await;
}

async fn greet<S>(stream: S, room: ChatHandle) -> Option<(WebSocketStream<S>, Reports)>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (mut server, _) = tokio_tungstenite::client_async("ws://localhost/", stream)
        .await
        .ok()?;
    let hello = json!({
        "method": "initialize",
        "id": 0,
        "params": {
            "clientInfo": {"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {
                "experimentalApi": true,
                "optOutNotificationMethods": [
                    "item/reasoning/textDelta",
                    "rawResponseItem/completed",
                    "rawResponse/completed",
                    "item/commandExecution/terminalInteraction",
                    "turn/diff/updated",
                ],
            },
        },
    });
    say(&mut server, &hello).await.ok()?;
    answer_to(&mut server, 0).await?;
    say(&mut server, &json!({"method": "initialized"}))
        .await
        .ok()?;
    let mut reports = Reports {
        room,
        link: Uuid::now_v7().to_string(),
        batch: 0,
        pictures: None,
    };
    let greeting = json!({"k": "hello", "agent": Agent::Codex.name()});
    reports.tell(greeting).await.then_some((server, reports))
}

/// A call of the chat as the server takes it.
fn call(mut command: Value) -> Value {
    let mut call = json!({"method": command["m"], "id": command["n"]});
    if !command["p"].is_null() {
        call["params"] = command["p"].take();
    }
    call
}

/// What the server says as the chat takes it, and the name of a request that waits for an answer.
fn heard(message: &Message) -> Option<(Value, Option<Value>)> {
    let Message::Text(text) = message else {
        return None;
    };
    let mut message = serde_json::from_str::<Value>(text.as_str()).ok()?;
    let mut part = |name: &str| message.get_mut(name).map(Value::take);
    let id = part("id");
    let Some(method) = part("method") else {
        let (result, error) = (part("result"), part("error"));
        return Some((
            json!({"k": "reply", "n": id?, "r": result, "e": error}),
            None,
        ));
    };
    let mut event = json!({"k": "note", "m": method, "p": part("params")});
    if let Some(id) = &id {
        event["k"] = "request".into();
        event["id"] = id.clone();
    }
    Some((event, id))
}

async fn say<S>(server: &mut WebSocketStream<S>, message: &Value) -> Result<(), ()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    server
        .send(Message::text(message.to_string()))
        .await
        .map_err(|_| ())
}

async fn answer_to<S>(server: &mut WebSocketStream<S>, id: u64) -> Option<Value>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let answer = async {
        while let Some(Ok(message)) = server.next().await {
            if let Message::Text(text) = message
                && let Ok(message) = serde_json::from_str::<Value>(text.as_str())
                && message.get("method").is_none()
                && message.get("id").and_then(Value::as_u64) == Some(id)
            {
                return Some(message);
            }
        }
        None
    };
    tokio::time::timeout(START, answer).await.ok().flatten()
}

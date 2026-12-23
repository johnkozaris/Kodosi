//! The link to the chat of the session.

use std::{io, path::PathBuf, sync::Arc};

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::super::{agent::ask_name, antigravity::unanswered, claude, http};

const MOST_BATCH: usize = 64;
const MOST_POSTED: usize = 6 * 1024 * 1024;

pub(super) struct Link {
    socket: PathBuf,
    session: String,
    id: String,
}

impl Link {
    pub(super) fn new(socket: PathBuf, session: String) -> Self {
        Self {
            socket,
            session,
            id: Uuid::now_v7().to_string(),
        }
    }

    async fn call(&self, path: &str, mut body: Value) -> io::Result<(u16, Value)> {
        body["v"] = claude::VERSION.into();
        body["terminal"] = self.session.as_str().into();
        body["link"] = self.id.as_str().into();
        let mut stream = kodosi_os::ipc::connect_file(&self.socket).await?;
        http::ask(&mut stream, path, &body).await
    }

    /// `false` when the chat does not follow this link.
    pub(super) async fn post(&self, batch: u64, events: &[Value]) -> bool {
        let body = json!({"batch": batch, "events": events});
        let posted = self.call("/v1/events", body).await;
        posted.is_ok_and(|(status, _)| status == 204)
    }
}

/// Brings the events to the chat in turn, and the answers to the questions among them back.
pub(super) async fn post(
    link: Arc<Link>,
    mut waiting: mpsc::Receiver<Value>,
    decided: mpsc::Sender<(Value, Value)>,
    lost: CancellationToken,
) {
    let mut batch = 1;
    let mut held = None;
    loop {
        let first = match held.take() {
            Some(event) => Some(event),
            None => waiting.recv().await,
        };
        let Some(first) = first else { return };
        let mut size = first.to_string().len();
        let mut events = vec![first];
        while events.len() < MOST_BATCH
            && let Ok(event) = waiting.try_recv()
        {
            size += event.to_string().len();
            if size > MOST_POSTED {
                held = Some(event);
                break;
            }
            events.push(event);
        }
        batch += 1;
        if !link.post(batch, &events).await {
            lost.cancel();
            return;
        }
        for event in events.iter().filter(|event| event["k"] == "request") {
            let method = event["m"].as_str().unwrap_or_default();
            tokio::spawn(wait_for_decision(
                Arc::clone(&link),
                event["id"].clone(),
                unanswered(method),
                decided.clone(),
            ));
        }
    }
}

async fn wait_for_decision(
    link: Arc<Link>,
    id: Value,
    unanswered: Value,
    decided: mpsc::Sender<(Value, Value)>,
) {
    let Some(ask) = ask_name(&id) else { return };
    let decision = loop {
        match link.call("/v1/ask", json!({"ask": ask})).await {
            Ok((200, mut answer)) => {
                break answer.get_mut("decision").map_or(unanswered, Value::take);
            }
            Ok((204, _)) => {}
            _ => return,
        }
    };
    drop(decided.send((id, decision)).await);
}

/// Collects what the chat wants of the server.
pub(super) async fn poll(link: Arc<Link>, commands: mpsc::Sender<Value>, lost: CancellationToken) {
    loop {
        match link.call("/v1/next", json!({})).await {
            Ok((200, answer)) => {
                for command in answer["commands"].as_array().into_iter().flatten() {
                    if commands.send(command.clone()).await.is_err() {
                        return;
                    }
                }
            }
            Ok((204, _)) => {}
            _ => {
                lost.cancel();
                return;
            }
        }
    }
}

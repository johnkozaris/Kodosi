use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};
use uuid::Uuid;

use super::{BackendClient, BackendConfig};
#[cfg(feature = "host")]
use super::{HostRequest, LocalPublication, terminal_connections::Publication, wire::SessionDto};
#[cfg(feature = "host")]
use tokio::sync::{broadcast, mpsc, watch};
#[cfg(feature = "host")]
use tokio_util::sync::CancellationToken;

pub(crate) struct Request {
    pub(crate) line: String,
    pub(crate) body: Vec<u8>,
}

/// A client of the server at `address`, with a data folder of its own.
pub(crate) fn client(address: &str) -> (tempfile::TempDir, BackendClient) {
    let root = tempfile::tempdir().unwrap();
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "kodosi-app".into(),
        scopes: vec![],
        data_root: kodosi_os::fs::canonicalize(root.path()).unwrap(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    (root, network)
}

type Answer = (u16, Value);

/// A server that lets each device in. It gives the answers that a test queued, in their order,
/// and remembers what it was asked.
pub(crate) struct Script {
    pub(crate) address: String,
    answers: Arc<Mutex<VecDeque<Answer>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Script {
    pub(crate) async fn start() -> Self {
        let answers = Arc::<Mutex<VecDeque<Answer>>>::default();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let (queued, kept) = (Arc::clone(&answers), Arc::clone(&asked));
        let address = serve(move |request| {
            admits(&request.line).unwrap_or_else(|| {
                let body = String::from_utf8_lossy(&request.body);
                let line = format!("{} {body}", request.line);
                kept.lock().unwrap().push(line.trim_end().to_owned());
                let answer = queued.lock().unwrap().pop_front();
                answer.unwrap_or((400, json!({"error": "The test has no answer for this."})))
            })
        })
        .await;
        Self {
            address,
            answers,
            asked,
        }
    }

    pub(crate) fn answers(&self, answers: impl IntoIterator<Item = Answer>) {
        self.answers.lock().unwrap().extend(answers);
    }

    /// What the server was asked since the last look, after it gave each answer.
    pub(crate) fn asked(&self) -> Vec<String> {
        assert!(self.answers.lock().unwrap().is_empty(), "an answer is left");
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

pub(crate) async fn serve(mut answer: impl FnMut(&Request) -> Answer + Send + 'static) -> String {
    serve_with(move |request| (answer(request), None)).await
}

/// Answers each request. An answer can wait until the test lets it go; the others go on.
pub(crate) async fn serve_with(
    mut answer: impl FnMut(&Request) -> (Answer, Option<oneshot::Receiver<()>>) + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (stream, request) = asked(&listener).await;
            let (answer, held) = answer(&request);
            tokio::spawn(async move {
                if let Some(held) = held {
                    drop(held.await);
                }
                reply(stream, answer).await;
            });
        }
    });
    address
}

async fn asked(listener: &TcpListener) -> (TcpStream, Request) {
    loop {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            if let Some(request) = read(&mut reader).await {
                return (reader.into_inner(), request);
            }
        }
    }
}

async fn reply(mut stream: TcpStream, (status, body): Answer) {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let reply = format!(
        "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\netag: \"answer\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    drop(stream.write_all(reply.as_bytes()).await);
    drop(stream.shutdown().await);
}

/// A session as the server lists it.
#[cfg(feature = "host")]
pub(crate) fn listed(owner: &str, device: &str, project: Option<Uuid>, people: &[&str]) -> Value {
    json!({
        "id": Uuid::now_v7(), "incarnationId": Uuid::now_v7(), "name": "Terminal", "ownerUserId": owner,
        "ownerName": "Owner", "hostDeviceId": device, "hostName": "Laptop", "projectId": project,
        "projectName": project.map(|_| "Team"), "sharedWith": people, "authorizationRevision": 1,
        "hostOnline": true, "projectSequence": u64::from(project.is_some()), "hidden": false,
        "markedUnread": false, "dosi": false
    })
}

/// That session on this computer, whose owner chose these people.
#[cfg(feature = "host")]
pub(crate) fn publication(
    listed: &Value,
    chosen: &[&str],
) -> (Publication, mpsc::Receiver<HostRequest>) {
    let reported: SessionDto = serde_json::from_value(listed.clone()).unwrap();
    let local = LocalPublication {
        session_id: reported.id,
        incarnation_id: reported.incarnation_id,
        name: reported.name.clone(),
        project_id: reported.project_id,
        project_sequence: reported.project_sequence,
        shared_with: chosen.iter().map(|&user| user.to_owned()).collect(),
        restored_from: None,
        dosi: false,
    };
    let (requests, host) = mpsc::channel(1);
    let (_, output) = broadcast::channel(1);
    let status = watch::Sender::default().subscribe();
    let ends = CancellationToken::new();
    let publication = Publication::new(local, requests, output, status, reported, ends);
    (publication, host)
}

pub(crate) fn admits(line: &str) -> Option<(u16, Value)> {
    match line {
        "GET /health/live" => Some((200, super::http::current_versions())),
        "POST /api/me/devices/challenge" => Some((
            200,
            json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
        )),
        "POST /api/me/device-sessions" => Some((200, json!({"session": "session"}))),
        _ => None,
    }
}

async fn read(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let length = head
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.ok()?;
    let line = head.lines().next()?.rsplit_once(' ')?.0.to_owned();
    Some(Request { line, body })
}

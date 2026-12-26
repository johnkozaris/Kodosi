//! The chats of this computer, and the addresses under which their agents reach them.

mod codex;
mod server;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    http,
    mention::{Peer, Peers},
    pictures::Cache,
    room::{ChatHandle, WeakChat},
    senders::Senders,
};

use codex::Addresses;

pub(super) const MOST_EVENTS: usize = 4096;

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
            handle: ChatHandle::spawn(String::new(), None, None, None, Arc::default()),
            variables: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Links {
    rooms: Rooms,
    peers: Arc<watch::Sender<Peers>>,
    pictures: Option<Arc<Path>>,
    senders: Arc<Senders>,
    addresses: Arc<[(&'static str, String)]>,
    codex: Option<Addresses>,
    stop: CancellationToken,
    _served: Arc<tokio_util::sync::DropGuard>,
}

impl Links {
    pub(crate) async fn serve(root: &Path) -> Self {
        let rooms = Rooms::default();
        let stop = CancellationToken::new();
        let pictures: Arc<Path> = crate::files::pictures_root(root).into();
        let (addresses, codex) = match server::listen(root, Arc::clone(&rooms), stop.clone()).await
        {
            Ok((addresses, namespace)) => (addresses, Addresses::new(namespace, root).await),
            Err(error) => {
                tracing::warn!(%error, "agents cannot report to the chats of their sessions");
                (Vec::new(), None)
            }
        };
        Self {
            rooms,
            peers: Arc::new(watch::Sender::new(Peers::default())),
            pictures: Some(pictures),
            senders: Arc::new(Senders::load(root)),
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
            senders: Arc::default(),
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
        self.senders.saved().await;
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
            Arc::clone(&self.senders),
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
            .map(|address| (crate::agents::CODEX_VARIABLE, address));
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
        self.codex.as_ref()?.prefix()
    }
}

/// Tells the chat which conversation the agent's own app shows.
pub(crate) async fn report_shown(session: &str, conversation: &str, status: &Value) {
    const REPORT_TIME: Duration = Duration::from_secs(1);
    let Some(socket) = std::env::var_os(super::LINK_VARIABLE) else {
        return;
    };
    let body = json!({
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

//! Who looks at a canvas from other devices, and which of them belong to its owner.

use std::collections::HashMap;

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::CanvasHandle;
use crate::{
    canvas::CanvasRequest, chat::ChatPerson, desktop::Viewer, files::SentFile, pipe::PipeEnds,
    text::Text,
};

type Reply<T> = oneshot::Sender<Result<T, Text>>;

/// Who looks at a canvas from other devices, and which of them belong to its owner.
pub(crate) struct Viewers {
    canvas: CanvasHandle,
    connected: HashMap<Uuid, Connected>,
    owner: Option<String>,
}

struct Connected {
    user: String,
    device: String,
    lifetime: CancellationToken,
}

impl Viewers {
    pub(crate) fn of(canvas: CanvasHandle) -> Self {
        Self {
            canvas,
            connected: HashMap::new(),
            owner: None,
        }
    }

    pub(crate) fn reset(&mut self, owner: Option<String>) {
        for (_, viewer) in self.connected.drain() {
            viewer.lifetime.cancel();
        }
        self.owner = owner;
    }

    pub(crate) fn prune(&mut self) {
        self.connected
            .retain(|_, viewer| !viewer.lifetime.is_cancelled());
    }

    pub(crate) fn connect(
        &mut self,
        connection: Uuid,
        user: String,
        device: String,
        lifetime: CancellationToken,
    ) -> bool {
        if lifetime.is_cancelled() {
            return false;
        }
        self.prune();
        let room = self.connected.len() < crate::limits::TERMINAL_VIEWERS_MOST
            || self.connected.contains_key(&connection);
        if room {
            self.disconnect(connection);
            let viewer = Connected {
                user,
                device,
                lifetime,
            };
            self.connected.insert(connection, viewer);
        }
        room
    }

    pub(crate) fn disconnect(&mut self, connection: Uuid) {
        if let Some(viewer) = self.connected.remove(&connection) {
            viewer.lifetime.cancel();
        }
    }

    pub(crate) fn users(&self) -> impl Iterator<Item = &String> {
        self.connected
            .values()
            .filter(|viewer| !viewer.lifetime.is_cancelled())
            .map(|viewer| &viewer.user)
    }

    pub(crate) const fn owner(&self) -> Option<&String> {
        self.owner.as_ref()
    }

    pub(crate) fn owns(&self, connection: Uuid) -> bool {
        self.owner_device(connection).is_some()
    }

    fn owner_device(&self, connection: Uuid) -> Option<Viewer> {
        let viewer = self.connected.get(&connection)?;
        let owns = self.owner.as_ref() == Some(&viewer.user)
            && !viewer.device.is_empty()
            && !viewer.lifetime.is_cancelled();
        owns.then(|| Viewer::Remote {
            connection,
            device: viewer.device.clone(),
            lifetime: viewer.lifetime.clone(),
        })
    }

    pub(crate) fn person(&self, connection: Uuid) -> String {
        self.connected
            .get(&connection)
            .map_or_else(|| connection.to_string(), |viewer| viewer.user.clone())
    }

    /// The person behind this connection, unless that is the owner.
    pub(crate) fn visitor(&self, connection: Uuid, name: String) -> Option<ChatPerson> {
        let id = self.person(connection);
        (self.owner.as_ref() != Some(&id)).then_some(ChatPerson { id, name })
    }

    pub(crate) fn open(&self, connection: Uuid, key: String, name: String, reply: Reply<PipeEnds>) {
        let (canvas, person) = (self.canvas.clone(), self.person(connection));
        let owner = self.owner_device(connection);
        tokio::spawn(async move {
            let ends = canvas
                .document(&key, connection.to_string(), person, name, owner)
                .await;
            drop(reply.send(ends));
        });
    }

    pub(crate) fn ask(
        &self,
        connection: Uuid,
        request: CanvasRequest,
        reply: Reply<serde_json::Value>,
    ) {
        let (canvas, owner) = (self.canvas.clone(), self.owner_device(connection));
        tokio::spawn(async move {
            let answer = canvas.request_from(owner, request).await;
            let answer = answer.and_then(|answer| {
                serde_json::to_value(answer).map_err(|error| Text::plain(error.to_string()))
            });
            drop(reply.send(answer));
        });
    }

    pub(crate) fn take(&self, file: SentFile, page: bool, reply: Reply<serde_json::Value>) {
        let canvas = self.canvas.clone();
        tokio::spawn(async move {
            let attached = canvas
                .attach(file, page)
                .await
                .map(|key| serde_json::json!({ "key": key }));
            drop(reply.send(attached));
        });
    }
}

pub(super) fn not_the_owner() -> Text {
    text!("Only the other devices of this computer's owner watch its screen.")
}

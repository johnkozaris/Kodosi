//! A person who looks at the chat of a session through a pipe.

use std::{path::PathBuf, sync::Arc};

use base64::Engine as _;
use bytes::Bytes;
use tokio::{
    sync::mpsc,
    task::{JoinHandle, JoinSet},
};

use super::WeakChat;
use crate::{
    chat::{
        frames::{ChatFrame, ChatRequest, PicturePart},
        host::pictures::Cache,
        items::ChatPerson,
    },
    files::{Attached, picture_part},
    pipe::{BASE64, PART_BYTES, PIPE_QUEUE, PipeEnds},
    text::Text,
};

const MOST_ID: usize = 64;
const MOST_PICTURES_AT_ONCE: usize = 8;
const SMALL_PICTURE_SIDE: u32 = 640;

/// What a person asks, with the files of a message or why they cannot be taken.
type Asked = (ChatRequest, Result<Attached, Text>);

pub(super) struct Viewer {
    /// Who it is, unless it is the owner of the session. What an owner writes needs no name.
    pub(super) visitor: Option<ChatPerson>,
    pub(super) frames: mpsc::Sender<Vec<u8>>,
    /// Whether the chat shows. One who only waits for an answer needs no news of it.
    pub(super) looks: bool,
    reader: JoinHandle<()>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Viewer {
    /// Gives the person the chat as it is, and brings what they ask to the room in turn.
    pub(super) fn open(
        id: u64,
        visitor: Option<ChatPerson>,
        first: &ChatFrame,
        room: WeakChat,
        pictures: Pictures,
    ) -> (Self, PipeEnds) {
        let (frames, receiver) = mpsc::channel(PIPE_QUEUE);
        let (sender, requests) = mpsc::channel(PIPE_QUEUE);
        drop(frames.try_send(encoded(first)));
        let reader = tokio::spawn(read(id, requests, room, pictures, frames.clone()));
        let viewer = Self {
            visitor,
            frames,
            looks: true,
            reader,
        };
        (viewer, PipeEnds { sender, receiver })
    }

    /// `false` when the person does not keep up. The pipe ends then, and a new one starts afresh.
    pub(super) fn show(&self, frame: Vec<u8>) -> bool {
        self.frames.try_send(frame).is_ok()
    }
}

async fn read(
    viewer: u64,
    mut requests: mpsc::Receiver<Vec<u8>>,
    room: WeakChat,
    pictures: Pictures,
    frames: mpsc::Sender<Vec<u8>>,
) {
    let mut showing = JoinSet::new();
    while let Some(frame) = requests.recv().await {
        let asked = tokio::task::spawn_blocking(move || read_request(&frame)).await;
        let Ok(Some((request, attached))) = asked else {
            continue;
        };
        if let ChatRequest::Picture {
            name,
            small,
            offset,
        } = request
        {
            if showing.len() == MOST_PICTURES_AT_ONCE {
                drop(showing.join_next().await);
            }
            let (pictures, frames) = (pictures.clone(), frames.clone());
            showing.spawn(async move {
                let part = pictures.part(name, small, offset).await;
                drop(frames.send(encoded(&ChatFrame::Picture(part))).await);
            });
        } else if let Some(room) = room.upgrade() {
            room.request(viewer, request, attached).await;
        } else {
            return;
        }
    }
    if let Some(room) = room.upgrade() {
        room.leave(viewer).await;
    }
}

pub(super) fn encoded(frame: &ChatFrame) -> Vec<u8> {
    serde_json::to_vec(frame).unwrap_or_default()
}

/// The pictures of a chat: what the agent showed, and what people sent.
#[derive(Clone)]
pub(super) struct Pictures {
    pub(super) shown: Option<Arc<Cache>>,
    pub(super) sent: Option<PathBuf>,
}

impl Pictures {
    async fn part(self, name: String, small: bool, offset: u64) -> PicturePart {
        let side = small.then_some(SMALL_PICTURE_SIDE);
        let asked = name.clone();
        let read = tokio::task::spawn_blocking(move || {
            let sent = self.sent.as_deref();
            picture_part(&self.shown?.0, sent, &asked, side, offset, PART_BYTES)
                .inspect_err(|error| {
                    if !matches!(error, crate::Error::NotFound) {
                        tracing::warn!(%error, "a picture of a chat was not shown");
                    }
                })
                .ok()
        });
        let (bytes, total) = read.await.ok().flatten().unwrap_or_default();
        PicturePart {
            name,
            small,
            offset,
            total,
            data: BASE64.encode(bytes),
        }
    }
}

fn read_request(frame: &[u8]) -> Option<Asked> {
    let mut request = serde_json::from_slice::<ChatRequest>(frame).ok()?;
    let ChatRequest::Send {
        destination,
        id,
        pictures,
        files,
        ..
    } = &mut request
    else {
        return Some((request, Ok(Attached::default())));
    };
    if !(1..=MOST_ID).contains(&id.len()) || destination.len() > MOST_ID {
        tracing::warn!("a chat message came with an id that it does not take");
        return None;
    }
    let decode = |data: &str| {
        BASE64
            .decode(data)
            .map(Bytes::from)
            .map_err(|_| text!("The file arrived damaged. Send it again."))
    };
    let (pictures, files) = (std::mem::take(pictures), std::mem::take(files));
    let attached = pictures
        .iter()
        .map(|data| decode(data))
        .collect::<Result<_, _>>()
        .and_then(|pictures| {
            let files = files
                .into_iter()
                .map(|file| Ok((file.name, decode(&file.data)?)));
            Attached::new(pictures, files.collect::<Result<_, _>>()?).map_err(|error| error.text())
        });
    Some((request, attached))
}

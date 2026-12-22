use std::{collections::VecDeque, io};

use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use stream::{Codec, Encoded, EncoderCommand, Region, Settings, viewer::Input};
use tokio::io::{AsyncRead, AsyncReadExt as _};

pub const VERSION: u32 = 15;
const MOST_MESSAGE: usize = 16 * 1024 * 1024;
pub const MOST_CLIPBOARD: usize = 1024 * 1024;
const JSON: u8 = 0;
const FRAME: u8 = 1;
const CAPTURED: usize = 1 + 8;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Capture {
    pub generation: u64,
    pub source: Source,
    pub size: (f64, f64),
    pub region: Option<Region>,
    pub width: u32,
    pub height: u32,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToHelper {
    Capture(Capture),
    Stop,
    Encoder {
        command: EncoderCommand,
    },
    Input {
        input: Input,
    },
    Fence {
        serial: u64,
        target: Option<WindowId>,
        writing: bool,
    },
    WindowInput {
        serial: u64,
        input: Input,
    },
    Notice {
        notice: Option<Notice>,
    },
    Ask,
    Look,
    Paste {
        text: String,
    },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub watching: String,
    pub stop: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FromHelper {
    Hello {
        token: String,
        version: u32,
        encodable: Vec<Codec>,
        largest: (u32, u32),
        access: Access,
        away: Option<Away>,
    },
    Sources {
        sources: Sources,
    },
    Access {
        access: Access,
    },
    Away {
        away: Option<Away>,
    },
    Pointer {
        generation: u64,
        pointer: Option<Pointer>,
    },
    Shape {
        shape: Shape,
    },
    Copied {
        generation: u64,
        text: String,
    },
    Stopped,
    Fenced {
        serial: u64,
        accepted: bool,
    },
    Interrupted,
    Obstructed,
    Failed {
        generation: Option<u64>,
        problem: String,
    },
    Unnoticed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Away {
    Locked,
    Asleep,
    AnotherAccount,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    pub screen: bool,
    pub input: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    pub displays: Vec<Display>,
    pub windows: Vec<Window>,
}

impl Sources {
    pub fn window(&self, id: u32) -> Option<&Window> {
        self.windows.iter().find(|window| window.id == id)
    }

    pub fn size(&self, source: Source) -> Option<(f64, f64, f64)> {
        match source {
            Source::Display { id } => self
                .displays
                .iter()
                .find(|display| display.id == id)
                .map(|display| (display.width, display.height, display.scale)),
            Source::Window { id } => self
                .window(id)
                .map(|window| (window.width, window.height, window.scale)),
        }
    }

    pub fn main(&self) -> Option<Source> {
        self.displays
            .first()
            .map(|display| Source::Display { id: display.id })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    pub id: u32,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub id: u32,
    pub native: u64,
    pub pid: u32,
    pub x: f64,
    pub y: f64,
    pub app: String,
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WindowId {
    pub id: u32,
    pub native: u64,
    pub pid: u32,
}

impl Window {
    pub fn identity(&self) -> WindowId {
        WindowId {
            id: self.id,
            native: self.native,
            pid: self.pid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    Display { id: u32 },
    Window { id: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
    pub shape: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shape {
    pub id: u64,
    pub png: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub struct CursorCache<T>(VecDeque<(u64, T)>);

impl<T> Default for CursorCache<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> CursorCache<T> {
    pub fn get(&self, id: u64) -> Option<&T> {
        self.0
            .iter()
            .rev()
            .find(|(key, _)| *key == id)
            .map(|(_, value)| value)
    }

    pub fn remember(&mut self, id: u64, value: T) {
        const LIMIT: usize = 32;
        if let Some(index) = self.0.iter().position(|(key, _)| *key == id) {
            self.0.remove(index);
        } else if self.0.len() == LIMIT {
            self.0.pop_front();
        }
        self.0.push_back((id, value));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message<T> {
    Said(T),
    Frame { generation: u64, picture: Encoded },
}

pub fn json(value: &impl Serialize) -> Bytes {
    let body = serde_json::to_vec(value).unwrap_or_default();
    let mut message = BytesMut::with_capacity(5 + body.len());
    message.put_u32(u32::try_from(1 + body.len()).unwrap_or(u32::MAX));
    message.put_u8(JSON);
    message.put_slice(&body);
    message.freeze()
}

pub fn frame(generation: u64, picture: &Encoded) -> Bytes {
    let mut message = BytesMut::with_capacity(4 + CAPTURED + picture.most_len());
    message.put_u32(0);
    message.put_u8(FRAME);
    message.put_u64(generation);
    picture.write(0, &mut message);
    let length = u32::try_from(message.len() - 4).unwrap_or(u32::MAX);
    message[..4].copy_from_slice(&length.to_be_bytes());
    message.freeze()
}

pub async fn read<T: DeserializeOwned>(
    from: &mut (impl AsyncRead + Unpin),
) -> io::Result<Option<Message<T>>> {
    let length = match from.read_u32().await {
        Ok(length) => usize::try_from(length).unwrap_or(usize::MAX),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    };
    if length == 0 || length > MOST_MESSAGE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a message of the wrong size",
        ));
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body).await?;
    let body = Bytes::from(body);
    let message = match body[0] {
        JSON => serde_json::from_slice(&body[1..]).ok().map(Message::Said),
        FRAME => body[1..].first_chunk().and_then(|generation| {
            Some(Message::Frame {
                generation: u64::from_be_bytes(*generation),
                picture: Encoded::read(body.slice(CAPTURED..))?.1,
            })
        }),
        _ => None,
    };
    message.map_or_else(
        || {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a message that does not read",
            ))
        },
        |message| Ok(Some(message)),
    )
}

#[cfg(test)]
mod tests {
    use stream::FrameKind;

    use super::*;

    #[test]
    fn a_cursor_announcement_refreshes_its_place_even_after_capture_restarts() {
        let mut host = CursorCache::default();
        for id in 0..300 {
            host.remember(id, id);
        }
        assert!(host.get(0).is_none());
        let mut fresh = CursorCache::default();
        for id in (268..300).rev().chain(300..340) {
            fresh.remember(id, ());
            host.remember(id, id);
            for old in 268..340 {
                if fresh.get(old).is_some() {
                    assert_eq!(host.get(old), Some(&old));
                }
            }
        }
    }

    #[tokio::test]
    async fn messages_and_frames_come_back_as_they_went() {
        let said = FromHelper::Pointer {
            generation: 17,
            pointer: Some(Pointer {
                x: 4.5,
                y: 9.0,
                shape: 7,
            }),
        };
        let picture = Encoded {
            codec: Codec::Hevc,
            detail: None,
            kind: FrameKind::Anchor,
            mark: Some(3),
            region: None,
            data: Bytes::from_static(&[0, 0, 0, 1, 0x26]),
        };
        let zoomed = Encoded {
            codec: Codec::H264,
            detail: Some(stream::detail::Update::reset(31, [320, 200])),
            kind: FrameKind::Delta,
            mark: None,
            region: Some(Region {
                x: 10.5,
                y: 20.0,
                width: 300.25,
                height: 200.0,
            }),
            data: Bytes::from_static(&[0, 0, 0, 1, 0x41]),
        };
        let mut written = json(&said).to_vec();
        written.extend_from_slice(&frame(11, &picture));
        written.extend_from_slice(&frame(12, &zoomed));
        let mut reading = written.as_slice();
        assert_eq!(
            read::<FromHelper>(&mut reading).await.unwrap(),
            Some(Message::Said(said))
        );
        assert_eq!(
            read::<FromHelper>(&mut reading).await.unwrap(),
            Some(Message::Frame {
                generation: 11,
                picture
            })
        );
        assert_eq!(
            read::<FromHelper>(&mut reading).await.unwrap(),
            Some(Message::Frame {
                generation: 12,
                picture: zoomed
            })
        );
        assert_eq!(read::<FromHelper>(&mut reading).await.unwrap(), None);
    }
}

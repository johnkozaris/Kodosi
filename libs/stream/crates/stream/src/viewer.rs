use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{Codec, Encoded, FrameKind, Region, detail};

pub const JSON: u8 = 0;
pub const FRAME: u8 = 1;
pub const UNCHANGED: u8 = 2;
pub const SOUND: u8 = 3;
const NUMBERED: usize = 1 + 4;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Viewer {
    pub id: String,
    pub person: String,
    pub name: String,
    pub local: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: u32,
    pub codec: Codec,
    pub kind: FrameKind,
    pub region: Option<Region>,
    pub detail: Option<detail::Update>,
    pub data: Bytes,
}

impl Frame {
    pub fn encode(&self) -> Bytes {
        let picture = Encoded {
            codec: self.codec,
            kind: self.kind,
            mark: None,
            region: self.region,
            detail: self.detail.clone(),
            data: self.data.clone(),
        };
        let mut message = BytesMut::with_capacity(NUMBERED + picture.most_len());
        message.put_u8(FRAME);
        message.put_u32(self.id);
        picture.write(0, &mut message);
        message.freeze()
    }

    pub fn decode(message: &Bytes) -> Option<Self> {
        let [FRAME, id @ ..] = *message.first_chunk::<NUMBERED>()? else {
            return None;
        };
        let (_, picture) = Encoded::read(message.slice(NUMBERED..))?;
        (!picture.is_tile()).then_some(Self {
            id: u32::from_be_bytes(id),
            codec: picture.codec,
            kind: picture.kind,
            region: picture.region,
            detail: picture.detail,
            data: picture.data,
        })
    }
}

pub const fn unchanged() -> Bytes {
    Bytes::from_static(&[UNCHANGED])
}

pub fn json(value: &impl Serialize) -> Bytes {
    let mut message = vec![JSON];
    if serde_json::to_writer(&mut message, value).is_err() {
        message.truncate(1);
    }
    message.into()
}

pub fn from_json<T: DeserializeOwned>(message: &[u8]) -> Option<T> {
    match message.split_first() {
        Some((&JSON, body)) => serde_json::from_slice(body).ok(),
        _ => None,
    }
}

/// What a viewer says about its pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Receipt {
    /// It shows this picture.
    Ack { frame: u32 },
    /// It has this part of the exact picture.
    Detail { tile: [u32; 2] },
    /// It cannot show what comes, and needs to start again.
    Keyframe,
    /// The network lost this picture.
    Lost { frame: u32 },
    /// The network carries so much for it, or nothing is known.
    Rate { bitrate: u64 },
}

/// The bits of `modifiers` in an input.
pub mod modifier {
    pub const ALT: u8 = 1;
    pub const CONTROL: u8 = 2;
    pub const META: u8 = 4;
    pub const SHIFT: u8 = 8;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Input {
    Mouse {
        action: MouseAction,
        x: f64,
        y: f64,
        #[serde(default)]
        button: MouseButton,
        #[serde(default)]
        clicks: u8,
        #[serde(default)]
        delta_x: f64,
        #[serde(default)]
        delta_y: f64,
        #[serde(default)]
        modifiers: u8,
    },
    Key {
        action: KeyAction,
        key: String,
        code: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        key_code: u32,
        #[serde(default)]
        modifiers: u8,
    },
    Text {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseAction {
    Press,
    Release,
    Move,
    Wheel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseButton {
    #[default]
    None,
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyAction {
    Down,
    Up,
}

impl Input {
    pub fn takes_control(&self) -> bool {
        !matches!(
            self,
            Self::Mouse {
                action: MouseAction::Move | MouseAction::Release,
                ..
            } | Self::Key {
                action: KeyAction::Up,
                ..
            }
        )
    }

    pub const fn releases(&self) -> bool {
        matches!(
            self,
            Self::Mouse {
                action: MouseAction::Release,
                ..
            } | Self::Key {
                action: KeyAction::Up,
                ..
            }
        )
    }

    pub fn hover(&self) -> bool {
        matches!(
            self,
            Self::Mouse {
                action: MouseAction::Move,
                button: MouseButton::None,
                modifiers: 0,
                ..
            }
        )
    }
}

#[derive(Default)]
pub struct Pressed {
    button: MouseButton,
    clicks: u8,
    at: (f64, f64),
    keys: Vec<(String, String, u32)>,
}

impl Pressed {
    pub fn idle(&self) -> bool {
        !self.dragging() && self.keys.is_empty()
    }

    pub fn dragging(&self) -> bool {
        self.button != MouseButton::None
    }

    pub fn held_keys(&self) -> usize {
        self.keys.len()
    }

    // Reject unmatched releases even if the device has regained control since
    // the press (for example, after a source change).
    pub fn accept(&mut self, input: &Input) -> bool {
        const MOST_HELD_KEYS: usize = 256;
        match input {
            Input::Mouse {
                action,
                x,
                y,
                button,
                clicks,
                ..
            } => {
                match action {
                    MouseAction::Press if *button == MouseButton::None || self.dragging() => {
                        return false;
                    }
                    MouseAction::Press => (self.button, self.clicks) = (*button, *clicks),
                    MouseAction::Release
                        if *button != self.button || self.button == MouseButton::None =>
                    {
                        return false;
                    }
                    MouseAction::Release => self.button = MouseButton::None,
                    MouseAction::Move if *button != MouseButton::None && *button != self.button => {
                        return false;
                    }
                    MouseAction::Move | MouseAction::Wheel => {}
                }
                self.at = (*x, *y);
            }
            Input::Key {
                action,
                key,
                code,
                key_code,
                ..
            } => {
                if let Some(index) = self.keys.iter().position(|(_, held, _)| held == code) {
                    self.keys.remove(index);
                } else if *action == KeyAction::Up || self.keys.len() == MOST_HELD_KEYS {
                    return false;
                }
                if *action == KeyAction::Down {
                    self.keys.push((key.clone(), code.clone(), *key_code));
                }
            }
            Input::Text { .. } => {}
        }
        true
    }

    pub fn released(self) -> impl Iterator<Item = Input> {
        let (x, y) = self.at;
        let button = (self.button != MouseButton::None).then_some(Input::Mouse {
            action: MouseAction::Release,
            x,
            y,
            button: self.button,
            clicks: self.clicks,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 0,
        });
        let keys = self
            .keys
            .into_iter()
            .rev()
            .map(|(key, code, key_code)| Input::Key {
                action: KeyAction::Up,
                key,
                code,
                text: None,
                key_code,
                modifiers: 0,
            });
        button.into_iter().chain(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_press_cannot_overwrite_the_outstanding_button() {
        let mouse = |action, button| Input::Mouse {
            action,
            x: 10.,
            y: 20.,
            button,
            clicks: 1,
            delta_x: 0.,
            delta_y: 0.,
            modifiers: 0,
        };
        let mut pressed = Pressed::default();
        assert!(!pressed.accept(&mouse(MouseAction::Press, MouseButton::None)));
        assert!(pressed.accept(&mouse(MouseAction::Press, MouseButton::Left)));
        assert!(!pressed.accept(&mouse(MouseAction::Press, MouseButton::Right)));
        assert!(!pressed.accept(&mouse(MouseAction::Release, MouseButton::Right)));
        assert_eq!(
            pressed.released().collect::<Vec<_>>(),
            [mouse(MouseAction::Release, MouseButton::Left)]
        );
    }

    #[test]
    fn disconnect_releases_each_still_held_key_once_after_repeats_and_partial_chords() {
        let keys = [
            ("Shift", "ShiftLeft", 16),
            ("Shift", "ShiftRight", 16),
            ("a", "KeyA", 65),
        ];
        for lifted in 0..1 << keys.len() {
            let mut pressed = Pressed::default();
            let mut expected = Vec::new();
            for (index, (key, code, key_code)) in keys.iter().enumerate() {
                let event = |action| Input::Key {
                    action,
                    key: key.to_string(),
                    code: code.to_string(),
                    key_code: *key_code,
                    text: None,
                    modifiers: 0,
                };
                pressed.accept(&event(KeyAction::Down));
                pressed.accept(&event(KeyAction::Down));
                if lifted & (1 << index) != 0 {
                    pressed.accept(&event(KeyAction::Up));
                } else {
                    expected.push(event(KeyAction::Up));
                }
            }
            expected.reverse();
            assert_eq!(pressed.released().collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn a_frame_has_the_header_that_viewers_read() {
        for (kind, codec, flags, byte) in [
            (FrameKind::Key, Codec::H264, 1, 0),
            (FrameKind::Anchor, Codec::H264, 2, 0),
            (FrameKind::Delta, Codec::Hevc, 0, 1),
        ] {
            let frame = Frame {
                id: 7,
                codec,
                kind,
                region: None,
                detail: None,
                data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
            };
            assert_eq!(
                &frame.encode()[..],
                &[FRAME, 0, 0, 0, 7, flags, byte, 0, 0, 0, 1, 0x65][..]
            );
        }
        let zoomed = Frame {
            id: 7,
            codec: Codec::H264,
            kind: FrameKind::Delta,
            detail: None,
            region: Some(Region {
                x: 1.0,
                y: 2.0,
                width: 0.5,
                height: -2.0,
            }),
            data: Bytes::from_static(&[0, 0, 0, 1, 0x41]),
        };
        let region = [
            0x3f, 0x80, 0, 0, 0x40, 0, 0, 0, 0x3f, 0, 0, 0, 0xc0, 0, 0, 0,
        ];
        assert_eq!(
            zoomed.encode(),
            [&[FRAME, 0, 0, 0, 7, 4, 0][..], &region, &zoomed.data].concat()
        );
        let update = detail::Update::clear(8, [1920, 1080], &[[10, 20, 32, 48]]);
        let length = u32::try_from(update.bytes().len()).unwrap().to_be_bytes();
        let changes = [&length[..], update.bytes()].concat();
        let detailed = Frame {
            kind: FrameKind::Anchor,
            codec: Codec::Hevc,
            detail: Some(update),
            ..zoomed
        };
        assert_eq!(
            detailed.encode(),
            [
                &[FRAME, 0, 0, 0, 7, 14, 1][..],
                &region,
                &changes,
                &detailed.data
            ]
            .concat()
        );
    }

    #[test]
    fn a_frame_reads_back_as_it_was_written_and_a_broken_one_not_at_all() {
        let picture = Bytes::from_static(&[0, 0, 0, 1, 0x65]);
        for (kind, codec, region) in [
            (FrameKind::Key, Codec::H264, None),
            (FrameKind::Anchor, Codec::Hevc, None),
            (
                FrameKind::Delta,
                Codec::H264,
                Some(Region {
                    x: 1.0,
                    y: 2.0,
                    width: 0.5,
                    height: -2.0,
                }),
            ),
        ] {
            let frame = Frame {
                id: u32::MAX,
                codec,
                kind,
                region,
                detail: Some(detail::Update::clear(8, [1920, 1080], &[[10, 20, 32, 48]])),
                data: picture.clone(),
            };
            assert_eq!(Frame::decode(&frame.encode()), Some(frame));
        }
        let regional = Frame {
            id: 7,
            codec: Codec::H264,
            kind: FrameKind::Delta,
            detail: None,
            region: Some(Region {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }),
            data: picture,
        }
        .encode();
        for broken in [
            regional.slice(..NUMBERED + 2 + 16),
            regional.slice(..NUMBERED + 2 + 3),
            regional.slice(..NUMBERED),
            Bytes::from_static(&[FRAME, 0, 0, 0, 7, 1, 9, 0, 0, 0, 1, 0x65]),
            Bytes::from_static(&[JSON, b'{', b'}', 0, 0, 0, 0, 0]),
        ] {
            assert_eq!(Frame::decode(&broken), None);
        }
    }
}

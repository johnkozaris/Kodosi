use bytes::{Buf as _, BufMut, Bytes};
use serde::{Deserialize, Serialize};

use crate::{Codec, detail::Update};

pub(crate) const KEY: u8 = 1;
pub(crate) const ANCHOR: u8 = 2;
const REGION: u8 = 4;
const DETAIL: u8 = 8;
const MARKED: u8 = 16;
const HEADER_MOST: usize = 1 + 1 + 2 * 2 + 8 + 4 * 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    Delta,
    Key,
    Anchor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Encoded {
    pub codec: Codec,
    pub kind: FrameKind,
    /// The width and the height of the picture.
    pub size: [u16; 2],
    pub mark: Option<u64>,
    pub region: Option<Region>,
    pub detail: Option<Update>,
    pub data: Bytes,
}

impl Encoded {
    pub fn is_tile(&self) -> bool {
        self.detail.as_ref().is_some_and(Update::is_tile)
    }

    /// The bytes of the picture itself, without its header.
    pub fn payload_len(&self) -> usize {
        self.data.len()
            + self
                .detail
                .as_ref()
                .map_or(0, |update| 4 + update.bytes().len())
    }

    /// The most bytes that `write` adds.
    pub fn most_len(&self) -> usize {
        HEADER_MOST + self.payload_len()
    }

    /// Every link carries a picture in this form, after fields of its own. A link can add flags from 32 on.
    pub fn write(&self, flags: u8, buffer: &mut impl BufMut) {
        let kind = match self.kind {
            FrameKind::Delta => 0,
            FrameKind::Key => KEY,
            FrameKind::Anchor => ANCHOR,
        };
        let has = |there: bool, flag: u8| if there { flag } else { 0 };
        buffer.put_u8(
            flags
                | kind
                | has(self.region.is_some(), REGION)
                | has(self.detail.is_some(), DETAIL)
                | has(self.mark.is_some(), MARKED),
        );
        buffer.put_u8(self.codec.wire());
        for side in self.size {
            buffer.put_u16(side);
        }
        if let Some(mark) = self.mark {
            buffer.put_u64(mark);
        }
        if let Some(region) = self.region {
            for value in [region.x, region.y, region.width, region.height] {
                buffer.put_f32(value as f32);
            }
        }
        if let Some(update) = &self.detail {
            update.write(buffer);
        }
        buffer.put_slice(&self.data);
    }

    /// The picture that `write` wrote, and the flags of its link.
    pub fn read(mut data: Bytes) -> Option<(u8, Self)> {
        let flags = data.try_get_u8().ok()?;
        let codec = Codec::from_wire(data.try_get_u8().ok()?)?;
        let kind = if flags & KEY != 0 {
            FrameKind::Key
        } else if flags & ANCHOR != 0 {
            FrameKind::Anchor
        } else {
            FrameKind::Delta
        };
        let size = [data.try_get_u16().ok()?, data.try_get_u16().ok()?];
        let mark = match flags & MARKED {
            0 => None,
            _ => Some(data.try_get_u64().ok()?),
        };
        let region = match flags & REGION {
            0 => None,
            _ => Some(Region::read(&mut data)?),
        };
        let detail = match flags & DETAIL {
            0 => None,
            _ => Some(Update::read(&mut data)?),
        };
        let picture = Self {
            codec,
            kind,
            size,
            mark,
            region,
            detail,
            data,
        };
        (picture.data.is_empty() == picture.is_tile())
            .then_some((flags & !(KEY | ANCHOR | REGION | DETAIL | MARKED), picture))
    }
}

/// Whether a number comes before another, or is the same. Numbers start again after the last.
pub fn precedes(earlier: u32, later: u32) -> bool {
    later.wrapping_sub(earlier) < u32::MAX / 2
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Region {
    fn read(data: &mut Bytes) -> Option<Self> {
        let mut value = || data.try_get_f32().ok().map(f64::from);
        Some(Self {
            x: value()?,
            y: value()?,
            width: value()?,
            height: value()?,
        })
    }
}

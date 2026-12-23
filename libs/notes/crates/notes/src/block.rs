use std::{num::NonZeroU8, sync::Arc};

use base64::Engine as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::ink::{Color, Stroke, StrokeId, Tool};

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
static BASE64: std::sync::LazyLock<base64::engine::Simd> = std::sync::LazyLock::new(|| {
    base64::engine::Simd::standard(base64::engine::general_purpose::PAD)
});
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
use base64::engine::general_purpose::STANDARD as BASE64;

pub(crate) const SEAL_AT: usize = 64 * 1024;
/// So many numbers of a stroke stand together. A longer stroke goes in several pieces.
pub(crate) const FRAGMENT: usize = 8192 * 3;
const MAX_BLOCK: usize = SEAL_AT + 5 * FRAGMENT + 32;

const COLORS: [Option<Color>; 7] = [
    None,
    Some(Color::Blue),
    Some(Color::Red),
    Some(Color::Green),
    Some(Color::Orange),
    Some(Color::Purple),
    Some(Color::Yellow),
];
const COLOR: u8 = 7;
const MARKER: u8 = 8;
const ROW: u8 = 16;

/// Strokes in few bytes, once as the text that is stored and once as they are.
#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    encoded: Arc<str>,
    pub(crate) strokes: Arc<[Stroke]>,
}

impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.encoded == other.encoded
    }
}

impl Eq for Block {}

impl Serialize for Block {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encoded)
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        Self::decode(encoded).ok_or_else(|| de::Error::custom("invalid ink block"))
    }
}

impl Block {
    pub(crate) fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.encoded.trim_end_matches('=').len() * 3 / 4
    }

    fn decode(encoded: String) -> Option<Self> {
        if encoded.len() > MAX_BLOCK.div_ceil(3) * 4 {
            return None;
        }
        let data = BASE64.decode(&encoded).ok()?;
        if data.len() > MAX_BLOCK {
            return None;
        }
        let mut bytes = data.as_slice();
        let mut strokes = Vec::new();
        while !bytes.is_empty() {
            strokes.push(read_stroke(&mut bytes)?);
        }
        Some(Self {
            encoded: encoded.into(),
            strokes: strokes.into(),
        })
    }
}

/// A block that still takes strokes.
#[derive(Default)]
pub(crate) struct Open {
    bytes: Vec<u8>,
    strokes: Vec<Stroke>,
}

impl Open {
    pub(crate) fn resume(block: &Block) -> Option<Self> {
        Some(Self {
            bytes: BASE64.decode(block.encoded.as_bytes()).ok()?,
            strokes: block.strokes.to_vec(),
        })
    }

    pub(crate) fn add(&mut self, stroke: Stroke) {
        write_stroke(&mut self.bytes, &stroke);
        self.strokes.push(stroke);
    }

    pub(crate) fn is_full(&self) -> bool {
        self.bytes.len() >= SEAL_AT
    }

    pub(crate) fn close(&mut self) -> Option<Block> {
        if self.strokes.is_empty() {
            return None;
        }
        let encoded = BASE64.encode(&self.bytes).into();
        self.bytes.clear();
        Some(Block {
            encoded,
            strokes: std::mem::take(&mut self.strokes).into(),
        })
    }
}

fn write_stroke(out: &mut Vec<u8>, stroke: &Stroke) {
    out.extend_from_slice(&stroke.id.0.to_le_bytes());
    write_number(out, stroke.width);
    out.push(stroke.subunits.map_or(0, NonZeroU8::get));
    let color = COLORS.iter().position(|color| *color == stroke.color);
    let marker = if stroke.tool.is_some() { MARKER } else { 0 };
    let row = if stroke.row.is_some() { ROW } else { 0 };
    out.push(color.unwrap_or_default() as u8 | marker | row);
    if let Some(row) = stroke.row {
        write_number(out, row);
    }
    write_number(out, stroke.points.len() as u32);
    for (at, &n) in stroke.points.iter().enumerate() {
        // Steps go both ways, a pressure does not.
        let raw = if at % 3 == 2 { n } else { (n << 1) ^ (n >> 31) };
        write_number(out, raw as u32);
    }
}

fn read_stroke(bytes: &mut &[u8]) -> Option<Stroke> {
    let id = u64::from_le_bytes(bytes.split_off(..8)?.try_into().ok()?);
    let width = read_number(bytes)?;
    let subunits = NonZeroU8::new(*bytes.split_off_first()?);
    let flags = *bytes.split_off_first()?;
    if id >= 1 << 53 || flags >= 2 * ROW {
        return None;
    }
    let row = if flags & ROW == 0 {
        None
    } else {
        Some(read_number(bytes)?)
    };
    let count = read_number(bytes)? as usize;
    if count == 0 || !count.is_multiple_of(3) || count > FRAGMENT || count > bytes.len() {
        return None;
    }
    let mut points = Vec::with_capacity(count);
    for at in 0..count {
        let raw = read_number(bytes)?;
        points.push(if at % 3 == 2 {
            raw as i32
        } else {
            ((raw >> 1) as i32) ^ -((raw & 1) as i32)
        });
    }
    Some(Stroke {
        id: StrokeId(id),
        width,
        subunits,
        color: *COLORS.get((flags & COLOR) as usize)?,
        tool: (flags & MARKER != 0).then_some(Tool::Marker),
        row,
        points: points.into(),
    })
}

fn write_number(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn read_number(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let byte = *bytes.split_off_first()?;
        if shift == 28 && byte > 15 {
            return None;
        }
        value |= u32::from(byte & 127) << shift;
        if byte < 128 {
            return Some(value);
        }
    }
    None
}

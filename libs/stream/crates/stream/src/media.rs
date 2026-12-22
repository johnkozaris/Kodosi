mod receive;
mod send;

use std::time::Duration;

use bytes::{BufMut, Bytes, BytesMut};

use crate::{frame, viewer};

pub use receive::Unpacker;
pub use send::{Packer, Target};

pub const SHARD: u8 = 0x01;
pub const REPORT: u8 = 0x02;
pub const SOUND: u8 = 0x03;
pub const REPORT_EVERY: Duration = Duration::from_millis(5);
const SHARD_HEADER: usize = 1 + 2 + 2 + 2 + 2 + 2 + 4;
const REPORT_HEADER: usize = 1 + 2 + 1;
const ENTRY_HEADER: usize = 2 + 1 + 2;
const COMPLETE: u8 = 0;
const LOST: u8 = 1;
const MISSING: u8 = 2;
const LEAST_WAIT: Duration = Duration::from_millis(33);
const WAIT_MARGIN: Duration = Duration::from_millis(10);
const LONGEST_FRAME: Duration = Duration::from_secs(4);
const MOST_SHARDS: usize = 32_768;
pub const MOST_FRAME_BYTES: usize = 8 * 1024 * 1024;

fn frame_wait(rtt: Duration) -> Duration {
    (rtt * 3 / 2 + WAIT_MARGIN).max(LEAST_WAIT)
}

pub fn route(datagram: &[u8]) -> Option<(u8, u16)> {
    let kind = *datagram.first()?;
    let flow = u16::from_be_bytes(datagram.get(1..3)?.try_into().ok()?);
    Some((kind, flow))
}

pub fn sound(flow: u16, message: &[u8]) -> Bytes {
    let mut packet = BytesMut::with_capacity(3 + message.len());
    packet.put_u8(SOUND);
    packet.put_u16(flow);
    packet.put_slice(message);
    packet.freeze()
}

pub fn take_sound(flow: u16, datagram: &Bytes) -> Option<Bytes> {
    if route(datagram) != Some((SOUND, flow)) {
        return None;
    }
    let message = datagram.slice(3..);
    crate::sound::Packet::decode(&message)?;
    Some(message)
}

pub fn frame_id(message: &[u8]) -> Option<u32> {
    if message.first() != Some(&viewer::FRAME) {
        return None;
    }
    Some(u32::from_be_bytes(message.get(1..5)?.try_into().ok()?))
}

pub fn greeting(flow: u16) -> Bytes {
    let mut report = BytesMut::with_capacity(REPORT_HEADER);
    report.put_u8(REPORT);
    report.put_u16(flow);
    report.put_u8(0);
    report.freeze()
}

#[derive(Debug, Clone, Copy)]
pub struct Link {
    pub rtt: Duration,
    pub pacing: u64,
    pub ahead: usize,
}

fn part_bytes(length: usize, originals: usize) -> usize {
    (length.div_ceil(originals.max(1)) + 1) & !1
}

#[derive(Clone, Copy)]
struct Header {
    flow: u16,
    frame: u16,
    index: u16,
    originals: u16,
    recoveries: u16,
    length: u32,
}

impl Header {
    fn shard(&self, piece: &[u8], length: usize) -> Bytes {
        let mut shard = BytesMut::with_capacity(SHARD_HEADER + length);
        shard.put_u8(SHARD);
        shard.put_u16(self.flow);
        shard.put_u16(self.frame);
        shard.put_u16(self.index);
        shard.put_u16(self.originals);
        shard.put_u16(self.recoveries);
        shard.put_u32(self.length);
        shard.put_slice(piece);
        shard.resize(SHARD_HEADER + length, 0);
        shard.freeze()
    }

    fn read(datagram: &[u8]) -> Option<(Self, &[u8])> {
        let field = |at: usize| -> Option<u16> {
            Some(u16::from_be_bytes(
                datagram.get(at..at + 2)?.try_into().ok()?,
            ))
        };
        if *datagram.first()? != SHARD {
            return None;
        }
        let header = Self {
            flow: field(1)?,
            frame: field(3)?,
            index: field(5)?,
            originals: field(7)?,
            recoveries: field(9)?,
            length: u32::from_be_bytes(datagram.get(11..15)?.try_into().ok()?),
        };
        let piece = &datagram[SHARD_HEADER..];
        let originals = usize::from(header.originals);
        let shards = originals + usize::from(header.recoveries);
        let length = usize::try_from(header.length).ok()?;
        if length > MOST_FRAME_BYTES || originals == 0 {
            return None;
        }
        let size = part_bytes(length, originals);
        let expected = if header.recoveries == 0 {
            length
                .saturating_sub(usize::from(header.index).saturating_mul(size))
                .min(size)
        } else {
            size
        };
        let valid = shards <= MOST_SHARDS
            && usize::from(header.index) < shards
            && originals <= length.div_ceil(2).max(1)
            && piece.len() == expected;
        valid.then_some((header, piece))
    }

    fn length(&self) -> usize {
        usize::try_from(self.length).unwrap_or(usize::MAX)
    }
}

fn starts_over(message: &[u8]) -> bool {
    message.first() == Some(&viewer::FRAME)
        && message
            .get(5)
            .is_some_and(|flags| flags & (frame::KEY | frame::ANCHOR) != 0)
}

#[cfg(test)]
mod tests;

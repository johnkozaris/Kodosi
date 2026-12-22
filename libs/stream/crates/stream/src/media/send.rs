use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use bytes::Bytes;
use reed_solomon_simd::ReedSolomonEncoder;

use super::{
    COMPLETE, ENTRY_HEADER, Header, LEAST_WAIT, LONGEST_FRAME, LOST, Link, MOST_FRAME_BYTES,
    MOST_SHARDS, REPORT, REPORT_HEADER, SHARD_HEADER, frame_id, frame_wait, part_bytes,
    starts_over,
};

const REPORT_MARGIN: Duration = Duration::from_millis(250);
pub(super) const LOSSY_FOR: Duration = Duration::from_millis(400);
pub(super) const RECENT_LOSS: Duration = Duration::from_secs(10);
const LEAST_PARITY: f64 = 0.1;
const MOST_PARITY: f64 = 0.5;
pub(super) const PACKET_BYTES: usize = 40;

pub struct Packer {
    flow: u16,
    pub(super) next: u16,
    pub(super) frames: VecDeque<Packed>,
    pub(super) again: VecDeque<Again>,
    protection: Protection,
    lost: Vec<u32>,
}

pub(super) struct Packed {
    frame: u16,
    id: Option<u32>,
    starts_over: bool,
    queued_at: Instant,
    pub(super) deadline: Instant,
    answer: Duration,
    pub(super) shards: Vec<Bytes>,
    first_sent_at: Instant,
    pub(super) sent_at: Vec<Instant>,
    last_sent_at: Option<Instant>,
    pub(super) recoveries: usize,
    rest: Rest,
    told: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rest {
    Waits,
    Dropped,
    Passed,
}

impl Packed {
    fn supersede(&mut self) {
        self.rest = Rest::Passed;
        self.shards = Vec::new();
        self.sent_at = Vec::new();
    }

    fn report_shortfall(&mut self, lost: &mut Vec<u32>) {
        if self.unsent().len() > self.recoveries && !self.told {
            self.told = true;
            lost.extend(self.id);
        }
    }

    pub(super) fn forget_at(&self) -> Instant {
        self.deadline
            .max(self.last_sent_at.unwrap_or(self.deadline))
            + self.answer
    }

    fn retry_until(&self, rtt: Duration) -> Instant {
        let arrival = self.first_sent_at + LONGEST_FRAME.saturating_sub(rtt / 2);
        self.forget_at().min(arrival)
    }

    pub(super) fn unsent(&self) -> &[Bytes] {
        if self.rest == Rest::Waits {
            &self.shards[self.sent_at.len()..]
        } else {
            &[]
        }
    }
}

pub(super) struct Again {
    frame: u16,
    indices: VecDeque<usize>,
    asked_at: Instant,
    until: Instant,
}

impl Packer {
    pub fn new(flow: u16) -> Self {
        Self {
            flow,
            next: 0,
            frames: VecDeque::new(),
            again: VecDeque::new(),
            protection: Protection::default(),
            lost: Vec::new(),
        }
    }

    pub fn pack(&mut self, message: &[u8], datagram_bytes: usize, link: Link, now: Instant) {
        self.expire(now);
        let id = frame_id(message);
        if message.len() > MOST_FRAME_BYTES {
            self.lost.extend(id);
            return;
        }
        let starts_over = starts_over(message);
        if starts_over {
            for earlier in &mut self.frames {
                earlier.supersede();
            }
            self.again.clear();
        }
        let frame = self.next;
        self.next = self.next.wrapping_add(1);
        let room = shard_capacity(datagram_bytes);
        let originals = message.len().div_ceil(room.max(2)).clamp(1, MOST_SHARDS);
        let ahead = self.waiting_bytes().saturating_add(link.ahead);
        let shard_bytes = part_bytes(message.len(), originals);
        let packet_bytes = shard_bytes + SHARD_HEADER + PACKET_BYTES;
        let parity = self
            .protection
            .parity(originals, packet_bytes, link, ahead, now)
            .min(MOST_SHARDS - originals);
        let piece = |index: usize| {
            let start = (index * shard_bytes).min(message.len());
            &message[start..(start + shard_bytes).min(message.len())]
        };
        let mut encoder = if parity == 0 {
            None
        } else {
            ReedSolomonEncoder::new(originals, parity, shard_bytes).ok()
        };
        let encoded = encoder.as_mut().and_then(|encoder| {
            for index in 0..originals {
                let bytes = piece(index);
                if bytes.len() == shard_bytes {
                    encoder.add_original_shard(bytes).ok()?;
                } else {
                    let mut padded = vec![0; shard_bytes];
                    padded[..bytes.len()].copy_from_slice(bytes);
                    encoder.add_original_shard(padded).ok()?;
                }
            }
            encoder.encode().ok()
        });
        let recoveries = if encoded.is_some() { parity } else { 0 };
        let count = |shards: usize| u16::try_from(shards).unwrap_or(u16::MAX);
        let header = Header {
            flow: self.flow,
            frame,
            index: 0,
            originals: count(originals),
            recoveries: count(recoveries),
            length: u32::try_from(message.len()).unwrap_or(u32::MAX),
        };
        let mut shards = Vec::with_capacity(originals + recoveries);
        let extra = encoded.iter().flat_map(|result| result.recovery_iter());
        for (index, bytes) in (0..originals).map(piece).chain(extra).enumerate() {
            let length = if recoveries == 0 {
                bytes.len()
            } else {
                shard_bytes
            };
            shards.push(
                Header {
                    index: count(index),
                    ..header
                }
                .shard(bytes, length),
            );
        }
        let own: usize = shards.iter().map(|shard| shard.len() + PACKET_BYTES).sum();
        let crossing = crossing(ahead.saturating_add(own), link.pacing);
        let deadline = now + (crossing + frame_wait(link.rtt)).min(LONGEST_FRAME);
        self.frames.push_back(Packed {
            frame,
            id,
            starts_over,
            queued_at: now,
            deadline,
            answer: frame_wait(link.rtt) + link.rtt + REPORT_MARGIN,
            shards,
            first_sent_at: now,
            sent_at: Vec::new(),
            last_sent_at: None,
            recoveries,
            rest: Rest::Waits,
            told: false,
        });
    }

    pub fn next(&mut self, now: Instant) -> Option<Bytes> {
        self.expire(now);
        if let Some(again) = self.again.front() {
            let packed = self
                .frames
                .iter()
                .find(|packed| packed.frame == again.frame)?;
            return packed.shards.get(*again.indices.front()?).cloned();
        }
        self.frames
            .iter()
            .find_map(|packed| packed.unsent().first().cloned())
    }

    pub fn sent(&mut self, now: Instant) {
        if let Some(again) = self.again.front_mut() {
            if let Some(packed) = self
                .frames
                .iter_mut()
                .find(|packed| packed.frame == again.frame)
                && let Some(index) = again.indices.pop_front()
            {
                packed.sent_at[index] = now;
                packed.last_sent_at = Some(now);
            }
            if again.indices.is_empty() {
                self.again.pop_front();
            }
            return;
        }
        if let Some(packed) = self
            .frames
            .iter_mut()
            .find(|packed| !packed.unsent().is_empty())
        {
            if packed.sent_at.is_empty() {
                packed.first_sent_at = now;
            }
            packed.sent_at.push(now);
            packed.last_sent_at = Some(now);
        }
    }

    pub fn wake(&self) -> Option<Instant> {
        let unsent = self
            .frames
            .iter()
            .filter(|packed| !packed.unsent().is_empty())
            .map(|packed| packed.deadline);
        let again = self.again.iter().map(|again| again.until);
        let forget = self.frames.iter().map(Packed::forget_at);
        unsent.chain(again).chain(forget).min()
    }

    pub fn waited(&self, now: Instant) -> Duration {
        let packed = self
            .frames
            .iter()
            .find(|packed| !packed.unsent().is_empty())
            .map(|packed| packed.queued_at);
        let again = self.again.front().map(|again| again.asked_at);
        packed
            .into_iter()
            .chain(again)
            .min()
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }

    pub fn report(&mut self, report: &[u8], now: Instant, rtt: Duration) {
        for entry in entries(report) {
            let Some(position) = self
                .frames
                .iter()
                .position(|packed| packed.frame == entry.frame)
            else {
                continue;
            };
            match entry.state {
                COMPLETE => {
                    self.protection.delivered();
                    if self.frames[position].starts_over {
                        for passed in self.frames.range_mut(..position) {
                            passed.told = true;
                        }
                    }
                    self.settle(position);
                }
                LOST => self.give_up(position, now),
                _ => self.resend(position, &entry.indices, now, rtt),
            }
        }
    }

    pub fn lost(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.lost)
    }

    pub fn end(&mut self) -> Vec<u32> {
        let unreported = self.frames.drain(..).filter(|packed| !packed.told);
        let lost = unreported
            .filter_map(|packed| packed.id)
            .collect::<Vec<_>>();
        self.again.clear();
        std::mem::take(&mut self.lost)
            .into_iter()
            .chain(lost)
            .collect()
    }

    pub(super) fn resend(
        &mut self,
        position: usize,
        indices: &[usize],
        now: Instant,
        rtt: Duration,
    ) {
        let packed = &self.frames[position];
        if packed.rest == Rest::Passed {
            return;
        }
        let gone = |index: &usize| {
            packed
                .sent_at
                .get(*index)
                .is_some_and(|at| now >= *at + rtt)
        };
        let mut missing: VecDeque<usize> = if indices.is_empty() {
            (0..packed.sent_at.len()).filter(gone).collect()
        } else {
            indices.iter().copied().filter(gone).collect()
        };
        if missing.is_empty() {
            return;
        }
        let mut pending = self
            .again
            .iter()
            .filter(|batch| batch.frame == packed.frame);
        if let [index] = indices {
            if pending.any(|batch| batch.indices.contains(index)) {
                return;
            }
        } else if !indices.is_empty() || !self.again.is_empty() {
            let mut queued = vec![false; packed.sent_at.len()];
            for batch in pending {
                for &index in &batch.indices {
                    queued[index] = true;
                }
            }
            missing.retain(|&index| !std::mem::replace(&mut queued[index], true));
            if missing.is_empty() {
                return;
            }
        }
        let fraction = missing.len() as f64 / packed.shards.len() as f64;
        self.protection.lost(fraction, now);
        let until = packed.retry_until(rtt).min(now + rtt);
        if packed.told || until <= now {
            return;
        }
        self.again.push_back(Again {
            frame: packed.frame,
            indices: missing,
            asked_at: now,
            until,
        });
    }

    fn give_up(&mut self, position: usize, now: Instant) {
        let Some(missed) = self.frames.remove(position) else {
            return;
        };
        if missed.rest == Rest::Waits {
            self.protection.lost(1.0, now);
        }
        if !missed.told {
            self.lost.extend(missed.id);
        }
        let mut last = missed.frame;
        if missed.rest != Rest::Passed
            && let Some(mut id) = missed.id
        {
            for next in self.frames.range_mut(position..) {
                id = id.wrapping_add(1);
                if next.starts_over || next.id != Some(id) {
                    break;
                }
                next.report_shortfall(&mut self.lost);
                next.supersede();
                last = next.frame;
            }
        }
        let span = last.wrapping_sub(missed.frame);
        self.again
            .retain(|again| again.frame.wrapping_sub(missed.frame) > span);
    }

    pub(super) fn settle(&mut self, position: usize) {
        if let Some(settled) = self.frames.remove(position) {
            self.again.retain(|again| again.frame != settled.frame);
        }
    }

    fn expire(&mut self, now: Instant) {
        let mut position = 0;
        while let Some(packed) = self.frames.get_mut(position) {
            if !packed.unsent().is_empty() && packed.deadline <= now {
                packed.report_shortfall(&mut self.lost);
                packed.rest = Rest::Dropped;
                if packed.told {
                    self.give_up(position, now);
                    continue;
                }
            }
            position += 1;
        }
        self.again.retain(|again| again.until > now);
        let lost = &mut self.lost;
        self.frames.retain(|packed| {
            let overdue = now >= packed.forget_at();
            if overdue && !packed.told {
                lost.extend(packed.id);
            }
            !overdue
        });
    }

    pub(super) fn waiting_bytes(&self) -> usize {
        let unsent = self.frames.iter().flat_map(Packed::unsent);
        let again = self
            .again
            .iter()
            .filter_map(|batch| {
                let frame = self
                    .frames
                    .iter()
                    .find(|packed| packed.frame == batch.frame)?;
                Some(batch.indices.iter().map(|&index| &frame.shards[index]))
            })
            .flatten();
        unsent
            .chain(again)
            .map(|shard| shard.len() + PACKET_BYTES)
            .sum()
    }
}

fn crossing(bytes: usize, pacing: u64) -> Duration {
    let bits = u64::try_from(bytes).unwrap_or(u64::MAX).saturating_mul(8);
    Duration::from_micros(bits.saturating_mul(1_000_000) / pacing.max(1))
}

/// `reed_solomon_simd` accepts only shards of an even number of bytes.
pub(super) fn shard_capacity(datagram_bytes: usize) -> usize {
    datagram_bytes.saturating_sub(SHARD_HEADER) & !1
}

#[derive(Default)]
pub(super) struct Protection {
    lossy_until: Option<Instant>,
    loss: f64,
}

impl Protection {
    pub(super) fn parity(
        &self,
        originals: usize,
        packet_bytes: usize,
        link: Link,
        ahead: usize,
        now: Instant,
    ) -> usize {
        if self.lossy_until.is_some_and(|until| now < until) {
            let ratio = (2.0 * self.loss).clamp(LEAST_PARITY, MOST_PARITY);
            let parity = (originals as f64 * ratio).ceil() as usize;
            return parity.clamp(1, MOST_SHARDS);
        }

        if originals < 10 || link.rtt < LEAST_WAIT || link.pacing == 0 {
            return 0;
        }
        if originals >= 20 {
            return if crossing(ahead, link.pacing) < LEAST_WAIT / 2 {
                originals / 10
            } else {
                0
            };
        }

        let recent = self
            .lossy_until
            .is_some_and(|until| now < until + RECENT_LOSS);
        let total = ahead.saturating_add(packet_bytes * (originals + 1));
        usize::from(recent && crossing(total, link.pacing) <= crate::Pace::Acting.frame_time() / 2)
    }

    pub(super) fn lost(&mut self, fraction: f64, now: Instant) {
        self.loss = 0.2f64.mul_add(fraction.clamp(0.0, 1.0), 0.8 * self.loss);
        self.lossy_until = Some(now + LOSSY_FOR);
    }

    fn delivered(&mut self) {
        self.loss *= 0.98;
    }
}

pub(super) struct Entry {
    pub(super) frame: u16,
    pub(super) state: u8,
    pub(super) indices: Vec<usize>,
}

pub(super) fn entries(report: &[u8]) -> Vec<Entry> {
    let mut entries = Vec::new();
    if report.first() != Some(&REPORT) || report.len() < REPORT_HEADER {
        return entries;
    }
    let count = report[REPORT_HEADER - 1];
    let mut rest = &report[REPORT_HEADER..];
    for _ in 0..count {
        let Some(head) = rest.get(..ENTRY_HEADER) else {
            break;
        };
        let frame = u16::from_be_bytes([head[0], head[1]]);
        let state = head[2];
        let listed = usize::from(u16::from_be_bytes([head[3], head[4]]));
        let Some(list) = rest.get(ENTRY_HEADER..ENTRY_HEADER + 2 * listed) else {
            break;
        };
        let indices = list
            .as_chunks::<2>()
            .0
            .iter()
            .map(|index| usize::from(u16::from_be_bytes(*index)))
            .collect();
        entries.push(Entry {
            frame,
            state,
            indices,
        });
        rest = &rest[ENTRY_HEADER + 2 * listed..];
    }
    entries
}

#[derive(Debug, Default)]
pub struct Target {
    rate_adjust_factor: f64,
    frame_size_dev: f64,
}

const RATE_ADJUST_GAIN: f64 = 1.0 / 16.0;
const FRAME_SIZE_DEV_ALPHA: f64 = 1.0 / 64.0;

impl Target {
    pub fn frame(&mut self, bytes: usize, queued: Duration, period: Duration, bitrate: f64) {
        let period = period.as_secs_f64().max(0.001);
        let error = (queued.as_secs_f64() - period / 4.0) / period;
        self.rate_adjust_factor = error
            .mul_add(RATE_ADJUST_GAIN, self.rate_adjust_factor)
            .clamp(0.0, 0.5);
        let nominal = bitrate * period / 8.0;
        if nominal > 0.0 {
            let deviation = ((bytes as f64 - nominal) / nominal).max(0.0);
            self.frame_size_dev = FRAME_SIZE_DEV_ALPHA
                .mul_add(
                    deviation,
                    (1.0 - FRAME_SIZE_DEV_ALPHA) * self.frame_size_dev,
                )
                .min(0.2);
        }
    }

    pub fn bitrate(&self, carried: u64) -> u64 {
        (carried as f64 / (1.2 + self.rate_adjust_factor + self.frame_size_dev)) as u64
    }
}

use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use bytes::{BufMut, Bytes, BytesMut};
use reed_solomon_simd::ReedSolomonDecoder;

use super::{
    COMPLETE, ENTRY_HEADER, Header, LEAST_WAIT, LONGEST_FRAME, LOST, MISSING, REPORT,
    REPORT_HEADER, SHARD_HEADER, WAIT_MARGIN, frame_wait, part_bytes, starts_over,
};

pub(super) const QUIET: Duration = Duration::from_millis(3);
const QUIET_GAPS: u32 = 2;
pub(super) const MOST_HELD: usize = 32 * 1024 * 1024;
const MOST_LISTED: usize = 1024;
pub(super) const MOST_FRAMES: u64 = 512;

pub struct Unpacker {
    flow: u16,
    pub(super) frames: BTreeMap<u64, Assembly>,
    next: Option<u64>,
    newest: Option<u64>,
    asked_absent: BTreeMap<u64, Instant>,
    pub(super) finished: VecDeque<(u64, u8)>,
    pub(super) held: usize,
    spacing: Duration,
    rtt: Duration,
}

pub(super) struct Assembly {
    originals: usize,
    recoveries: usize,
    length: usize,
    shards: Vec<Option<Bytes>>,
    bytes: usize,
    arrived: usize,
    first_at: Instant,
    last_at: Instant,
    highest: usize,
    widest: Duration,
    asked_at: Option<Instant>,
    whole: Option<Bytes>,
}

impl Assembly {
    fn new(header: &Header, now: Instant) -> Self {
        Self {
            originals: usize::from(header.originals),
            recoveries: usize::from(header.recoveries),
            length: header.length(),
            shards: vec![None; Self::slots(header)],
            bytes: 0,
            arrived: 0,
            first_at: now,
            last_at: now,
            highest: usize::from(header.index),
            widest: Duration::ZERO,
            asked_at: None,
            whole: None,
        }
    }

    fn slots(header: &Header) -> usize {
        usize::from(header.originals) + usize::from(header.recoveries)
    }

    fn cost(header: &Header) -> usize {
        Self::slots(header) * size_of::<Option<Bytes>>()
    }

    fn held(&self) -> usize {
        self.whole.as_ref().map_or_else(
            || self.shards.len() * size_of::<Option<Bytes>>() + self.bytes,
            Bytes::len,
        )
    }

    fn of(&self, header: &Header) -> bool {
        self.originals == usize::from(header.originals)
            && self.recoveries == usize::from(header.recoveries)
            && self.length == header.length()
    }

    fn take(&mut self, index: usize, piece: Bytes, now: Instant, rtt: Duration) {
        if self.whole.is_some() {
            return;
        }
        let Some(slot) = self.shards.get_mut(index) else {
            return;
        };
        if slot.is_some() {
            return;
        }
        self.bytes += piece.len();
        *slot = Some(piece);
        let resent = self.asked_at.is_some_and(|at| now >= at + rtt);
        if self.arrived > 0 && index > self.highest && !resent {
            self.widest = self.widest.max(now.saturating_duration_since(self.last_at));
        }
        self.highest = self.highest.max(index);
        self.arrived += 1;
        self.last_at = now;
        if self.arrived < self.originals {
            return;
        }
        self.whole = self.assemble();
        if self.whole.is_some() {
            self.shards = Vec::new();
            self.bytes = 0;
        }
    }

    fn assemble(&self) -> Option<Bytes> {
        let (originals, parity) = self.shards.split_at(self.originals);
        if let [Some(only)] = originals {
            return Some(only.slice(..self.length));
        }

        let mut decoder;
        let restored = if originals.iter().all(Option::is_some) {
            None
        } else {
            let width = part_bytes(self.length, self.originals);
            decoder = ReedSolomonDecoder::new(self.originals, self.recoveries, width).ok()?;
            for (index, shard) in originals.iter().enumerate() {
                if let Some(shard) = shard {
                    decoder.add_original_shard(index, shard).ok()?;
                }
            }
            for (index, shard) in parity.iter().enumerate() {
                if let Some(shard) = shard {
                    decoder.add_recovery_shard(index, shard).ok()?;
                }
            }
            Some(decoder.decode().ok()?)
        };

        let mut whole = BytesMut::with_capacity(self.length);
        for (index, shard) in originals.iter().enumerate() {
            let piece = shard
                .as_deref()
                .or_else(|| restored.as_ref()?.restored_original(index))?;
            let take = piece.len().min(self.length - whole.len());
            whole.put_slice(&piece[..take]);
        }
        Some(whole.freeze())
    }

    fn packet_time(&self) -> Duration {
        let gaps = u32::try_from(self.arrived.saturating_sub(1)).unwrap_or(u32::MAX);
        self.last_at
            .saturating_duration_since(self.first_at)
            .checked_div(gaps)
            .unwrap_or_default()
            .min(LEAST_WAIT - WAIT_MARGIN)
    }

    fn quiet(&self, spacing: Duration, rtt: Duration) -> Duration {
        let quiet = (self.widest.max(spacing) * QUIET_GAPS).max(QUIET);
        let budget = frame_wait(rtt).saturating_sub(rtt + WAIT_MARGIN);
        quiet.min(budget.max(self.packet_time()).max(QUIET))
    }

    fn timeout(&self, rtt: Duration) -> Duration {
        frame_wait(rtt).max(rtt + self.packet_time() * 2 + WAIT_MARGIN)
    }
}

pub(super) struct Report {
    flow: u16,
    room: usize,
    bytes: BytesMut,
}

impl Report {
    pub(super) fn new(flow: u16, room: usize) -> Self {
        Self {
            flow,
            room,
            bytes: BytesMut::new(),
        }
    }

    pub(super) fn add(&mut self, frame: u64, state: u8, partial: Option<&Assembly>) -> bool {
        let start = self.bytes.len().max(REPORT_HEADER);
        let header = start + ENTRY_HEADER;
        if header > self.room || self.bytes.get(REPORT_HEADER - 1) == Some(&u8::MAX) {
            return false;
        }
        let fit = ((self.room - header) / 2).min(MOST_LISTED);
        if partial.is_some() && fit == 0 {
            return false;
        }
        if self.bytes.is_empty() {
            self.bytes.reserve(self.room);
            self.bytes.put_u8(REPORT);
            self.bytes.put_u16(self.flow);
            self.bytes.put_u8(0);
        }
        self.bytes[REPORT_HEADER - 1] += 1;
        self.bytes.put_u16(frame as u16);
        self.bytes.put_u8(state);
        self.bytes.put_u16(0);
        if let Some(assembly) = partial {
            let missing = assembly.shards[..assembly.originals]
                .iter()
                .enumerate()
                .filter(|(_, shard)| shard.is_none())
                .take(fit);
            for (index, _) in missing {
                self.bytes.put_u16(index as u16);
            }
            let listed = (self.bytes.len() - header) / 2;
            self.bytes[header - 2..header].copy_from_slice(&(listed as u16).to_be_bytes());
        }
        true
    }

    pub(super) fn finish(self) -> Option<Bytes> {
        (!self.bytes.is_empty()).then(|| self.bytes.freeze())
    }
}

impl Unpacker {
    pub fn new(flow: u16) -> Self {
        Self {
            flow,
            frames: BTreeMap::new(),
            next: None,
            newest: None,
            asked_absent: BTreeMap::new(),
            finished: VecDeque::new(),
            held: 0,
            spacing: Duration::ZERO,
            rtt: Duration::ZERO,
        }
    }

    pub fn shard(&mut self, datagram: &Bytes, now: Instant) -> Vec<Bytes> {
        let Some((header, piece)) = Header::read(datagram) else {
            return Vec::new();
        };
        if header.flow != self.flow {
            return Vec::new();
        }
        let frame = self.unwrap(header.frame);
        let next = *self.next.get_or_insert(frame);
        if frame < next {
            return Vec::new();
        }
        let mut handed = Vec::new();
        if frame - next >= MOST_FRAMES {
            for (earlier, assembly) in std::mem::take(&mut self.frames) {
                match assembly.whole {
                    Some(whole) => handed.push(whole),
                    None => self.finish(earlier, LOST),
                }
            }
            self.held = 0;
            self.next = Some(frame);
        }
        if !self.frames.contains_key(&frame) {
            let cost = Assembly::cost(&header);
            if self.held + cost > MOST_HELD {
                return handed;
            }
            self.held += cost;
            self.frames.insert(frame, Assembly::new(&header, now));
        }
        let Some(assembly) = self.frames.get_mut(&frame) else {
            return handed;
        };
        if !assembly.of(&header) || self.held + piece.len() > MOST_HELD {
            return handed;
        }
        let (held, whole) = (assembly.held(), assembly.whole.is_some());
        assembly.take(
            usize::from(header.index),
            datagram.slice(SHARD_HEADER..),
            now,
            self.rtt,
        );
        self.held = self.held - held + assembly.held();
        if !whole && assembly.whole.is_some() {
            if assembly.arrived > 1 {
                self.spacing = assembly.widest.max(self.spacing * 7 / 8);
            }
            self.finish(frame, COMPLETE);
            handed.extend(self.hand_on(now, None));
        }
        handed
    }

    pub fn idle(&self) -> bool {
        self.frames.is_empty() && self.finished.is_empty()
    }

    pub fn tick(
        &mut self,
        now: Instant,
        rtt: Duration,
        room: usize,
    ) -> (Vec<Bytes>, Option<Bytes>) {
        self.rtt = rtt;
        let handed = self.hand_on(now, Some(rtt));
        let mut report = Report::new(self.flow, room);
        while let Some(&(frame, state)) = self.finished.front()
            && report.add(frame, state, None)
        {
            self.finished.pop_front();
        }
        let newest = self.frames.keys().next_back().copied();
        for (&frame, assembly) in &mut self.frames {
            if assembly.whole.is_some() {
                continue;
            }
            let quiet = assembly.quiet(self.spacing, rtt);
            let later = newest.is_some_and(|newest| newest > frame);
            let still = now.saturating_duration_since(assembly.last_at) >= quiet;
            let asked = assembly
                .asked_at
                .is_some_and(|at| now.saturating_duration_since(at) < (rtt / 2).max(quiet));
            if (later || still) && !asked && report.add(frame, MISSING, Some(assembly)) {
                assembly.asked_at = Some(now);
            }
        }
        if let Some(next) = self.next {
            let ask_again = (rtt / 2).max(QUIET);
            self.asked_absent = self.asked_absent.split_off(&next);
            for absent in next..newest.unwrap_or(next) {
                let asked = self
                    .asked_absent
                    .get(&absent)
                    .is_some_and(|at| now.saturating_duration_since(*at) < ask_again);
                if !self.frames.contains_key(&absent) && !asked && report.add(absent, MISSING, None)
                {
                    self.asked_absent.insert(absent, now);
                }
            }
        }
        (handed, report.finish())
    }

    fn finish(&mut self, frame: u64, state: u8) {
        if self.finished.len() >= MOST_FRAMES as usize {
            self.finished.pop_front();
        }
        self.finished.push_back((frame, state));
    }

    fn hand_on(&mut self, now: Instant, rtt: Option<Duration>) -> Vec<Bytes> {
        let mut handed = Vec::new();
        let starts = self
            .frames
            .iter()
            .rev()
            .find(|(_, assembly)| {
                assembly
                    .whole
                    .as_ref()
                    .is_some_and(|whole| starts_over(whole))
            })
            .map(|(frame, _)| *frame);
        while let Some(next) = self.next {
            let Some(newest) = self.frames.keys().next_back().copied() else {
                break;
            };
            if next > newest {
                break;
            }
            let ready = self
                .frames
                .get(&next)
                .is_some_and(|assembly| assembly.whole.is_some());
            let late = rtt.is_some_and(|rtt| {
                let since = |at: Instant| now.saturating_duration_since(at);
                match self.frames.get(&next) {
                    Some(assembly) => {
                        since(assembly.last_at) > assembly.timeout(rtt)
                            || since(assembly.first_at) > LONGEST_FRAME
                    }
                    None => self
                        .frames
                        .range(next..)
                        .next()
                        .is_some_and(|(_, later)| since(later.first_at) > frame_wait(rtt)),
                }
            });
            if ready {
                if let Some(whole) = self.remove(next).and_then(|assembly| assembly.whole) {
                    handed.push(whole);
                }
                self.next = Some(next + 1);
            } else if let Some(starts) = starts.filter(|starts| *starts > next) {
                while let Some((&skipped, _)) = self.frames.first_key_value()
                    && skipped < starts
                {
                    if self
                        .remove(skipped)
                        .is_some_and(|assembly| assembly.whole.is_none())
                    {
                        self.finish(skipped, LOST);
                    }
                }
                self.next = Some(starts);
            } else if late {
                self.remove(next);
                self.finish(next, LOST);
                self.next = Some(next + 1);
            } else {
                break;
            }
        }
        handed
    }

    fn remove(&mut self, frame: u64) -> Option<Assembly> {
        let assembly = self.frames.remove(&frame)?;
        self.held -= assembly.held();
        Some(assembly)
    }

    fn unwrap(&mut self, frame: u16) -> u64 {
        let Some(newest) = self.newest else {
            let first = (1 << 16) + u64::from(frame);
            self.newest = Some(first);
            return first;
        };
        let low = newest as u16;
        let ahead = frame.wrapping_sub(low);
        let unwrapped = if ahead < u16::MAX / 2 {
            newest + u64::from(ahead)
        } else {
            newest.saturating_sub(u64::from(low.wrapping_sub(frame)))
        };
        self.newest = Some(newest.max(unwrapped));
        unwrapped
    }
}

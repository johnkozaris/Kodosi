//! What a link carries that no transport measures. The pictures show it: while each one waits for
//! the one before and they come later and later, the link is full, and it carries what came.

use std::time::{Duration, Instant};

use super::Flow;

pub(super) const FIRST_BITRATE: u32 = 8_000_000;
const JUDGED_EVERY: Duration = Duration::from_millis(100);
/// A shorter wait says nothing, because pictures differ in size and answers come unevenly.
const WAITS: Duration = Duration::from_millis(40);
/// After a cut the link has to empty first.
const CALM: Duration = Duration::from_secs(2);
/// The way can change, so the shortest one counts for so long.
const WAY_FOR: Duration = Duration::from_secs(10);

/// A picture that the viewer took, and how long after it left.
#[derive(Clone, Copy)]
struct Taken {
    at: Instant,
    after: Duration,
}

#[derive(Clone, Copy)]
pub(super) struct Speed {
    /// What the encoder can send, once the pictures showed it.
    pub(super) bitrate: Option<u32>,
    /// The shortest way there and back since `way_at`, and in the time before.
    way: Duration,
    earlier_way: Duration,
    way_at: Instant,
    cut_at: Option<Instant>,
    last: Taken,
    /// Every picture after this one waited for the one before, or none did.
    from: Taken,
    waiting: bool,
    bytes: usize,
}

impl Speed {
    pub(super) const fn new(now: Instant) -> Self {
        let nothing = Taken {
            at: now,
            after: Duration::ZERO,
        };
        Self {
            bitrate: None,
            way: Duration::MAX,
            earlier_way: Duration::MAX,
            way_at: now,
            cut_at: None,
            last: nothing,
            from: nothing,
            waiting: false,
            bytes: 0,
        }
    }

    /// The shortest way there and back lately, once a picture made it.
    pub(super) fn way(&self) -> Option<Duration> {
        Some(self.way.min(self.earlier_way)).filter(|way| *way < Duration::MAX)
    }

    /// The viewer took a picture that left at this time.
    pub(super) fn took(&mut self, bytes: usize, left: Instant, now: Instant) {
        let after = now.saturating_duration_since(left);
        if now.saturating_duration_since(self.way_at) >= WAY_FOR {
            self.earlier_way = std::mem::replace(&mut self.way, Duration::MAX);
            self.way_at = now;
        }
        self.way = self.way.min(after);
        let way = self.way.min(self.earlier_way);
        let this = Taken { at: now, after };
        let last = std::mem::replace(&mut self.last, this);
        let waiting = last.at.saturating_duration_since(left + way) > WAITS;
        if waiting != self.waiting || waiting && last.after < self.from.after {
            (self.waiting, self.from, self.bytes) = (waiting, last, 0);
        }
        self.bytes += bytes;
        let time = now.saturating_duration_since(self.from.at);
        if time < JUDGED_EVERY || waiting && after < self.from.after + WAITS {
            return;
        }
        let carried = self.bytes as u128 * 8_000_000 / time.as_micros();
        let carried = u64::try_from(carried).unwrap_or(u64::MAX);
        let bitrate = u64::from(self.bitrate.unwrap_or(FIRST_BITRATE));
        let calm = |at| now.saturating_duration_since(at) >= CALM;
        if waiting {
            // The rest is for what waits already.
            self.bitrate = Some(Flow::encoder_bitrate(bitrate.min(carried / 20 * 17)));
            self.cut_at = Some(now);
        } else if carried >= bitrate / 2 && self.cut_at.is_none_or(calm) {
            // Only pictures that use the rate show that the link carries it.
            self.bitrate = Some(Flow::encoder_bitrate(bitrate + bitrate / 40));
        }
        (self.from, self.bytes) = (this, 0);
    }
}

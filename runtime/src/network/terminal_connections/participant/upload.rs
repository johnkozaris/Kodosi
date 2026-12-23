//! A file on its way to another computer.

use std::collections::VecDeque;

use super::*;
use crate::network::wire::FILE_PART;

const FILE_TRANSIT_SECONDS: f64 = 0.5;

pub(super) fn file_not_confirmed() -> Text {
    text!("The other computer did not confirm the file. Send it again.")
}

pub(super) struct Upload {
    pub(super) id: Uuid,
    pub(super) file: crate::terminal::SentFile,
    pub(super) reply: oneshot::Sender<Result<Option<String>>>,
    pub(super) asked: bool,
    sent: u64,
    received: u64,
    parts: VecDeque<(u64, tokio::time::Instant)>,
    arrivals: VecDeque<(u64, u64)>,
    round_trip: Duration,
    speed: f64,
    pub(super) told: tokio::time::Instant,
    pub(super) deadline: tokio::time::Instant,
}

impl Upload {
    pub(super) fn new(
        id: Uuid,
        file: crate::terminal::SentFile,
        reply: oneshot::Sender<Result<Option<String>>>,
        now: tokio::time::Instant,
    ) -> Self {
        Self {
            id,
            file,
            reply,
            asked: false,
            sent: 0,
            received: 0,
            parts: VecDeque::new(),
            arrivals: VecDeque::new(),
            round_trip: Duration::MAX,
            speed: 0.0,
            told: now,
            deadline: now + CONTROL_TIMEOUT,
        }
    }

    pub(super) fn wants_part(&self) -> bool {
        let transit = (2.0 * self.round_trip.as_secs_f64()).min(FILE_TRANSIT_SECONDS);
        self.asked
            && self.sent < self.file.bytes.len() as u64
            && (self.sent == self.received
                || ((self.sent - self.received) as f64) < self.speed * transit)
    }

    pub(super) fn part(&mut self, now: tokio::time::Instant) -> Result<Frame> {
        let start = usize::try_from(self.sent).map_err(|_| Error::Text(file_not_confirmed()))?;
        let end = self.file.bytes.len().min(start + FILE_PART);
        let frame = Frame::FilePart {
            id: self.id,
            offset: self.sent,
            bytes: self.file.bytes.slice(start..end),
        };
        self.sent = end as u64;
        self.parts.push_back((self.sent, now));
        Ok(frame)
    }

    pub(super) fn received(
        &mut self,
        received: u64,
        at: u64,
        now: tokio::time::Instant,
    ) -> Result<()> {
        if received < self.received || received > self.sent {
            return Err(invalid(
                "The host confirmed bytes of the file that were not sent.",
            ));
        }
        self.received = received;
        while let Some(&(end, left)) = self.parts.front()
            && end <= received
        {
            self.parts.pop_front();
            let trip = now.saturating_duration_since(left);
            if !trip.is_zero() {
                self.round_trip = self.round_trip.min(trip);
            }
        }
        let span = u64::try_from(self.round_trip.as_micros()).unwrap_or(u64::MAX);
        while self
            .arrivals
            .get(1)
            .is_some_and(|&(then, _)| then.saturating_add(span) <= at)
        {
            self.arrivals.pop_front();
        }
        if let Some(&(then, before)) = self.arrivals.front()
            && then.saturating_add(span) <= at
            && then < at
        {
            self.speed = self
                .speed
                .max((received - before) as f64 * 1e6 / (at - then) as f64);
        }
        self.arrivals.push_back((at, received));
        Ok(())
    }
}

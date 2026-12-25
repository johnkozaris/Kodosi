//! A file on its way to another computer.

use std::{collections::VecDeque, time::Duration};

use tokio::{sync::oneshot, time::Instant};
use uuid::Uuid;

use crate::{
    network::{
        Error, Result, invalid,
        terminal_connections::{CONTROL_TIMEOUT, wire::Frame},
        wire::{FILE_PART, FileArrival, FileStep},
    },
    text::Text,
};

const FILE_TRANSIT_SECONDS: f64 = 0.5;
const PROGRESS_SPACING: Duration = Duration::from_millis(100);

pub(super) fn file_not_confirmed() -> Text {
    text!("The other computer did not confirm the file. Send it again.")
}

pub(super) struct Upload {
    pub(super) id: Uuid,
    file: crate::files::SentFile,
    pub(super) reply: oneshot::Sender<Result<Option<String>>>,
    /// The other computer wants the file.
    asked: bool,
    sent: u64,
    received: u64,
    /// The parts on their way: where each ends, and when it left.
    parts: VecDeque<(u64, Instant)>,
    /// How much was there at which time of the other computer, over the last round trip.
    arrivals: VecDeque<(u64, u64)>,
    round_trip: Duration,
    /// The most bytes in a second that arrived so far. What is on its way fits it.
    speed: f64,
    /// When the person heard last how far it is.
    told: Instant,
    pub(super) deadline: Instant,
}

impl Upload {
    pub(super) fn new(
        id: Uuid,
        file: crate::files::SentFile,
        reply: oneshot::Sender<Result<Option<String>>>,
        now: Instant,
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

    pub(super) fn part(&mut self, now: Instant) -> Result<Frame> {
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

    /// The other computer has this much of the file. Returns what the person hears of it.
    pub(super) fn goes_on(
        &mut self,
        received: u64,
        at: u64,
        now: Instant,
    ) -> Result<Option<(u64, u64)>> {
        self.received(received, at, now)?;
        self.asked = true;
        self.deadline = now + CONTROL_TIMEOUT;
        let total = self.file.bytes.len() as u64;
        let tells = self.told + PROGRESS_SPACING <= now || received == total;
        if tells {
            self.told = now;
        }
        Ok(tells.then_some((received, total)))
    }

    pub(super) fn ends(self, arrival: FileArrival) {
        let refused = || text!("The other computer refused the file.");
        drop(self.reply.send(if arrival.step == FileStep::Done {
            Ok(arrival.key)
        } else {
            Err(Error::Text(arrival.message.unwrap_or_else(refused)))
        }));
    }

    fn received(&mut self, received: u64, at: u64, now: Instant) -> Result<()> {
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

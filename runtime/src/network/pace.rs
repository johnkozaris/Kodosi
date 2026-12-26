//! When this device tries again, and whether it slept meanwhile.

use std::time::Duration;

/// How long words of a person look for a way out, to the chat of an agent or into a project, before they come back.
pub(crate) const WAY: Duration = Duration::from_secs(30);

pub(crate) fn stagger(delay: Duration) -> Duration {
    let mut random = [0; 4];
    if aws_lc_rs::rand::fill(&mut random).is_err() {
        return delay;
    }
    delay.mul_f64(0.5 + f64::from(u32::from_le_bytes(random)) / f64::from(u32::MAX) / 2.0)
}

/// Waits longer after each failure, up to a limit.
pub(crate) struct Backoff {
    first: Duration,
    longest: Duration,
    delay: Duration,
}

impl Backoff {
    pub(crate) const fn between(first: Duration, longest: Duration) -> Self {
        Self {
            first,
            longest,
            delay: first,
        }
    }

    pub(crate) const fn new() -> Self {
        if cfg!(test) {
            Self::between(Duration::from_millis(20), Duration::from_millis(200))
        } else {
            Self::between(Duration::from_secs(2), Duration::from_mins(1))
        }
    }

    pub(crate) fn wait(&mut self) -> Duration {
        let delay = self.delay;
        self.delay = (self.delay * 2).min(self.longest);
        stagger(delay)
    }

    pub(crate) const fn worked(&mut self) {
        self.delay = self.first;
    }
}

const SHORTEST_SLEEP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Moment {
    pub(crate) monotonic: tokio::time::Instant,
    pub(crate) wall: std::time::SystemTime,
}

impl Moment {
    pub(crate) fn now() -> Self {
        Self {
            monotonic: tokio::time::Instant::now(),
            wall: std::time::SystemTime::now(),
        }
    }

    /// The time since then. What the device slept counts, unlike on the monotonic clock alone.
    pub(crate) fn since(self, earlier: Self) -> Duration {
        let awake = self.monotonic.saturating_duration_since(earlier.monotonic);
        let passed = self.wall.duration_since(earlier.wall);
        passed.unwrap_or_default().max(awake)
    }

    pub(crate) fn slept_until(self, later: Self) -> bool {
        let awake = later.monotonic.saturating_duration_since(self.monotonic);
        let passed = later.wall.duration_since(self.wall).unwrap_or_default();
        passed > awake + SHORTEST_SLEEP
    }

    #[cfg(feature = "host")]
    pub(crate) fn slept_through(self, later: Self) -> bool {
        later.wall.duration_since(self.wall).unwrap_or_default() > SHORTEST_SLEEP
    }
}

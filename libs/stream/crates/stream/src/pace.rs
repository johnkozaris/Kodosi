use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pace {
    Acting,
    Watching,
}

/// How long so many bytes are on their way.
pub(crate) fn crossing(bytes: usize, bitrate: u64) -> Duration {
    let bits = u64::try_from(bytes).unwrap_or(u64::MAX).saturating_mul(8);
    Duration::from_micros(bits.saturating_mul(1_000_000) / bitrate.max(1))
}

impl Pace {
    pub const fn frame_rate(self) -> u32 {
        match self {
            Self::Acting => 60,
            Self::Watching => 30,
        }
    }

    pub fn frame_time(self) -> Duration {
        Duration::from_secs(1) / self.frame_rate()
    }
}

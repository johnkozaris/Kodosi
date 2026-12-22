use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Pace {
    Acting,
    Watching,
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

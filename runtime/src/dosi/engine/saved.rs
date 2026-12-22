//! What the engine keeps on disk about itself.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    agents::{Agent, AgentChoice},
    dosi::{
        DosiFile,
        store::{Book, Store},
    },
};

const STATE: &str = "state.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::dosi) struct TurnTime {
    pub began: i64,
    pub active: i64,
}

impl TurnTime {
    pub(in crate::dosi) fn began(at: i64) -> Self {
        Self {
            began: at,
            active: at,
        }
    }

    pub(in crate::dosi) fn expired(self, now: i64) -> bool {
        use time::{OffsetDateTime, UtcOffset};

        let day = |at_ms: i64| {
            let secs = at_ms.div_euclid(1000);
            let offset =
                UtcOffset::from_whole_seconds(kodosi_os::clock::utc_offset_at(secs)?).ok()?;
            let local = OffsetDateTime::from_unix_timestamp(secs)
                .ok()?
                .to_offset(offset);
            let date = local.date();
            if local.hour() < 4 {
                date.previous_day()
            } else {
                Some(date)
            }
        };
        now.saturating_sub(self.active) >= 8 * 60 * 60 * 1000
            || day(self.began)
                .zip(day(now))
                .is_some_and(|(then, today)| then < today)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::dosi) struct ProviderConversation {
    pub conversation: String,
    pub agent: Agent,
    pub account: String,
    pub native_conversation_id: Option<String>,
    pub seen: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<TurnTime>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::dosi) struct Saved {
    pub setup: AgentChoice,
    pub conversations: Vec<ProviderConversation>,
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mirrored_soul: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mirrored_memory: Option<String>,
    #[serde(rename = "mirroredMemoryUser", skip_serializing_if = "Option::is_none")]
    pub mirrored_user: Option<Uuid>,
}

impl Saved {
    /// The hash of the text that was last written to the file in Dosi's folder.
    pub(in crate::dosi) const fn mirrored(&mut self, file: DosiFile) -> &mut Option<String> {
        match file {
            DosiFile::Instructions => &mut self.mirrored_soul,
            DosiFile::Memory => &mut self.mirrored_memory,
        }
    }

    pub(in crate::dosi) fn last_turn(&mut self, conversation: &str) -> Option<&mut TurnTime> {
        self.conversations
            .iter_mut()
            .filter(|s| s.conversation == conversation)
            .filter_map(|s| s.last_turn.as_mut())
            .max_by_key(|t| (t.began, t.active))
    }
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            setup: AgentChoice::default(),
            conversations: Vec::new(),
            on: true,
            mirrored_soul: None,
            mirrored_memory: None,
            mirrored_user: None,
        }
    }
}

impl Store {
    pub(in crate::dosi) fn load(&self) -> Saved {
        let saved = std::fs::read(self.root.join(STATE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .unwrap_or_default();
        // All accounts of a computer had one file of instructions. It is the last account's.
        let book = saved.mirrored_user.map_or(Book::Local, Book::Shared);
        drop(std::fs::rename(
            self.root.join("instructions.md"),
            self.text_path(book, DosiFile::Instructions),
        ));
        saved
    }

    pub(in crate::dosi) fn save(&self, saved: &Saved) {
        let written = serde_json::to_vec(saved)
            .map_err(std::io::Error::from)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.root.join(STATE), &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "Dosi's state was not saved");
        }
    }
}

//! What a session remembers of the conversation that its agent has.

use std::time::Duration;

use tokio::time::Instant;

use crate::{agents::AgentLine, provider::ConversationIdentity};

const ENDED_GRACE: Duration = Duration::from_secs(10);

const ASK_AGAIN: Duration = Duration::from_secs(10);

const ASK_AGAIN_KNOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(in crate::runtime::computer) struct Conversation {
    /// The saved one that the session was made for, until its agent ends.
    pub(in crate::runtime::computer) saved: Option<ConversationIdentity>,
    /// The last line that named a conversation, also for a moment after its agent ended.
    line: Option<AgentLine>,
    listing: Option<AgentLine>,
    ended: Option<Instant>,
    asking: bool,
    asked: Option<Instant>,
}

impl Conversation {
    pub(in crate::runtime) fn ask(&mut self, now: Instant) -> bool {
        let wait = if self.line.is_some() {
            ASK_AGAIN_KNOWN
        } else {
            ASK_AGAIN
        };
        if self.asking
            || self
                .asked
                .is_some_and(|asked| now.duration_since(asked) < wait)
        {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }

    pub(in crate::runtime) fn found(&mut self, line: Option<AgentLine>) {
        self.asking = false;
        match line {
            Some(line) if line.named => {
                self.line = Some(line);
                self.ended = None;
            }
            Some(line) => self.listing = Some(line),
            None => {}
        }
    }

    pub(in crate::runtime) fn choices_changed(&mut self) {
        self.asked = None;
    }

    pub(in crate::runtime) fn program_changed(&mut self, ended: bool, now: Instant) {
        self.asked = None;
        self.listing = None;
        if ended {
            self.saved = None;
        }
        if ended && self.line.is_some() {
            self.ended.get_or_insert(now);
        } else {
            self.line = None;
            self.ended = None;
        }
    }

    /// The line that brings the agent back: the one that it has now, if that names a conversation.
    pub(in crate::runtime) fn line_back(
        &self,
        fresh: Option<AgentLine>,
        now: Instant,
    ) -> Option<AgentLine> {
        let is_past = |ended| now.duration_since(ended) >= ENDED_GRACE;
        let known = self
            .line
            .as_ref()
            .filter(|_| !self.ended.is_some_and(is_past));
        match fresh {
            Some(fresh) if fresh.named => Some(fresh),
            fresh => known.cloned().or(fresh).or_else(|| self.listing.clone()),
        }
    }
}

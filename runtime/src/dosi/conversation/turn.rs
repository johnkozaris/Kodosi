//! What a turn of this computer changes in the conversation.

use uuid::Uuid;

use super::{Conversation, blank_reply};
use crate::dosi::{DosiBody, DosiItem, DosiToolStatus};

impl Conversation {
    pub(in crate::dosi) fn push(&mut self, turn: String, body: DosiBody) -> DosiItem {
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn,
            at: crate::clock::now_signed_ms(),
            computer: None,
            body,
        };
        self.place(item.clone());
        item
    }

    pub(in crate::dosi) fn remove(&mut self, id: &str) {
        self.entries.retain(|entry| entry.item.id != id);
    }

    pub(in crate::dosi) fn written_here(
        &self,
        turn: &str,
    ) -> impl DoubleEndedIterator<Item = &DosiItem> {
        self.entries
            .iter()
            .filter(move |entry| entry.mine && entry.item.turn == turn && !blank_reply(&entry.item))
            .map(|entry| &entry.item)
    }

    /// Ends what is still open in a turn of this computer, and returns it.
    pub(in crate::dosi) fn settle(&mut self, turn: &str, interrupted: bool) -> Vec<DosiItem> {
        self.entries
            .retain(|entry| !entry.mine || entry.item.turn != turn || !blank_reply(&entry.item));
        let mut settled = Vec::new();
        for entry in &mut self.entries {
            if !entry.mine || entry.item.turn != turn {
                continue;
            }
            match &mut entry.item.body {
                DosiBody::Text { live, .. } | DosiBody::Reasoning { live, .. } if *live => {
                    *live = false;
                }
                DosiBody::Tool { status, .. } if *status == DosiToolStatus::Running => {
                    *status = if interrupted {
                        DosiToolStatus::Failed
                    } else {
                        DosiToolStatus::Done
                    };
                }
                _ => continue,
            }
            settled.push(entry.item.clone());
        }
        settled
    }

    pub(in crate::dosi) fn close_questions(&mut self, only_mine: bool) -> Vec<DosiItem> {
        let mut closed = Vec::new();
        for entry in &mut self.entries {
            if (entry.mine || !only_mine)
                && let DosiBody::Question { answer, .. } = &mut entry.item.body
                && answer.is_none()
            {
                *answer = Some(Vec::new());
                closed.push(entry.item.clone());
            }
        }
        closed
    }
}

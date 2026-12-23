//! What this device types into a session of another computer, until that has it.

use std::collections::VecDeque;

use super::*;

const UNCONFIRMED_INPUT: u64 = 64 * 1024;

#[derive(Default)]
pub(super) struct Typed {
    sent: u64,
    confirmed: u64,
    deliveries: VecDeque<(u64, oneshot::Sender<()>)>,
}

impl Typed {
    /// Where the next input starts.
    pub(super) const fn offset(&self) -> u64 {
        self.sent
    }

    pub(super) const fn has_room(&self) -> bool {
        self.sent - self.confirmed < UNCONFIRMED_INPUT
    }

    pub(super) const fn is_unconfirmed(&self) -> bool {
        self.sent != self.confirmed
    }

    pub(super) const fn sent(&mut self, length: u64) {
        self.sent += length;
    }

    /// Says when everything that was typed until now arrived.
    pub(super) fn when_delivered(&mut self, reply: oneshot::Sender<()>) {
        self.deliveries.push_back((self.sent, reply));
        self.tell();
    }

    pub(super) fn confirm(&mut self, offset: u64) -> Result<()> {
        if offset < self.confirmed || offset > self.sent {
            return Err(invalid("The host confirmed input that was not sent."));
        }
        self.confirmed = offset;
        self.tell();
        Ok(())
    }

    /// The session ended, and it took everything before that.
    pub(super) fn confirm_all(&mut self) {
        self.confirmed = self.sent;
        self.tell();
    }

    fn tell(&mut self) {
        while let Some((_, reply)) = self
            .deliveries
            .pop_front_if(|(end, _)| *end <= self.confirmed)
        {
            let _told = reply.send(());
        }
    }
}

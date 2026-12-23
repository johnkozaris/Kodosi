//! What a viewer types. The session confirms it in the same order.

use super::*;

const UNCONFIRMED_INPUT: u64 = 256 * 1024;

#[derive(Default)]
pub(super) struct Typed {
    offset: u64,
    confirmed: u64,
    at: Option<Instant>,
    answers: FuturesOrdered<BoxFuture<'static, (u64, bool)>>,
}

impl Typed {
    /// Whether the next input may start here.
    pub(super) fn check(&self, offset: u64) -> Result<()> {
        if offset != self.offset || self.offset - self.confirmed > UNCONFIRMED_INPUT {
            return Err(invalid("Terminal input is out of order."));
        }
        Ok(())
    }

    pub(super) fn sent(&mut self, length: u64, answer: Reply) {
        self.offset += length;
        self.at = Some(Instant::now());
        let end = self.offset;
        self.answers.push_back(Box::pin(
            async move { (end, matches!(answer.await, Ok(Ok(_)))) },
        ));
    }

    pub(super) fn is_going_on(&self) -> bool {
        self.at
            .is_some_and(|at| at.elapsed() < crate::terminal::TYPING)
    }

    /// Waits until the session has the next input, and says where that ends.
    pub(super) async fn confirmed(&mut self) -> Result<u64> {
        match self.answers.next().await {
            Some((offset, true)) => {
                self.confirmed = offset;
                Ok(offset)
            }
            Some((_, false)) => Err(Error::Text(text!(
                "The terminal did not accept input from this connection."
            ))),
            None => std::future::pending().await,
        }
    }
}

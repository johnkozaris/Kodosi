//! How others reach the task of a terminal, and how much may wait for it.

use std::{sync::Arc, time::Duration};

use futures_util::future::BoxFuture;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

const WAITING_REQUESTS: usize = 64;
pub(crate) const MOST_WAITING_INPUT: usize = 8 * 1024 * 1024;

pub(super) type Reply<T> = oneshot::Sender<Result<T>>;

/// The answer to a request that is already on its way, or the reason why it is not.
pub(crate) type Answer<T> = BoxFuture<'static, Result<T>>;

pub(crate) fn refused<T: Send + 'static>(error: Error) -> Answer<T> {
    Box::pin(std::future::ready(Err(error)))
}

/// Keeps room for input of `size` bytes until it is written; it has room for `held` of them already.
pub(crate) fn reserve(
    budget: &Arc<Semaphore>,
    size: usize,
    held: usize,
) -> Result<OwnedSemaphorePermit> {
    let missing = u32::try_from(size - held).map_err(|_| Error::Busy)?;
    Arc::clone(budget)
        .try_acquire_many_owned(missing)
        .map_err(|_| Error::Busy)
}

/// Reaches the task that runs a terminal, here or on another computer.
pub(super) struct Mailbox<R> {
    requests: mpsc::Sender<R>,
    end: CancellationToken,
    wait: Duration,
    late: fn() -> Error,
}

impl<R> Clone for Mailbox<R> {
    fn clone(&self) -> Self {
        Self {
            requests: self.requests.clone(),
            end: self.end.clone(),
            ..*self
        }
    }
}

impl<R> Mailbox<R> {
    /// An answer that takes longer than `wait` is a `late` error.
    pub(super) fn new(
        end: CancellationToken,
        wait: Duration,
        late: fn() -> Error,
    ) -> (Self, mpsc::Receiver<R>) {
        let (requests, waiting) = mpsc::channel(WAITING_REQUESTS);
        let mailbox = Self {
            requests,
            end,
            wait,
            late,
        };
        (mailbox, waiting)
    }

    pub(super) fn is_closed(&self) -> bool {
        self.end.is_cancelled() || self.requests.is_closed()
    }

    pub(super) fn close(&self) {
        self.end.cancel();
    }

    pub(super) fn send(&self, request: R) -> Result<()> {
        if self.is_closed() {
            return Err(Error::Stopped);
        }
        self.requests
            .try_send(request)
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::Busy,
                mpsc::error::TrySendError::Closed(_) => Error::Stopped,
            })
    }

    /// A one-time signal must survive a full queue.
    #[cfg(feature = "host")]
    pub(super) async fn send_when_ready(&self, request: R) -> Result<()> {
        self.requests
            .send(request)
            .await
            .map_err(|_| Error::Stopped)
    }

    /// Sends a request that wants an answer. An error proves that it was not sent.
    pub(super) fn post<T: Send + 'static>(
        &self,
        request: impl FnOnce(Reply<T>) -> R,
    ) -> Result<Answer<T>> {
        let (reply, answer) = oneshot::channel();
        self.send(request(reply))?;
        let (wait, late) = (self.wait, self.late);
        Ok(Box::pin(async move {
            tokio::time::timeout(wait, answer)
                .await
                .map_err(|_| late())?
                .map_err(|_| Error::Stopped)?
        }))
    }

    pub(super) fn ask<T: Send + 'static>(&self, request: impl FnOnce(Reply<T>) -> R) -> Answer<T> {
        self.post(request).unwrap_or_else(refused)
    }
}

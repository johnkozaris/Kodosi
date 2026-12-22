//! A viewer connection lives from the join request through its last delivery.
//! The host owns admission and the order in which its mailbox yields data.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use bytes::Bytes;
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, oneshot},
};

use crate::viewer::{Pictures, Viewer};

static NEXT: AtomicU64 = AtomicU64::new(1);

impl Pictures {
    /// Pictures that wake the pipe of their viewer.
    pub fn waking(ready: &Arc<Notify>) -> Arc<Self> {
        let ready = Arc::clone(ready);
        Arc::new(Self::new(move || ready.notify_one()))
    }
}

pub struct Connection<E: Send + 'static> {
    viewer: String,
    seat: u64,
    closed: oneshot::Receiver<()>,
    events: mpsc::Sender<E>,
    leave: fn(String, u64) -> E,
    runtime: Handle,
}

impl<E: Send + 'static> Connection<E> {
    /// Keep the sender in the host seat. Dropping it interrupts a blocked viewer.
    pub fn new(
        viewer: &Viewer,
        events: mpsc::Sender<E>,
        leave: fn(String, u64) -> E,
    ) -> (Self, oneshot::Sender<()>) {
        let (open, closed) = oneshot::channel();
        (
            Self {
                viewer: viewer.id.clone(),
                seat: NEXT.fetch_add(1, Ordering::Relaxed),
                closed,
                events,
                leave,
                runtime: Handle::current(),
            },
            open,
        )
    }

    pub fn viewer(&self) -> &str {
        &self.viewer
    }

    pub fn seat(&self) -> u64 {
        self.seat
    }

    pub async fn send(
        &self,
        message: impl FnOnce(String, u64) -> E,
    ) -> Result<(), mpsc::error::SendError<E>> {
        self.events
            .send(message(self.viewer.clone(), self.seat))
            .await
    }

    fn is_open(&mut self) -> bool {
        matches!(
            self.closed.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        )
    }

    pub async fn receive(
        &mut self,
        ready: &Notify,
        next: impl Fn() -> Option<Bytes>,
    ) -> Option<Bytes> {
        loop {
            if !self.is_open() {
                return None;
            }
            if let Some(message) = next() {
                return Some(message);
            }
            tokio::select! {
                () = ready.notified() => {}
                _ = &mut self.closed => return None,
            }
        }
    }
}

impl<E: Send + 'static> Drop for Connection<E> {
    fn drop(&mut self) {
        if !self.is_open() {
            return;
        }
        let leave = (self.leave)(std::mem::take(&mut self.viewer), self.seat);
        if let Err(mpsc::error::TrySendError::Full(leave)) = self.events.try_send(leave) {
            let events = self.events.clone();
            self.runtime
                .spawn(async move { drop(events.send(leave).await) });
        }
    }
}

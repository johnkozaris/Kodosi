//! A pipe inside a connection, such as one document: its frames go in parts and come together
//! again.

use bytes::Bytes;
use tokio::{sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{RemoteRequest, Result, invalid, wire};
use crate::canvas::{MOST_PIPE_FRAME, PIPE_QUEUE, PipeEnds};

/// Opens a pipe to a session on another computer, and carries its frames until one side ends it.
pub(in crate::network) fn open_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    cancel: CancellationToken,
    (id, key, name): (Uuid, String, String),
) -> (PipeEnds, JoinHandle<()>) {
    let (to_view, receiver) = mpsc::channel(PIPE_QUEUE);
    let (sender, from_view) = mpsc::channel(PIPE_QUEUE);
    let carrying = tokio::spawn(async move {
        let lifetime = cancel.child_token();
        lifetime
            .run_until_cancelled(carry_pipe(
                commands,
                (id, key, name),
                to_view,
                from_view,
                lifetime.clone(),
            ))
            .await;
    });
    (PipeEnds { sender, receiver }, carrying)
}

async fn carry_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    (pipe, key, name): (Uuid, String, String),
    frames: mpsc::Sender<Vec<u8>>,
    mut from_view: mpsc::Receiver<Vec<u8>>,
    lifetime: CancellationToken,
) {
    let opened = RemoteRequest::PipeOpen {
        pipe,
        key,
        name,
        frames,
        lifetime,
    };
    if commands.send(opened).await.is_err() {
        return;
    }
    while let Some(frame) = from_view.recv().await {
        for (more, part) in parts(frame) {
            let data = RemoteRequest::PipeData { pipe, more, part };
            if commands.send(data).await.is_err() {
                return;
            }
        }
    }
    drop(commands.send(RemoteRequest::PipeClose { pipe }).await);
}

pub(super) fn parts(frame: Vec<u8>) -> impl Iterator<Item = (bool, Bytes)> {
    let mut frame = Bytes::from(frame);
    std::iter::from_fn(move || take_part(&mut frame))
}

pub(super) fn take_part(frame: &mut Bytes) -> Option<(bool, Bytes)> {
    if frame.is_empty() {
        return None;
    }
    let part = frame.split_to(frame.len().min(wire::PIPE_PART));
    Some((!frame.is_empty(), part))
}

pub(super) struct Incoming {
    pub(super) frames: mpsc::Sender<Vec<u8>>,
    filling: Vec<u8>,
}

impl Incoming {
    pub(super) fn new(frames: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            frames,
            filling: Vec::new(),
        }
    }

    pub(super) fn accept(&mut self, part: Bytes, more: bool) -> Result<bool> {
        if part.len() > MOST_PIPE_FRAME - self.filling.len() {
            return Err(invalid("A document frame exceeds its bound."));
        }
        if more && self.frames.is_closed() {
            return Ok(false);
        }
        if self.filling.is_empty() {
            self.filling = part.into();
        } else {
            self.filling.extend_from_slice(&part);
        }
        Ok(more
            || self
                .frames
                .try_send(std::mem::take(&mut self.filling))
                .is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_arrives_whole_and_in_order_or_not_at_all() {
        let (send, mut read) = mpsc::channel(1);
        let mut incoming = Incoming::new(send);
        let size = wire::PIPE_PART;
        for len in [1, size, size + 1, size * 2 + 11] {
            let frame: Vec<_> = (0..len).map(|n| (n % 251) as u8).collect();
            for (more, part) in parts(frame.clone()) {
                assert!(read.try_recv().is_err());
                assert!(incoming.accept(part, more).unwrap());
            }
            assert_eq!(read.try_recv().unwrap(), frame);
        }
        let part = Bytes::from_static(b"one");
        assert!(incoming.accept(part.clone(), false).unwrap());
        assert!(!incoming.accept(part, false).unwrap(), "the reader is full");
        assert_eq!(read.try_recv().unwrap(), b"one");

        assert!(incoming.accept(Bytes::from_static(b"a"), true).unwrap());
        let too_much = Bytes::from(vec![0; MOST_PIPE_FRAME]);
        assert!(incoming.accept(too_much, false).is_err());
        assert!(read.try_recv().is_err());
    }
}

//! A pipe inside a connection, such as a chat or a file: its frames go in parts and come together
//! again.

use bytes::Bytes;
use tokio::{sync::mpsc, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{RemoteRequest, Result, invalid, wire};
use crate::pipe::{MOST_PIPE_FRAME, PIPE_QUEUE, PipeEnds};

/// Opens a pipe to a session on another computer, and carries its frames until one side ends it.
pub(in crate::network) fn open_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    cancel: &CancellationToken,
    pipe: Uuid,
    key: String,
    name: String,
) -> (PipeEnds, JoinHandle<()>) {
    let (frames, receiver) = mpsc::channel(PIPE_QUEUE);
    let (sender, from_view) = mpsc::channel(PIPE_QUEUE);
    let lifetime = cancel.child_token();
    let opens = RemoteRequest::PipeOpen {
        pipe,
        key,
        name,
        frames,
        lifetime: lifetime.clone(),
    };
    let carrying = tokio::spawn(async move {
        lifetime
            .run_until_cancelled(carry_pipe(commands, opens, pipe, from_view))
            .await;
    });
    (PipeEnds { sender, receiver }, carrying)
}

async fn carry_pipe(
    commands: mpsc::Sender<RemoteRequest>,
    opens: RemoteRequest,
    pipe: Uuid,
    mut from_view: mpsc::Receiver<Vec<u8>>,
) {
    if commands.send(opens).await.is_err() {
        return;
    }
    while let Some(message) = from_view.recv().await {
        for (more, part) in parts(outgoing(message, false)) {
            let data = RemoteRequest::PipeData { pipe, more, part };
            if commands.send(data).await.is_err() {
                return;
            }
        }
    }
    drop(commands.send(RemoteRequest::PipeClose { pipe }).await);
}

/// A message as it goes out. Its last byte says whether it is packed, which would not help a video.
pub(super) fn outgoing(message: Vec<u8>, video: bool) -> Bytes {
    let packed = if video { None } else { wire::smaller(&message) };
    let how = u8::from(packed.is_some());
    let mut message = packed.unwrap_or(message);
    message.push(how);
    message.into()
}

/// The message that went out so.
pub(crate) fn arrived(mut message: Vec<u8>) -> Result<Vec<u8>> {
    match message.pop() {
        Some(0) => Ok(message),
        Some(1) => wire::unpack(&message, MOST_PIPE_FRAME),
        _ => Err(invalid("A pipe frame does not say how it was sent.")),
    }
}

pub(super) fn parts(mut frame: Bytes) -> impl Iterator<Item = (bool, Bytes)> {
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
        if part.len() > MOST_PIPE_FRAME + 1 - self.filling.len() {
            return Err(invalid("A pipe frame exceeds its bound."));
        }
        if self.frames.is_closed() {
            return Ok(false);
        }
        if self.filling.is_empty() {
            self.filling = part.into();
        } else {
            self.filling.extend_from_slice(&part);
        }
        if more {
            return Ok(true);
        }
        let message = arrived(std::mem::take(&mut self.filling))?;
        Ok(self.frames.try_send(message).is_ok())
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
        for (len, video) in [
            (1, false),
            (size, true),
            (size + 1, true),
            (size * 40, false),
        ] {
            let frame: Vec<_> = (0..len).map(|n| (n % 251) as u8).collect();
            for (more, part) in parts(outgoing(frame.clone(), video)) {
                assert!(read.try_recv().is_err());
                assert!(incoming.accept(part, more).unwrap());
            }
            assert_eq!(read.try_recv().unwrap(), frame);
        }
        let part = outgoing(b"one".to_vec(), false);
        assert!(incoming.accept(part.clone(), false).unwrap());
        assert!(!incoming.accept(part, false).unwrap(), "the reader is full");
        assert_eq!(read.try_recv().unwrap(), b"one");

        assert!(incoming.accept(Bytes::from_static(b"a"), true).unwrap());
        let too_much = Bytes::from(vec![0; MOST_PIPE_FRAME + 1]);
        assert!(incoming.accept(too_much, false).is_err());
        let too_much = outgoing(vec![0; MOST_PIPE_FRAME + 1], false);
        assert!(too_much.len() < MOST_PIPE_FRAME / 100, "it is packed");
        let (send, mut read) = mpsc::channel(1);
        assert!(Incoming::new(send).accept(too_much, false).is_err());
        assert!(read.try_recv().is_err());
    }
}

//! Carries what is open on a canvas, frame by frame, to the one who views it.

use std::future::Future;

use tokio::sync::mpsc;

use crate::canvas::{PIPE_QUEUE, PipeEnds};

/// Few messages wait here for a slow viewer. Pictures would be old by then, and a document keeps the rest itself.
const WAITING: usize = 4;

pub(crate) trait Viewed: Send + 'static {
    fn send(&self, message: Vec<u8>) -> impl Future<Output = bool> + Send;
    fn receive(&mut self) -> impl Future<Output = Option<Vec<u8>>> + Send;
}

pub(crate) fn carry<V: Viewed>(mut viewed: V) -> PipeEnds {
    let (sender, mut from_view) = mpsc::channel(PIPE_QUEUE);
    let (to_view, receiver) = mpsc::channel(WAITING);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                message = from_view.recv() => {
                    let Some(message) = message else { break };
                    if !viewed.send(message).await {
                        break;
                    }
                }
                reply = async {
                    let room = to_view.reserve().await.ok()?;
                    Some((room, viewed.receive().await))
                }, if !to_view.is_closed() => {
                    if let Some((room, message)) = reply {
                        let Some(message) = message else { break };
                        room.send(message);
                    }
                }
            }
        }
    });
    PipeEnds { sender, receiver }
}

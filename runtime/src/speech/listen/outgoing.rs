//! What goes to the speech service, kept until it is confirmed, so that a new connection repeats only
//! what is missing.

use std::collections::VecDeque;

use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout_at},
};
use tokio_tungstenite::tungstenite::Message;

use super::{IDLE, Input};
use crate::speech::{MICROPHONE_RATE, Result, unavailable};

const MAX_BACKLOG: usize = MICROPHONE_RATE as usize * 2 * 22 + 64 * 1024;

/// The sound and the orders for the service, until it confirms that it has them.
pub(super) struct Outgoing {
    input: mpsc::Receiver<Input>,
    waiting: VecDeque<Message>,
    bytes: usize,
    confirmed: u64,
    pub(super) written: u64,
    pub(super) finish_by: Option<Instant>,
}

impl Outgoing {
    pub(super) fn new(input: mpsc::Receiver<Input>) -> Self {
        Self {
            input,
            waiting: VecDeque::new(),
            bytes: 0,
            confirmed: 0,
            written: 0,
            finish_by: None,
        }
    }

    async fn collect(&mut self) -> Result<()> {
        let message = match self.input.recv().await.ok_or(crate::Error::Stopped)? {
            Input::Audio(data) => Message::binary(data),
            Input::Flush => Message::text(r#"{"type":"finalize"}"#),
            Input::Finish => {
                // Keepalives and resumed connections must not extend the wait for final words.
                self.finish_by = Some(Instant::now() + IDLE);
                Message::text("")
            }
            #[cfg(feature = "phone")]
            Input::Agent { text, end } => Message::text(
                serde_json::json!({"type":"agent_text","text":text,"end_of_segment":end})
                    .to_string(),
            ),
        };
        if self.bytes + message.len() > MAX_BACKLOG || self.waiting.len() >= 2048 {
            return Err(unavailable());
        }
        self.bytes += message.len();
        self.waiting.push_back(message);
        Ok(())
    }

    /// Takes the microphone's sound on during TLS, writes that stall and changes of the network.
    pub(super) async fn during<F: Future>(&mut self, operation: F) -> Result<F::Output> {
        tokio::pin!(operation);
        loop {
            if let Some(deadline) = self.finish_by {
                return timeout_at(deadline, operation)
                    .await
                    .map_err(|_| unavailable());
            }
            tokio::select! {
                biased;
                result = &mut operation => return Ok(result),
                result = self.collect() => result?,
            }
        }
    }

    pub(super) async fn next(&mut self) -> Result<Message> {
        let index = (self.written - self.confirmed) as usize;
        if index == self.waiting.len() {
            if let Some(deadline) = self.finish_by {
                sleep_until(deadline).await;
                return Err(unavailable());
            }
            self.collect().await?;
        }
        self.written += 1;
        Ok(self.waiting[index].clone())
    }

    pub(super) fn finish_sent(&self) -> bool {
        self.finish_by.is_some() && self.written - self.confirmed == self.waiting.len() as u64
    }

    pub(super) fn acknowledge(&mut self, through: u64) -> Result<()> {
        if !(self.confirmed..=self.written).contains(&through) {
            return Err(unavailable());
        }
        for message in self.waiting.drain(..(through - self.confirmed) as usize) {
            self.bytes -= message.len();
        }
        self.confirmed = through;
        Ok(())
    }

    pub(super) fn resume(&mut self, through: u64) -> Result<()> {
        self.acknowledge(through)?;
        self.written = through;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reconnect_replays_only_missing_audio_and_controls_including_the_stop_frame() {
        let (input, audio) = mpsc::channel(4);
        let mut queue = Outgoing::new(audio);
        input.try_send(Input::Audio(vec![1, 2])).unwrap();
        input.try_send(Input::Flush).unwrap();
        input.try_send(Input::Audio(vec![3, 4])).unwrap();
        input.try_send(Input::Finish).unwrap();
        let _first = queue.next().await.unwrap();
        queue.acknowledge(1).unwrap();
        let flush = queue.next().await.unwrap();
        let audio = queue.next().await.unwrap();
        queue.collect().await.unwrap();
        assert!(!queue.finish_sent());
        assert!(queue.resume(0).is_err());
        assert!(queue.resume(4).is_err());
        queue.resume(1).unwrap();
        assert_eq!(queue.next().await.unwrap(), flush);
        assert_eq!(queue.next().await.unwrap(), audio);
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.resume(3).unwrap();
        assert!(!queue.finish_sent());
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.acknowledge(4).unwrap();
        assert!(queue.finish_sent());
        assert!(queue.waiting.is_empty());
    }
}

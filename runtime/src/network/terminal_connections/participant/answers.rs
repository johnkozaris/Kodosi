//! What this device asks the other computer, until that answers.

use std::collections::BTreeMap;

use serde_json::Value;
use tokio::{sync::oneshot, time::Instant};
use uuid::Uuid;

use crate::network::{Error, Result, invalid, terminal_connections::CONTROL_TIMEOUT, wire};

const MOST_WAITING: usize = 128;

pub(super) type Reply = oneshot::Sender<Result<Value>>;

struct Waiting {
    reply: Reply,
    deadline: Instant,
    closes: bool,
    /// The answer to a canvas read, which comes in parts.
    read: Option<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct Answers(BTreeMap<Uuid, Waiting>);

impl Answers {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn has_room(&self) -> bool {
        self.0.len() < MOST_WAITING
    }

    pub(super) fn wait(&mut self, request: Uuid, reply: Reply, closes: bool, reads: bool) {
        let waiting = Waiting {
            reply,
            deadline: Instant::now() + CONTROL_TIMEOUT,
            closes,
            read: reads.then(Vec::new),
        };
        self.0.insert(request, waiting);
    }

    pub(super) fn done(&mut self, request: Uuid, result: Result<Value>) {
        if let Some(waiting) = self.0.remove(&request) {
            drop(waiting.reply.send(result));
        }
    }

    pub(super) fn value(&mut self, request: Uuid, value: Value) -> Result<()> {
        if self
            .0
            .get(&request)
            .is_some_and(|waiting| waiting.read.is_some())
        {
            return Err(invalid("A canvas read requires a complete stream."));
        }
        self.done(request, Ok(value));
        Ok(())
    }

    pub(super) fn part(&mut self, request: Uuid, more: bool, part: &[u8]) -> Result<()> {
        let Some(waiting) = self.0.get_mut(&request) else {
            return Ok(());
        };
        let read = waiting
            .read
            .as_mut()
            .ok_or_else(|| invalid("Unexpected canvas answer part."))?;
        if part.len() > wire::CALL_ANSWER - read.len() {
            return Err(invalid("A canvas answer exceeds its bound."));
        }
        read.extend_from_slice(part);
        if !more {
            let value = wire::unpack_canvas_read(read)?;
            self.done(request, Ok(value));
        }
        Ok(())
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.0.values().map(|waiting| waiting.deadline).min()
    }

    pub(super) fn expire(&mut self, now: Instant) {
        for (_, waiting) in self.0.extract_if(.., |_, waiting| waiting.deadline <= now) {
            drop(waiting.reply.send(Err(Error::Text(text!(
                "The session's computer did not confirm the operation, and Kodosi did not send it again."
            )))));
        }
    }

    /// The session is gone, which is all that its closing asked for.
    pub(super) fn closed(&mut self) {
        for (_, waiting) in std::mem::take(&mut self.0) {
            if waiting.closes {
                drop(waiting.reply.send(Ok(Value::Null)));
            }
        }
    }
}

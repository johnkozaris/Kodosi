//! What this device asks the person's other computers again and again.

use tokio::time::{Duration, Instant};
use uuid::Uuid;

use super::{MAX_JOBS, Runtime};
use crate::{Command, Error, EventBody, Result, protocol::Reply};

/// A question that a computer gets again when its answer is old. One of it is out at a time.
#[derive(Default)]
pub(super) struct Question {
    out: Option<Uuid>,
    next: Option<Instant>,
    failures: u32,
}

impl Question {
    /// When it is asked again, unless its answer is still on the way.
    pub(super) fn due(&self) -> Option<Instant> {
        self.next.filter(|_| self.out.is_none())
    }

    pub(super) fn answered(&mut self, again_in: Duration) {
        self.failures = 0;
        self.next = Some(Instant::now() + again_in);
    }

    /// Waits longer after each failure, from `first` to `last`.
    pub(super) fn failed(&mut self, first: Duration, last: Duration) {
        let wait = first.saturating_mul(1 << self.failures.min(8)).min(last);
        self.failures = self.failures.saturating_add(1);
        self.next = Some(Instant::now() + wait);
    }
}

impl Runtime {
    /// Asks a computer the question that `find` has for it, if it is due. `after` gets the answer,
    /// unless the account changed or the question went away before it came.
    pub(super) fn ask(
        &mut self,
        find: for<'a> fn(&'a mut Self, &str) -> Option<&'a mut Question>,
        computer: &str,
        command: &Command,
        after: impl FnOnce(&mut Self, &str, Result<Option<Reply>>) + Send + 'static,
    ) {
        let (now, room) = (Instant::now(), self.jobs.len() < MAX_JOBS);
        let due = find(self, computer).filter(|question| {
            room && question.out.is_none() && question.next.is_none_or(|next| next <= now)
        });
        let Some(question) = due else {
            return;
        };
        let out = Uuid::now_v7();
        question.out = Some(out);
        let (network, computer) = (self.network.clone(), computer.to_owned());
        let (asked, command) = (computer.clone(), command.clone());
        let asking = async move { network.ask_computer(&asked, &command).await };
        self.spawn_for_person(asking, move |runtime, answer| {
            let question = find(runtime, &computer);
            if let Some(question) = question.filter(|question| question.out == Some(out)) {
                question.out = None;
                let ended = answer.map_err(Error::from).and_then(EventBody::ended);
                after(runtime, &computer, ended);
            }
        });
    }
}

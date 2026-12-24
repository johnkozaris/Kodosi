//! The requests that change who has access, one after the other.

use std::{collections::VecDeque, time::Duration};

use tokio::time::Instant;

use super::{Held, approvals::MOST_APPROVALS};
use crate::{Command, protocol::APPROVAL_WAIT};

/// How long the facts for a request may take to come.
const READING: Duration = Duration::from_mins(5);

#[derive(Default)]
pub(in crate::runtime) struct Lane {
    running: Option<Running>,
    queued: VecDeque<Queued>,
}

struct Running {
    request: String,
    until: Instant,
    ended: bool,
}

struct Queued {
    held: Held,
    until: Instant,
}

impl Lane {
    pub(super) const fn is_free(&self) -> bool {
        self.running.is_none()
    }

    pub(super) fn runs(&self, request: &str) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.request == request)
    }

    pub(super) fn start(&mut self, request: &str) {
        self.running = Some(Running {
            request: request.to_owned(),
            until: Instant::now() + READING,
            ended: false,
        });
    }

    /// Gives the request that runs until then.
    pub(super) fn hold(&mut self, request: &str, until: Instant) {
        if let Some(running) = &mut self.running
            && running.request == request
        {
            running.until = until;
        }
    }

    pub(in crate::runtime) fn ended(&mut self, request: &str) {
        if let Some(running) = &mut self.running {
            running.ended |= running.request == request;
        }
    }

    pub(super) fn is_full(&self) -> bool {
        self.queued.len() >= MOST_APPROVALS
    }

    pub(super) fn queue(&mut self, held: Held) {
        self.queued.push_back(Queued {
            held,
            until: Instant::now() + APPROVAL_WAIT,
        });
    }

    /// Takes out the requests that waited too long.
    pub(super) fn overdue(&mut self) -> Vec<Command> {
        let now = Instant::now();
        let mut overdue = Vec::new();
        self.queued.retain(|queued| {
            let waits = queued.until > now;
            if !waits && !queued.held.asker.is_gone() {
                overdue.push(queued.held.command.clone());
            }
            waits
        });
        overdue
    }

    /// The next request, once the one before is done.
    pub(super) fn next(&mut self) -> Option<Held> {
        if let Some(running) = &self.running {
            if !running.ended {
                if running.until > Instant::now() {
                    return None;
                }
                tracing::warn!(
                    "a request that changes who has access took too long, so the next one goes on"
                );
            }
            self.running = None;
        }
        loop {
            let Queued { held, .. } = self.queued.pop_front()?;
            if !held.asker.is_gone() {
                return Some(held);
            }
        }
    }

    /// Forgets every request. The ones that did not run yet come back.
    pub(super) fn clear(&mut self) -> impl Iterator<Item = Command> + use<> {
        self.running = None;
        std::mem::take(&mut self.queued)
            .into_iter()
            .map(|queued| queued.held.command)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        let running = self.running.as_ref().map(|running| {
            if running.ended {
                Instant::now()
            } else {
                running.until
            }
        });
        running
            .into_iter()
            .chain(self.queued.iter().map(|queued| queued.until))
            .min()
    }
}

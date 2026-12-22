//! What a person asks of the canvas of a session, here or on another computer.

use super::{Runtime, completion::Completion, target::CanvasTarget};
use crate::{Command, Result, canvas::CanvasAnswer, protocol::parse_id, text::Text};

#[cfg(feature = "host")]
mod host;

impl Runtime {
    pub(super) fn canvas_to_ask(&self, session: &str, urgent: bool) -> Result<CanvasTarget> {
        let id = parse_id(session)?;
        self.reachable(id)?;
        self.canvas_capacity(urgent)?;
        self.canvas_target(id)
    }

    /// Some places are kept free, so that a person can always take the control of a computer back.
    fn canvas_capacity(&self, urgent: bool) -> Result<()> {
        if urgent && self.jobs.len() < super::MAX_JOBS + 4 {
            Ok(())
        } else {
            self.job_capacity()
        }
    }

    pub(super) fn canvas_job(
        &mut self,
        command: &Command,
        answer: impl Future<Output = std::result::Result<CanvasAnswer, Text>> + Send + 'static,
    ) {
        let command = command.clone();
        self.spawn(async move {
            Completion::Canvas {
                command,
                result: answer.await,
            }
        });
    }
}

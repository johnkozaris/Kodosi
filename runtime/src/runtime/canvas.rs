//! What a person asks of the canvas of a session, here or on another computer.

use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::Runtime;
use crate::{Command, Result, canvas::CanvasAnswer, protocol::parse_id, terminal::Board};

impl Runtime {
    pub(super) fn canvas_to_ask(&self, session: &str, urgent: bool) -> Result<Arc<dyn Board>> {
        let id = parse_id(session)?;
        self.reachable(id)?;
        self.canvas_capacity(urgent)?;
        self.canvas_target(id)
    }

    /// Some places are kept free, so that a person can always take the control of a computer back.
    pub(super) fn canvas_capacity(&self, urgent: bool) -> Result<()> {
        if urgent && self.jobs.len() < super::MAX_JOBS + 4 {
            Ok(())
        } else {
            self.job_capacity()
        }
    }

    pub(super) fn canvas_job(
        &mut self,
        command: &Command,
        answer: impl Future<Output = Result<CanvasAnswer>> + Send + 'static,
    ) {
        self.spawn_for(command, answer, |runtime, command, answer| {
            if let Some(Ok(id)) = command.session_id().map(Uuid::parse_str) {
                runtime.hear_terminal(id);
            }
            runtime.result_with(command, json!({ "answer": answer }));
            Ok(())
        });
    }
}

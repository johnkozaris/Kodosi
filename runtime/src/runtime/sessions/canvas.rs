//! What a person asks of the canvas of a session, here or on another computer.

use std::sync::Arc;

use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    Command, Error, Result, canvas::CanvasAnswer, ids::parse_id, protocol::Reply, terminal::Board,
};

impl Runtime {
    pub(in crate::runtime) fn canvas_to_ask(
        &self,
        session: &str,
        urgent: bool,
    ) -> Result<Arc<dyn Board>> {
        let id = parse_id(session)?;
        self.reachable(id)?;
        self.canvas_capacity(urgent)?;
        self.canvas_target(id)
    }

    /// Some places are kept free, so that a person can always take the control of a computer back.
    pub(in crate::runtime) fn canvas_capacity(&self, urgent: bool) -> Result<()> {
        if urgent && self.jobs.len() < crate::runtime::MAX_JOBS + 4 {
            Ok(())
        } else {
            self.job_capacity()
        }
    }

    pub(in crate::runtime) fn canvas_job(
        &mut self,
        command: &Command,
        answer: impl Future<Output = Result<CanvasAnswer>> + Send + 'static,
    ) {
        self.spawn_for(command, answer, |runtime, command, answer| {
            if let Some(Ok(id)) = command.session_id().map(Uuid::parse_str) {
                runtime.hear_terminal(id);
                if let CanvasAnswer::Desktop { state } = &answer {
                    runtime.window_answered(id, state);
                }
            }
            runtime.reply(command, reply(command, answer)?);
            Ok(())
        });
    }
}

fn reply(command: &Command, answer: CanvasAnswer) -> Result<Reply> {
    let answer = match answer {
        CanvasAnswer::Desktop { state } => CanvasAnswer::Desktop {
            state: state.shown(),
        },
        other => other,
    };
    Ok(match command {
        Command::CanvasAsk { .. } => Reply::CanvasAnswer { answer },
        Command::CanvasAttach { .. } => Reply::CanvasAttached { answer },
        Command::CanvasShow { .. } => Reply::CanvasShown { answer },
        Command::CanvasBrowse { .. } => Reply::CanvasBrowsed { answer },
        Command::CanvasDocument { .. } => Reply::CanvasDocument { answer },
        Command::CanvasDesktop { .. } => Reply::CanvasDesktop { answer },
        _ => return Err(Error::Invalid("expected a canvas command".to_owned())),
    })
}

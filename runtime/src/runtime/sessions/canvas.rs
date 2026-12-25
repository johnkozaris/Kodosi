//! What a person asks of the canvas of a session, here or on another computer.

use std::sync::Arc;

use uuid::Uuid;

use crate::runtime::{Runtime, person::dosi::ForDosi};
use crate::{
    Command, Error, Result,
    agents::{Agent, SessionFace},
    canvas::{CanvasAnswer, view::question},
    ids::parse_id,
    protocol::{Reply, SessionEntry},
    terminal::Board,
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

    /// The words go where the person would write them: to Dosi, into the chat of the agent, or into
    /// its terminal, where the person sends them.
    pub(in crate::runtime) fn mark_canvas(&mut self, command: &Command) -> Result<()> {
        let Command::CanvasMark {
            session_id,
            key,
            picture,
            note,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a marked picture".to_owned()));
        };
        let id = parse_id(session_id)?;
        let dosi = || {
            self.own_dosi_canvas()
                .filter(|canvas| canvas.id == *session_id)
        };
        let entry = self.entry(id).or_else(dosi).ok_or(Error::NotFound)?;
        let text = format!("{}{}", about(&entry, key), note.trim());
        let pictures = vec![picture.clone()];
        if entry.dosi {
            let message = ForDosi {
                text,
                context: None,
                device: self.dosi_elsewhere().map(|computer| computer.device),
            };
            return self.send_files_to_dosi(command, message, pictures, Vec::new());
        }
        let agent = entry.program.as_deref().and_then(Agent::named);
        let shown = self.faces.shown(self.scope.user.as_deref(), &entry);
        let chats = entry.face.is_some() && shown == SessionFace::Chat;
        match agent.filter(|_| chats) {
            Some(agent) => self.prompt_chat(command, agent, text, pictures),
            None => self.paste(command, text, pictures, &[]),
        }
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

/// The start of a question about a thing on the canvas of a session.
fn about(entry: &SessionEntry, key: &str) -> String {
    let browser = entry
        .canvas
        .as_ref()
        .and_then(|canvas| canvas.browser.as_ref());
    let page = browser.and_then(|browser| browser.tabs.iter().find(|tab| tab.active));
    question(key, page.map_or("", |page| &page.url), "")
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

//! What a person asks of the canvas of a session, here or on another computer.

use std::sync::Arc;

use uuid::Uuid;

use crate::runtime::{Runtime, person::dosi::ForDosi};
use crate::{
    Command, Error, Result,
    agents::{Agent, SessionFace},
    canvas::{CanvasAnswer, CanvasRequest, MOST_ERASED, view::question},
    ids::parse_id,
    protocol::{DraftPlace, Reply, SessionKind},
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
            expected_runtime_incarnation_id: run,
            key,
            pictures,
            address,
            text,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected marked pictures".to_owned()));
        };
        let id = parse_id(session_id)?;
        let dosi = || {
            self.own_dosi_canvas()
                .filter(|canvas| canvas.id == *session_id)
        };
        let entry = self.entry(id).or_else(dosi).ok_or(Error::NotFound)?;
        (entry.incarnation_id == *run).ok_or(Error::Stale)?;
        let folder = entry.working_dir.as_deref().unwrap_or_default();
        let about = question(folder, key, address.as_deref().unwrap_or_default(), "");
        let text = format!("{about}{}", text.trim());
        let pictures = pictures.clone();
        if entry.dosi {
            let elsewhere = entry.kind == SessionKind::Remote;
            let message = ForDosi {
                text,
                context: None,
                device: entry.host_device_id.filter(|_| elsewhere),
                drafted: false,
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

    /// The agent has what was marked and asked. So the words leave their box and the strokes their sheet. What
    /// somebody wrote or drew meanwhile stays.
    pub(in crate::runtime) fn marks_arrived(&mut self, command: &Command) {
        let Command::CanvasMark {
            session_id,
            key,
            strokes,
            sheet,
            text,
            ..
        } = command
        else {
            return;
        };
        let place = DraftPlace::Marks {
            session_id: session_id.clone(),
            key: key.clone(),
        };
        if let Ok(place) = self.draft_key(&place) {
            self.drafts.arrived(place, &text.as_str().into());
        }
        let canvas = parse_id(session_id).and_then(|id| self.canvas_target(id));
        let Ok(canvas) = canvas else {
            return;
        };
        for strokes in strokes.chunks(MOST_ERASED) {
            let erasing = canvas.ask(CanvasRequest::Erase {
                key: key.clone(),
                sheet: sheet.clone(),
                strokes: strokes.to_vec(),
            });
            self.spawn(erasing, |_, erased, _| {
                if let Err(error) = erased {
                    tracing::warn!(%error, "strokes that an agent has stay on their sheet");
                }
            });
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
        self.spawn_for(command, answer, Self::canvas_answered);
    }

    pub(in crate::runtime) fn canvas_answered(
        &mut self,
        command: &Command,
        answer: CanvasAnswer,
    ) -> Result<()> {
        if let Some(Ok(id)) = command.session_id().map(Uuid::parse_str) {
            self.hear_terminal(id);
            if let CanvasAnswer::Desktop { state } = &answer {
                self.window_answered(id, state);
            }
        }
        self.reply(command, reply(command, answer)?);
        Ok(())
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

//! What a person, an agent or a command types into a session.

use std::{collections::HashMap, path::PathBuf};

use bytes::Bytes;
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use uuid::Uuid;

use super::target::type_line;
use crate::runtime::Runtime;
use crate::{
    Command, CommandEnvelope, Error, Result,
    files::{MOST_PASTED_FILES, Picture},
    protocol::SessionStatus,
    terminal::{Answer, CellPixels, ViewSize},
};

const MAX_TYPING: usize = 32;

/// What is on its way to the sessions, and what of it did not arrive.
#[derive(Default)]
pub(in crate::runtime) struct Inputs {
    waiting: HashMap<Uuid, usize>,
    sent: u64,
    notices: HashMap<Uuid, InputNotice>,
}

impl Inputs {
    pub(in crate::runtime) fn notice(&self, session: &str) -> Option<crate::text::Text> {
        if self.notices.is_empty() {
            return None;
        }
        let notice = self.notices.get(&Uuid::parse_str(session).ok()?)?;
        Some(notice.text())
    }

    #[cfg(test)]
    pub(in crate::runtime) fn waits(&self, session: &Uuid) -> bool {
        self.waiting.contains_key(session)
    }

    pub(in crate::runtime) fn arrived(&mut self, session: Uuid) {
        if let Some(waiting) = self.waiting.get_mut(&session) {
            *waiting = waiting.saturating_sub(1);
            if *waiting == 0 {
                self.waiting.remove(&session);
            }
        }
    }

    pub(in crate::runtime) fn retain(&mut self, keep: impl Fn(&Uuid) -> bool) {
        self.notices.retain(|session, _| keep(session));
    }
}

struct InputNotice {
    through: u64,
    unconfirmed: bool,
}

impl InputNotice {
    fn text(&self) -> crate::text::Text {
        if self.unconfirmed {
            text!("Input delivery is unconfirmed. Check the terminal before sending again.")
        } else {
            crate::terminal::input_lost()
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn finish_input(
        &mut self,
        session: Uuid,
        incarnation: Uuid,
        number: u64,
        confirmed: bool,
        result: Result<()>,
        reply: Option<oneshot::Sender<Result<()>>>,
    ) {
        let changed = match &result {
            Ok(())
                if confirmed
                    && self
                        .inputs
                        .notices
                        .get(&session)
                        .is_some_and(|notice| number > notice.through) =>
            {
                self.inputs.notices.remove(&session);
                true
            }
            Err(Error::Input { unconfirmed, .. })
                if self.check_incarnation(session, incarnation).is_ok() =>
            {
                self.note_input_failure(session, *unconfirmed)
            }
            _ => false,
        };
        if changed {
            self.publish_catalog();
        }
        if let Some(reply) = reply {
            drop(reply.send(result));
        } else if let Err(error) = result
            && !matches!(
                error,
                Error::Stopped | Error::NotFound | Error::Input { .. }
            )
        {
            tracing::warn!(%error, "input did not reach its terminal");
        }
    }

    pub(in crate::runtime) fn note_input_failure(
        &mut self,
        session: Uuid,
        unconfirmed: bool,
    ) -> bool {
        let old = self
            .inputs
            .notices
            .get(&session)
            .map(|notice| notice.unconfirmed);
        let unconfirmed = unconfirmed || old == Some(true);
        self.inputs.notices.insert(
            session,
            InputNotice {
                through: self.inputs.sent,
                unconfirmed,
            },
        );
        old != Some(unconfirmed)
    }

    fn admit_input(&self, session: Uuid, bytes: &[u8]) -> Result<()> {
        let Some(remote) = self.views.session(session) else {
            return self.job_capacity();
        };
        // While the connection is away for a moment, what a person types waits on its line, also when
        // the server says already that the computer is offline.
        let status = self.remote_status(session, self.remotes.is_online(session));
        let waiting = self.inputs.waiting.get(&session).copied();
        let admitted = if status != SessionStatus::Running {
            Err(self.remotes.offline(session))
        } else if waiting.is_some_and(|count| count >= MAX_TYPING) {
            Err(Error::Busy)
        } else {
            self.job_capacity()
        };
        admitted.map_err(|error| {
            remote.lose_input(bytes);
            error.before_send().of_input()
        })
    }

    pub(in crate::runtime) fn input(
        &mut self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
        permit: OwnedSemaphorePermit,
        reply: Option<oneshot::Sender<Result<()>>>,
    ) {
        let target = self
            .check_incarnation(session, incarnation)
            .and_then(|()| self.target(session))
            .and_then(|target| self.admit_input(session, &bytes).map(|()| target));
        match target {
            Ok(target) => {
                self.inputs.sent += 1;
                let number = self.inputs.sent;
                // Clearing an earlier warning requires one host receipt. Normal typing stays pipelined.
                let confirm = self.inputs.notices.contains_key(&session)
                    && !self.inputs.waiting.contains_key(&session);
                if !self.here.hosts(&session) {
                    *self.inputs.waiting.entry(session).or_default() += 1;
                }
                let admission = target.write_input(connection, bytes, confirm);
                let typing = async move {
                    let result = admission.await;
                    drop(permit);
                    result
                };
                self.spawn(typing, move |runtime, result, current| {
                    runtime.inputs.arrived(session);
                    if current {
                        runtime.finish_input(session, incarnation, number, confirm, result, reply);
                    } else if let Some(reply) = reply {
                        drop(reply.send(Err(Error::Stale)));
                    }
                });
            }
            Err(error) => {
                let number = self.inputs.sent;
                self.finish_input(session, incarnation, number, false, Err(error), reply)
            }
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn terminal_job(
        &mut self,
        command: &Command,
        response: impl Future<Output = Result<()>> + Send + 'static,
    ) {
        let command = command.clone();
        self.spawn(response, move |runtime, result, current| {
            if !current {
                return runtime.error(&command, &Error::Stale);
            }
            if result.is_err()
                && let Command::CloseSession { session_id, .. } = &command
                && runtime.faces.finish(session_id)
            {
                runtime.publish_catalog();
            }
            match result {
                Ok(()) => runtime.result(&command),
                Err(_) if runtime.closed_and_gone(&command) => runtime.result(&command),
                Err(error) => runtime.error(&command, &error),
            }
            if let Some(id) = command.session_id().and_then(|id| Uuid::parse_str(id).ok()) {
                runtime.action_finished(id, command.request_id());
            }
        });
    }

    /// Passes an answer on to the one who waits for it.
    pub(in crate::runtime) fn pass_on<T: Send + 'static>(
        &mut self,
        answer: Answer<T>,
        reply: oneshot::Sender<Result<T>>,
    ) {
        self.spawn(answer, |_, result, current| {
            drop(reply.send(if current { result } else { Err(Error::Stale) }));
        });
    }

    pub(in crate::runtime) fn send_input(
        &mut self,
        command: &Command,
        text: &str,
        enter: bool,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let input = if enter {
            type_line(&target, text.to_owned(), false)
        } else {
            target.send_input(Bytes::from(text.to_owned()))
        };
        self.terminal_job(command, input);
        Ok(())
    }

    pub(in crate::runtime) fn paste(
        &mut self,
        command: &Command,
        text: String,
        pictures: Vec<String>,
        files: &[String],
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        if !self.here.hosts(&id) && pictures.len() + files.len() > MOST_PASTED_FILES {
            return Err(Error::Refused(text!(
                "Kodosi sends up to {most} files at a time to a session of another computer.",
                most = MOST_PASTED_FILES
            )));
        }
        let target = self.target(id)?;
        let files = files.iter().map(PathBuf::from).collect();
        self.terminal_job(command, async move {
            let mut images = Vec::with_capacity(pictures.len());
            for path in pictures {
                let picture = Picture::read(path).await;
                images.push(picture.map_err(Error::before_send)?.into_file());
            }
            target.paste(text, images, files).await
        });
        Ok(())
    }

    pub(in crate::runtime) fn terminal_command(
        &mut self,
        envelope: &CommandEnvelope,
        connection: Uuid,
        reply: oneshot::Sender<Result<()>>,
    ) {
        match self.terminal_response(envelope, connection) {
            Ok(response) => self.pass_on(response, reply),
            Err(error) => drop(reply.send(Err(error))),
        }
    }

    fn terminal_response(
        &self,
        envelope: &CommandEnvelope,
        connection: Uuid,
    ) -> Result<Answer<()>> {
        if self.is_stale(envelope) {
            return Err(Error::Stale);
        }
        self.job_capacity()?;
        let target = || self.target(self.command_session(&envelope.command)?);
        match &envelope.command {
            Command::Resize {
                cols,
                rows,
                cell_width_pixels: width,
                cell_height_pixels: height,
                ..
            } => {
                let cell = CellPixels {
                    width: *width,
                    height: *height,
                };
                Ok(target()?.resize(connection, ViewSize::new(*rows, *cols, cell)?, false))
            }
            Command::Focus { returning, .. } => Ok(target()?.focus(connection, true, *returning)),
            Command::Blur { .. } => Ok(target()?.focus(connection, false, false)),
            _ => Err(Error::Invalid("expected terminal control".to_owned())),
        }
    }
}

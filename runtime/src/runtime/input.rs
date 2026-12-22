//! What a person, an agent or a command types into a session.

use std::collections::HashMap;

use bytes::Bytes;
use futures_util::FutureExt as _;
use tokio::sync::{OwnedSemaphorePermit, oneshot};
use uuid::Uuid;

use super::{Runtime, completion::Completion, target::TerminalTarget};
use crate::{Command, Error, Result, protocol::parse_id};

const MAX_TYPING: usize = 32;

pub(super) fn input_failure(error: Error) -> Error {
    match error {
        Error::Stopped | Error::NotFound => error,
        error => Error::Input {
            unconfirmed: !matches!(error, Error::Refused(_) | Error::Busy | Error::Stale),
            reason: error.text(),
        },
    }
}

/// What is on its way to the sessions, and what of it did not arrive.
#[derive(Default)]
pub(super) struct Inputs {
    waiting: HashMap<Uuid, usize>,
    sent: u64,
    notices: HashMap<Uuid, InputNotice>,
}

impl Inputs {
    pub(super) fn notice(&self, session: &str) -> Option<crate::text::Text> {
        if self.notices.is_empty() {
            return None;
        }
        let notice = self.notices.get(&Uuid::parse_str(session).ok()?)?;
        Some(notice.text())
    }

    #[cfg(test)]
    pub(super) fn waits(&self, session: &Uuid) -> bool {
        self.waiting.contains_key(session)
    }

    pub(super) fn arrived(&mut self, session: Uuid) {
        if let Some(waiting) = self.waiting.get_mut(&session) {
            *waiting = waiting.saturating_sub(1);
            if *waiting == 0 {
                self.waiting.remove(&session);
            }
        }
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&Uuid) -> bool) {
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
            text!("Kodosi did not send some of your last input.")
        }
    }
}

impl Runtime {
    pub(super) fn finish_input(
        &mut self,
        session: Uuid,
        incarnation: Uuid,
        number: u64,
        result: Result<()>,
        reply: Option<oneshot::Sender<Result<()>>>,
    ) {
        let changed = match &result {
            Ok(())
                if self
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

    pub(super) fn note_input_failure(&mut self, session: Uuid, unconfirmed: bool) -> bool {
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

    fn admit_input(&self, session: Uuid, target: TerminalTarget) -> Result<TerminalTarget> {
        let remote = matches!(target, TerminalTarget::Remote(_));
        let admitted = self.job_capacity().and_then(|()| {
            if remote
                && self
                    .inputs
                    .waiting
                    .get(&session)
                    .is_some_and(|waiting| *waiting >= MAX_TYPING)
            {
                Err(Error::Busy)
            } else {
                self.reachable(session)
            }
        });
        match admitted {
            Ok(()) => Ok(target),
            Err(error) if remote => Err(input_failure(error.before_send())),
            Err(error) => Err(error),
        }
    }

    pub(super) fn input(
        &mut self,
        session: Uuid,
        incarnation: Uuid,
        connection: Uuid,
        bytes: Bytes,
        permit: OwnedSemaphorePermit,
        reply: Option<oneshot::Sender<Result<()>>>,
    ) {
        let result = self
            .check_incarnation(session, incarnation)
            .and_then(|()| self.target(session))
            .and_then(|target| self.admit_input(session, target));
        match result {
            Ok(target) => {
                self.inputs.sent += 1;
                let number = self.inputs.sent;
                let admission = match target {
                    #[cfg(feature = "host")]
                    TerminalTarget::Local(terminal) => {
                        terminal.write_input(connection, bytes).boxed()
                    }
                    TerminalTarget::Remote(terminal) => {
                        *self.inputs.waiting.entry(session).or_default() += 1;
                        // Clearing an earlier warning requires a host receipt. Normal typing stays pipelined.
                        let written = terminal.write_input(
                            connection,
                            bytes,
                            self.inputs.notices.contains_key(&session),
                        );
                        async move { written.await.map_err(input_failure) }.boxed()
                    }
                };
                self.spawn(async move {
                    let result = admission.await;
                    drop(permit);
                    Completion::Typed {
                        session,
                        incarnation,
                        number,
                        reply,
                        result,
                    }
                });
            }
            Err(error) => {
                self.finish_input(session, incarnation, self.inputs.sent, Err(error), reply)
            }
        }
    }
}

impl Runtime {
    pub(super) fn terminal_job(
        &mut self,
        command: &Command,
        response: impl Future<Output = Result<()>> + Send + 'static,
    ) {
        let command = command.clone();
        self.spawn(async move {
            Completion::Terminal {
                command,
                result: response.await,
            }
        });
    }

    pub(super) fn send_input(&mut self, command: &Command) -> Result<()> {
        let Command::Input {
            session_id,
            expected_runtime_incarnation_id,
            text,
            enter,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected terminal input".to_owned()));
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(expected_runtime_incarnation_id)?)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let input = if *enter {
            target.type_line(text.clone(), false)
        } else {
            target.send_input(Bytes::from(text.clone().into_bytes()))
        };
        self.terminal_job(command, input);
        Ok(())
    }

    pub(super) fn paste(&mut self, command: &Command) -> Result<()> {
        let Command::Paste {
            session_id,
            expected_runtime_incarnation_id,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a paste".to_owned()));
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(expected_runtime_incarnation_id)?)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let command = command.clone();
        self.spawn(async move {
            let result = match &command {
                Command::Paste {
                    text,
                    pictures,
                    files,
                    ..
                } => target.paste(text, pictures, files).await,
                _ => Err(Error::Invalid("expected a paste".to_owned())),
            };
            Completion::Terminal { command, result }
        });
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(super) fn send_message(&mut self, command: &Command) -> Result<()> {
        let Command::Message {
            session_id,
            expected_runtime_incarnation_id,
            text,
            from_session_id,
            agent,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a message".to_owned()));
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(expected_runtime_incarnation_id)?)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let from = from_session_id.as_deref().map(parse_id).transpose()?;
        if from == Some(id) {
            return Err(Error::Invalid(
                "This is your own session. Send the message to another session.".to_owned(),
            ));
        }
        let line = crate::chat::relay::message_line(&self.sender(from, agent.as_deref()), text);
        let delivery = self.target(id)?.type_line(line, true);
        self.terminal_job(command, delivery);
        Ok(())
    }

    pub(super) fn terminal_command(
        &mut self,
        command: &Command,
        connection: Uuid,
        reply: oneshot::Sender<Result<()>>,
    ) {
        match self.terminal_response(command, connection) {
            Ok(response) => self.spawn(async move {
                Completion::HeadlessControl {
                    reply,
                    result: response.await,
                }
            }),
            Err(error) => drop(reply.send(Err(error))),
        }
    }

    fn terminal_response(
        &self,
        command: &Command,
        connection: Uuid,
    ) -> Result<std::pin::Pin<Box<dyn Future<Output = Result<()>> + Send>>> {
        self.job_capacity()?;
        let (session_id, incarnation_id) = match &command {
            Command::Resize {
                session_id,
                identity,
                ..
            } => (session_id, &identity.expected_runtime_incarnation_id),
            Command::Focus {
                session_id,
                expected_runtime_incarnation_id,
                ..
            }
            | Command::Blur {
                session_id,
                expected_runtime_incarnation_id,
                ..
            } => (session_id, expected_runtime_incarnation_id),
            _ => return Err(Error::Invalid("expected terminal control".to_owned())),
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(incarnation_id)?)?;
        let target = self.target(id)?;
        match command {
            Command::Resize { identity, .. } => {
                let (size, geometry) = identity.geometry()?;
                Ok(target.resize(connection, size, Some(geometry), false))
            }
            Command::Focus { returning, .. } => Ok(target.focus(connection, true, *returning)),
            Command::Blur { .. } => Ok(target.focus(connection, false, false)),
            _ => Err(Error::Invalid("expected terminal control".to_owned())),
        }
    }
}

//! The messages of an app to a chat, each one until the chat says that it has it.

use tokio::time::Instant;
use uuid::Uuid;

use super::{super::Runtime, Kept, Pipes, State};
use crate::{Command, Error, Result, chat::CHAT_PIPE, protocol::parse_id, text::Text};

pub(super) struct Unanswered {
    command: Command,
    pipe: Uuid,
    attempt: Uuid,
    pub(super) until: Instant,
}

impl Unanswered {
    fn matches(&self, pipe: Uuid, destination: &str) -> bool {
        self.pipe == pipe
            && matches!(&self.command, Command::ChatSend { destination: sent, .. } if sent == destination)
    }
}

impl Pipes {
    pub(super) fn is_chat(&self, pipe: Uuid) -> bool {
        self.open
            .get(&pipe)
            .is_some_and(|kept| kept.key == CHAT_PIPE)
    }

    /// Hands a chat a frame, and says over which connection it goes.
    pub(super) fn tell_chat(&self, pipe: Uuid, frame: Vec<u8>) -> Option<Uuid> {
        let kept = self.open.get(&pipe)?;
        let State::Open {
            sender, attempt, ..
        } = &kept.state
        else {
            return None;
        };
        (kept.key == CHAT_PIPE && sender.try_send(frame).is_ok()).then_some(*attempt)
    }

    /// The chat says that it has a message, or why not.
    fn answered(&mut self, pipe: Uuid, id: &str, destination: &str) -> Option<Command> {
        self.messages
            .get(id)
            .filter(|message| message.matches(pipe, destination))?;
        Some(self.messages.remove(id)?.command)
    }

    /// The messages that no answer can come for any more.
    fn lost_messages(&mut self) -> Vec<Command> {
        let now = Instant::now();
        let open = &self.open;
        self.messages
            .extract_if(|_, message| {
                message.until <= now
                    || !open
                        .get(&message.pipe)
                        .is_some_and(|kept| kept.carries(message.attempt))
            })
            .map(|(_, message)| message.command)
            .collect()
    }
}

impl Runtime {
    pub(in crate::runtime) fn send_to_chat(&mut self, command: &Command) -> Result<()> {
        let Command::ChatSend {
            pipe,
            destination,
            message_id,
            text,
            prompt_for,
            literal,
            pictures,
            files,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a chat message".to_owned()));
        };
        let pipe = parse_id(pipe)?;
        let kept = self
            .pipes
            .open
            .get(&pipe)
            .filter(|kept| kept.key == CHAT_PIPE)
            .ok_or(Error::NotFound)?;
        if let Some(target) = prompt_for {
            self.check_incarnation(kept.session, parse_id(&target.incarnation_id)?)?;
        }
        if let Some(waiting) = self.pipes.messages.get_mut(message_id) {
            if !waiting.matches(pipe, destination) {
                return Err(Error::Busy);
            }
            waiting.command = command.clone();
            return Ok(());
        }
        self.job_capacity()?;
        if let Some(target) = prompt_for {
            let frame = crate::chat::ChatRequest::message_frame(
                destination.clone(),
                message_id.clone(),
                text.clone(),
                Some(target.agent),
                false,
                &crate::terminal::Attached::default(),
            );
            self.deliver_message(command.clone(), pipe, frame);
            return Ok(());
        }
        let (destination, id, text, literal, pictures, files, command) = (
            destination.clone(),
            message_id.clone(),
            text.clone(),
            *literal,
            pictures.clone(),
            files.clone(),
            command.clone(),
        );
        let reading = async move {
            tokio::task::spawn_blocking(move || {
                crate::terminal::Attached::read(&pictures, &files).map(|attached| {
                    crate::chat::ChatRequest::message_frame(
                        destination,
                        id,
                        text,
                        None,
                        literal,
                        &attached,
                    )
                })
            })
            .await
            .unwrap_or_else(|error| Err(Error::Other(format!("The message was not read: {error}"))))
        };
        self.spawn(reading, move |runtime, frame, current| {
            match if current { frame } else { Err(Error::Stale) } {
                Ok(frame) => runtime.deliver_message(command, pipe, frame),
                Err(error) => runtime.error(&command, &error.before_send()),
            }
        });
        Ok(())
    }

    fn deliver_message(&mut self, command: Command, pipe: Uuid, frame: Vec<u8>) {
        let Command::ChatSend { message_id, .. } = &command else {
            return;
        };
        let id = message_id.clone();
        let Some(Kept {
            state: State::Open {
                sender, attempt, ..
            },
            ..
        }) = self.pipes.open.get(&pipe)
        else {
            self.error(
                &command,
                &Error::Refused(text!("The message did not go out. Send it again.")),
            );
            return;
        };
        let until = Instant::now() + crate::protocol::message_wait(frame.len());
        if sender.try_send(frame).is_err() {
            self.error(&command, &Error::Busy.before_send());
            return;
        }
        let attempt = *attempt;
        self.pipes.messages.insert(
            id,
            Unanswered {
                command,
                pipe,
                attempt,
                until,
            },
        );
    }

    pub(in crate::runtime) fn message_answered(
        &mut self,
        pipe: Uuid,
        id: &str,
        destination: &str,
        refusal: Option<Text>,
    ) {
        let Some(command) = self.pipes.answered(pipe, id, destination) else {
            return;
        };
        match refusal {
            None => self.result(&command),
            Some(refusal) => self.error(&command, &Error::Refused(refusal)),
        }
    }

    pub(in crate::runtime) fn expire_messages(&mut self) {
        for command in self.pipes.lost_messages() {
            self.error(
                &command,
                &Error::Text(text!(
                    "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
                )),
            );
        }
    }
}

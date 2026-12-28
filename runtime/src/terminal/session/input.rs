//! What the task of a session does with what is typed into it: by a person in a view, by a
//! command, as a message for the agent, or as the first line of a new shell.

use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use kodosi_pty::ShutdownStage;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    size::Controller,
    task::Task,
    typing::{Done, Line, PendingWrite},
};
use crate::{
    Error, Result,
    agents::Agent,
    chat::{Key, Press},
    terminal::{Said, agent_asks},
};

const START_PATIENCE: Duration = Duration::from_secs(3);
const START_LIMIT: Duration = Duration::from_secs(15);

impl Task {
    /// Types the first line of a new shell once it waits at its prompt, or lets the line go when
    /// the shell does not come to it.
    pub(super) fn type_start_line(&mut self) {
        let Some(waited) = self.typing.start_waits() else {
            return;
        };
        let prompt = self.pty.foreground_is_child()
            && (self.pty.reads_keys()
                || (kodosi_pty::CONSOLE_HOST && self.screen.is_quiet())
                || waited >= START_PATIENCE);
        if prompt {
            self.typing.type_start_line();
        } else if waited >= START_LIMIT {
            tracing::info!(id = %self.id, "skipped the start line because the shell is running another program");
            self.cancel_start();
        } else {
            return;
        }
        self.program.check_soon();
    }

    fn cancel_start(&mut self) {
        if self.typing.starting() {
            self.typing.start_is_over();
            self.record.say(Said::StartCancelled);
        }
    }

    fn admit_keys(&mut self, write: &mut PendingWrite) -> Result<()> {
        if self.typing.starting() {
            if !write.take_interrupt() {
                return Err(Error::Busy);
            }
            self.cancel_start();
        }
        Ok(())
    }

    pub(super) fn type_keys(&mut self, mut write: PendingWrite) {
        if self.admit_keys(&mut write).is_err() {
            // A view retries unconfirmed keys on reconnect. Consume them here.
            return write.finish(Ok(()));
        }
        self.typing.add_keys(write);
        self.record.set_stopped(false);
    }

    /// What a person types in a view, which also brings its size.
    pub(super) async fn take_typing(&mut self, connection: Uuid, mut write: PendingWrite) {
        let lifetime = match self.screen.views().authorization(connection) {
            Ok(lifetime) => lifetime,
            Err(error) => return write.refuse(error),
        };
        self.acted(Controller::Local(connection), lifetime.clone())
            .await;
        write.lasts_with(lifetime);
        self.type_keys(write);
    }

    /// The keys of a command, which wait for nobody and disturb nobody who types.
    pub(super) fn take_keys(&mut self, mut write: PendingWrite) {
        let allowed = self
            .typing
            .nobody_types()
            .and_then(|()| self.admit_keys(&mut write));
        if allowed.is_ok() {
            self.typing.change_hands();
            self.record.set_stopped(false);
        }
        self.typing.add_if(allowed, write);
    }

    pub(super) async fn take_message(
        &mut self,
        mut write: PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
    ) {
        let allowed = self
            .address_message(&mut write, delivery, connection, expected, false)
            .await;
        if allowed.is_ok() {
            self.record.set_stopped(false);
        }
        self.typing.add_if(allowed, write);
    }

    /// A key that the chat asks for. Everything that keeps a message out keeps an Enter out too,
    /// and an open question keeps an Escape out, because that would answer it.
    pub(super) async fn press(&mut self, press: Press) {
        let agent = Some(press.agent);
        let (taken, key) = match press.key {
            Key::Enter => (self.takes_message(agent).await.is_ok(), b"\r"),
            Key::Escape => (self.program.takes_escape(&self.pty, agent), b"\x1b"),
            Key::Answered => (
                self.program.takes_escape(&self.pty, agent)
                    && self.shown_question(press.agent).await.is_some(),
                b"\x1b",
            ),
        };
        let goes_in = taken && self.typing.press(key).is_ok();
        if goes_in {
            self.record.set_stopped(false);
        }
        let _heard = press.pressed.send(goes_in);
    }

    /// The line that lets a restored agent continue.
    pub(super) async fn take_resume(&mut self, mut write: PendingWrite, delivery: Uuid) {
        let allowed = if write.is_cancelled() || !self.program.rests() {
            Err(Error::Stale)
        } else {
            self.address_message(&mut write, delivery, None, None, true)
                .await
        };
        self.typing.add_if(allowed, write);
    }

    async fn address_message(
        &mut self,
        write: &mut PendingWrite,
        delivery: Uuid,
        connection: Option<Uuid>,
        expected: Option<Agent>,
        resumes: bool,
    ) -> Result<()> {
        self.typing.nobody_types()?;
        let (group, agent) = self.takes_message(expected).await?;
        let line = Line::new(delivery, connection, group, agent);
        self.typing
            .address(write, line, &self.screen, resumes)
            .await
    }

    /// The agent in front and its process group, if a line would reach its composer now.
    async fn takes_message(&mut self, expected: Option<Agent>) -> Result<(u32, Agent)> {
        let there = self.program.takes_message(&self.pty, expected)?;
        if self.shown_question(there.1).await.is_some() {
            return Err(Error::Text(agent_asks()));
        }
        Ok(there)
    }

    /// The question of this agent on the screen that a typed line would answer.
    pub(super) async fn shown_question(&mut self, agent: Agent) -> Option<&'static str> {
        let questions = agent.known().questions;
        if questions.is_empty() {
            return None;
        }
        let screen = self.screen.ask(|terminal| terminal.text(false)).await;
        crate::agents::asks(questions, &screen.ok()?)
    }

    pub(super) fn run_line(&mut self, line: &str) -> Result<()> {
        if self.typing.starting() {
            return Err(Error::Busy);
        }
        if !self.at_prompt(self.live_program().as_deref()) {
            return Err(Error::Refused(text!("This session runs a program.")));
        }
        self.typing.run_line(line)
    }

    pub(super) fn interrupt(&mut self) -> Result<()> {
        self.cancel_start();
        self.typing.change_hands();
        self.pty
            .request_shutdown(ShutdownStage::Interrupt)
            .map_err(Error::from)
    }

    pub(super) async fn paste(
        &mut self,
        authorization: Option<CancellationToken>,
        paths: Vec<PathBuf>,
        text: String,
        done: Done,
    ) {
        let gone = authorization
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        let write = if gone {
            Err(Error::Stale)
        } else if self.typing.starting() {
            Err(Error::Busy)
        } else {
            let paste = self.typing.pasted(&paths, &text);
            let pasted = self.screen.ask(move |terminal| terminal.paste(&paste));
            let pasted = pasted.await;
            pasted.and_then(|bytes| self.typing.write(Bytes::from(bytes), authorization))
        };
        match write {
            Ok(mut write) => {
                write.tells(done);
                self.type_keys(write);
            }
            // Only a refusal proves that no input reached the terminal.
            Err(error) => done(Err(Error::Refused(error.text()))),
        }
    }
}

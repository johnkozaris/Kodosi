//! A session on another computer, as the rest of the runtime reaches it. It hands the session's task a step.

use std::{future::ready, path::PathBuf, sync::Arc};

use bytes::Bytes;
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::mailbox::{Answer, MOST_WAITING_INPUT, Mailbox, Reply, refused, reserve};
use super::{Board, SessionChange, Subscription, Terminal, ViewSize};
use crate::check::Checked as _;
use crate::{
    Error, Result,
    files::SentFile,
    network::{
        CONTROL_TIMEOUT, FileUse, RemoteConnection, TerminalControl, TypingLine, unconfirmed,
    },
};

mod controls;
mod files;
mod screen;
mod task;

use controls::Queued;
use files::Outgoing;
use task::{Step, Task};

#[derive(Clone)]
pub(crate) struct RemoteTerminal {
    mailbox: Mailbox<Step>,
    input_budget: Arc<Semaphore>,
    typing: Arc<TypingLine>,
    hidden: watch::Sender<bool>,
    pub instance_id: Uuid,
}

impl RemoteTerminal {
    pub(crate) fn spawn(
        connection: RemoteConnection,
        changes: mpsc::Sender<SessionChange>,
    ) -> Self {
        let instance_id = Uuid::now_v7();
        let cancellation = CancellationToken::new();
        let (mailbox, steps) = Mailbox::new(cancellation.clone(), CONTROL_TIMEOUT, || {
            Error::Text(unconfirmed())
        });
        let (hidden, hidden_seen) = watch::channel(false);
        let typing = Arc::clone(&connection.typing);
        let task = Task::new(
            connection,
            steps,
            cancellation,
            changes,
            instance_id,
            hidden_seen,
        );
        tokio::spawn(task.run());
        Self {
            mailbox,
            input_budget: Arc::new(Semaphore::new(MOST_WAITING_INPUT)),
            typing,
            hidden,
            instance_id,
        }
    }

    /// What a person typed did not get as far as the queue, so the rest of its line must not go in either.
    pub(crate) fn lose_input(&self, bytes: &[u8]) {
        self.typing.lose(bytes);
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.mailbox.is_closed()
    }

    pub(crate) fn show(&self, shown: bool) {
        self.hidden
            .send_if_modified(|hidden| std::mem::replace(hidden, !shown) == shown);
    }

    pub(crate) fn resume(&self, connection: RemoteConnection) -> bool {
        let resumed = self
            .mailbox
            .send(Box::new(|task| Box::pin(task.resume(connection))));
        resumed.is_ok()
    }

    pub(crate) fn disconnect(&self) {
        self.mailbox.close();
    }

    /// Brings a file to the computer of the session and says where it is there.
    pub(crate) fn send_file(&self, file: SentFile, to: FileUse) -> Answer<String> {
        let (done, attached) = oneshot::channel();
        let queued = self.mailbox.send(Box::new(move |task| {
            Box::pin(task.take_file(Outgoing { file, to, done }))
        }));
        Box::pin(async move {
            queued?;
            attached.await.unwrap_or(Err(Error::Stale))
        })
    }

    pub(crate) fn tell(&self, control: TerminalControl) -> Answer<()> {
        done(self.control(Queued::new(None, control)))
    }

    fn control(&self, queued: Queued) -> Answer<Value> {
        self.post(queued).unwrap_or_else(refused)
    }

    fn post(&self, mut queued: Queued) -> Result<Answer<Value>> {
        self.mailbox.post(|reply| {
            queued.reply = Some(reply);
            Box::new(|task| Box::pin(task.take_control(queued)))
        })
    }

    fn input(&self, view: Option<Uuid>, bytes: Bytes, confirm: bool) -> Result<Answer<Value>> {
        let budget = reserve(&self.input_budget, bytes.len(), 0)?;
        let control = TerminalControl::Input {
            bytes: bytes.into(),
        };
        self.post(Queued {
            budget: Some(budget),
            confirm,
            ..Queued::new(view, control)
        })
    }

    /// Does `work` as soon as the connection is there.
    fn when_connected<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Task, Reply<T>) + Send + 'static,
    ) -> Answer<T> {
        self.mailbox.ask(|reply| {
            Box::new(|task| {
                Box::pin(task.hold(Box::new(|there| match there {
                    Ok(_) if reply.is_closed() => {}
                    Ok(task) => work(task, reply),
                    Err(error) => drop(reply.send(Err(error))),
                })))
            })
        })
    }
}

impl Terminal for RemoteTerminal {
    fn subscribe(&self) -> Answer<Subscription> {
        self.mailbox
            .ask(|reply| Box::new(|task| Box::pin(task.subscribe(reply))))
    }

    /// Holds also while the connection is away. The other computer hears it once it is back.
    fn focus(&self, view: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.mailbox.ask(move |reply| {
            Box::new(move |task| {
                drop(reply.send(task.focus(view, focused, returning)));
                Box::pin(ready(Ok(())))
            })
        })
    }

    fn resize(&self, view: Uuid, size: ViewSize, claim: bool) -> Answer<()> {
        let control = TerminalControl::Resize { size, claim };
        done(self.control(Queued::new(Some(view), control)))
    }

    fn read(&self, history: bool) -> Answer<String> {
        let subscribing = self.subscribe();
        Box::pin(async move {
            let mut view = subscribing.await?;
            let policy = ghostty_vt::TerminalPolicy {
                console: view.checkpoint.console,
            };
            ghostty_vt::Terminal::from_snapshot(view.checkpoint.snapshot(), policy)
                .and_then(|mut screen| {
                    while let Ok(since) = view.data.try_recv() {
                        screen.write(&since.bytes)?;
                    }
                    screen.text(history)
                })
                .map_err(|error| Error::Other(error.to_string()))
        })
    }

    fn write_input(&self, view: Uuid, bytes: Bytes, confirm: bool) -> Answer<()> {
        let written = self
            .input(Some(view), bytes.clone(), confirm)
            .inspect_err(|_| self.lose_input(&bytes))
            .map_or_else(|error| refused(error.before_send()), done);
        Box::pin(async move { written.await.map_err(Error::of_input) })
    }

    fn send_input(&self, bytes: Bytes) -> Answer<()> {
        self.input(None, bytes, true).map_or_else(refused, done)
    }

    fn message(&self, text: String, delivery: Uuid) -> Answer<()> {
        self.tell(TerminalControl::Message { delivery, text })
    }

    fn paste(&self, text: String, pictures: Vec<SentFile>, files: Vec<PathBuf>) -> Answer<()> {
        let terminal = self.clone();
        Box::pin(async move {
            let mut names = Vec::with_capacity(pictures.len() + files.len());
            for picture in pictures {
                let sent = terminal.send_file(picture, FileUse::Paste).await;
                names.push(sent.map_err(Error::before_send)?);
            }
            for path in files {
                let file = SentFile::read(path, true).await;
                let file = file.map_err(Error::before_send)?;
                let sent = terminal.send_file(file, FileUse::Paste).await;
                names.push(sent.map_err(Error::before_send)?);
            }
            let paste = Queued::new(None, TerminalControl::Paste { names, text });
            let result = terminal.post(paste).map_err(Error::before_send)?.await?;
            if result["accepted"] == true {
                Ok(())
            } else if let Some(message) = result.get("refused") {
                Err(Error::Refused(serde_json::from_value(message.clone())?))
            } else {
                Err(Error::Text(crate::error::other_version()))
            }
        })
    }

    fn end(&self, closing: bool) -> Answer<()> {
        self.tell(if closing {
            TerminalControl::Close
        } else {
            TerminalControl::Interrupt
        })
    }
}

impl Board for RemoteTerminal {
    fn attach(&self, file: SentFile, page: bool) -> Answer<String> {
        self.send_file(file, if page { FileUse::Page } else { FileUse::Canvas })
    }

    fn ask(&self, request: crate::canvas::CanvasRequest) -> Answer<crate::canvas::CanvasAnswer> {
        let control = TerminalControl::Canvas { request };
        let answer = self.when_connected(|task, reply| task.ask(control, reply));
        Box::pin(async move {
            serde_json::from_value(answer.await?)
                .ok()
                .filter(crate::canvas::CanvasAnswer::is_valid)
                .ok_or_else(|| Error::Text(crate::error::other_version()))
        })
    }

    fn open(
        &self,
        pipe: Uuid,
        _view: Uuid,
        key: String,
        name: String,
    ) -> Answer<crate::pipe::PipeEnds> {
        self.when_connected(move |task, reply| drop(reply.send(task.open(pipe, key, name))))
    }
}

fn done(answer: Answer<Value>) -> Answer<()> {
    Box::pin(async move { answer.await.map(drop) })
}

#[cfg(test)]
mod tests;

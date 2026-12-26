//! A session on another computer, as this device follows it.

use std::{collections::VecDeque, future::ready, path::PathBuf, pin::Pin, sync::Arc};

use bytes::Bytes;
use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};
use serde_json::Value;
use tokio::{
    sync::{Semaphore, mpsc, oneshot, watch},
    task::JoinHandle,
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::mailbox::{Answer, MOST_WAITING_INPUT, Mailbox, Reply, refused, reserve};
use super::{Board, SessionChange, Subscription, Terminal, Told, ViewSize};
use crate::check::Checked as _;
use crate::{
    Error, Result,
    files::SentFile,
    network::{
        CONTROL_TIMEOUT, FileUse, Moment, RECONNECT_WAIT, RemoteConnection, RemoteControl,
        RemoteUpdate, TerminalControl, TerminalEnd, TypingLine, connection_lost, file_lost,
        is_too_old, unconfirmed,
    },
    text::Text,
};

mod controls;
mod files;
mod screen;

use controls::{Controls, Queued};
use files::{Files, Outgoing};
use screen::Screen;

const MOST_HELD: usize = 64;

/// What the task of a session on another computer does with its own state.
type Step = Box<dyn for<'a> FnOnce(&'a mut RemoteActor) -> BoxFuture<'a, Result<()>> + Send>;

/// Work that waits for the connection. It gets the task then, or hears why it does not go.
type Held = Box<dyn FnOnce(Result<&mut RemoteActor>) + Send>;

fn reconnecting() -> Text {
    text!("The connection to the other computer is not back yet, so Kodosi did not send this.")
}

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
        let actor = RemoteActor {
            steps,
            cancellation,
            changes,
            instance_id,
            hidden: hidden_seen,
            screen: Screen::new(connection.session.incarnation_id),
            host: connection.control_handle(),
            connection,
            link: Link::Open,
            controls: Controls::default(),
            files: Files::default(),
            held: VecDeque::new(),
            carrying: FuturesUnordered::new(),
        };
        tokio::spawn(actor.run());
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
            .send(Box::new(|actor| Box::pin(actor.resume(connection))));
        resumed.is_ok()
    }

    pub(crate) fn disconnect(&self) {
        self.mailbox.close();
    }

    /// Brings a file to the computer of the session and says where it is there.
    pub(crate) fn send_file(&self, file: SentFile, to: FileUse) -> Answer<String> {
        let (done, attached) = oneshot::channel();
        let queued = self.mailbox.send(Box::new(move |actor| {
            Box::pin(async move {
                actor.wake().await;
                actor.queue_file(Outgoing { file, to, done });
                Ok(())
            })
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
            Box::new(|actor| Box::pin(actor.take_control(queued)))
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
        work: impl FnOnce(&mut RemoteActor, Reply<T>) + Send + 'static,
    ) -> Answer<T> {
        self.mailbox.ask(|reply| {
            Box::new(|actor| {
                Box::pin(async move {
                    actor.wake().await;
                    actor.hold(Box::new(|there| match there {
                        Ok(_) if reply.is_closed() => {}
                        Ok(actor) => work(actor, reply),
                        Err(error) => drop(reply.send(Err(error))),
                    }));
                    Ok(())
                })
            })
        })
    }
}

impl Terminal for RemoteTerminal {
    fn subscribe(&self) -> Answer<Subscription> {
        self.mailbox.ask(|reply| {
            Box::new(|actor| {
                Box::pin(async move {
                    if actor.connection.session.dosi {
                        drop(reply.send(Err(Error::NotFound)));
                        return Ok(());
                    }
                    actor.wake().await;
                    actor.screen.subscribe(reply);
                    actor.ask_for_screen().await
                })
            })
        })
    }

    /// Holds also while the connection is away. The other computer hears it once it is back.
    fn focus(&self, view: Uuid, focused: bool, returning: bool) -> Answer<()> {
        self.mailbox.ask(move |reply| {
            Box::new(move |actor| {
                let lost = actor.link.is_lost();
                let lifetime = actor.screen.views().authorization(view);
                drop(reply.send(lifetime.map(|lifetime| {
                    actor
                        .controls
                        .focus(view, &lifetime, focused, returning, lost);
                })));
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
        let answer = self.when_connected(|actor, reply| {
            let host = actor.host.clone();
            actor.carrying.push(tokio::spawn(async move {
                let control = TerminalControl::Canvas { request };
                let answer = host.send_control(control).await;
                drop(reply.send(answer.map_err(Error::from)));
            }));
        });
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
        self.when_connected(move |actor, reply| {
            let opened = actor.host.open_pipe(pipe, key, name);
            let ends = opened.map(|(ends, carrying)| {
                actor.carrying.push(carrying);
                ends
            });
            drop(reply.send(ends.map_err(Error::from)));
        })
    }
}

fn done(answer: Answer<Value>) -> Answer<()> {
    Box::pin(async move { answer.await.map(drop) })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Open,
    Lost {
        since: Instant,
        /// Since when the first words wait, which can be before anybody noticed the loss.
        words: Moment,
    },
    /// Nobody looks, so the connection went away until somebody needs it.
    Paused,
}

impl Link {
    const fn is_lost(self) -> bool {
        matches!(self, Self::Lost { .. })
    }

    fn lost_too_long(self) -> bool {
        matches!(self, Self::Lost { since, .. } if since.elapsed() >= RECONNECT_WAIT)
    }

    /// The first words that wait are too old to go in, and none goes in without them.
    fn typing_is_over(self) -> bool {
        matches!(self, Self::Lost { words, .. } if is_too_old(words))
    }
}

enum Turn {
    Next,
    Failed(Text),
    Stop(Text),
    Ended(TerminalEnd),
}

impl From<Result<()>> for Turn {
    fn from(outcome: Result<()>) -> Self {
        outcome.map_or_else(|error| Self::Failed(error.text()), |()| Self::Next)
    }
}

struct RemoteActor {
    steps: mpsc::Receiver<Step>,
    cancellation: CancellationToken,
    changes: mpsc::Sender<SessionChange>,
    instance_id: Uuid,
    hidden: watch::Receiver<bool>,
    connection: RemoteConnection,
    host: RemoteControl,
    link: Link,
    screen: Screen,
    controls: Controls,
    files: Files,
    held: VecDeque<Held>,
    /// What still runs over the connection beside this task.
    carrying: FuturesUnordered<JoinHandle<()>>,
}

impl RemoteActor {
    async fn tell(&mut self, told: Told) {
        let change = SessionChange::There {
            id: self.connection.session.id,
            instance: self.instance_id,
            told,
        };
        drop(self.changes.send(change).await);
    }

    async fn resume(&mut self, connection: RemoteConnection) -> Result<()> {
        if connection.session.incarnation_id == self.connection.session.incarnation_id
            && self.link != Link::Open
        {
            self.host = connection.control_handle();
            self.connection = connection;
            self.link = Link::Open;
            self.tell(Told::Resumed).await;
        }
        Ok(())
    }

    fn queue_file(&mut self, file: Outgoing) {
        if self.link.lost_too_long() || self.link.is_lost() && file.to == FileUse::Paste {
            file.refuse(reconnecting());
        } else {
            self.files.queue(file);
        }
    }

    async fn send_next_file(&mut self) {
        let carries =
            self.link == Link::Open && (self.connection.session.dosi || self.screen.is_there());
        let lost_since = match self.link {
            Link::Lost { since, .. } => Some(since),
            _ => None,
        };
        let Some(file) = self.files.next(carries, lost_since) else {
            return;
        };
        let result = Box::pin(self.host.send_file(file.file.clone(), file.to));
        let told = self.files.send(file, result);
        self.tell(told).await;
    }

    async fn file_progress(&mut self, sent: u64, total: u64) {
        if let Some(progress) = self.files.progress(sent, total) {
            self.tell(progress).await;
        }
    }

    async fn file_sent(
        &mut self,
        file: Outgoing,
        result: std::result::Result<Option<String>, Text>,
    ) {
        let result = result.and_then(|key| key.ok_or_else(crate::error::other_version));
        self.tell(file.ended(&result)).await;
        file.answer(result);
    }

    /// The connection is gone, and with it the file on its way.
    async fn stop_file(&mut self, reason: Text) {
        if let Some(file) = self.files.stop() {
            self.file_sent(file, Err(reason)).await;
        }
    }

    /// Asks for a paused connection again.
    async fn wake(&mut self) {
        if self.link == Link::Paused {
            self.tell(Told::Wanted).await;
        }
    }

    async fn pause(&mut self) {
        self.link = Link::Paused;
        self.disconnected();
        self.tell(Told::Paused).await;
    }

    fn disconnected(&mut self) {
        self.connection.disconnect();
        self.screen.disconnected();
        self.controls.disconnected();
    }

    /// Waits for the connection to come back, unless nobody looks any more.
    async fn interrupt(&mut self, loss: Text) -> Option<Text> {
        self.screen.forget_left();
        if self.is_unseen() {
            return Some(loss);
        }
        let words = self.controls.words_since();
        self.link = Link::Lost {
            since: Instant::now(),
            words: words.unwrap_or_else(Moment::now),
        };
        self.disconnected();
        self.screen.refuse(&loss);
        self.controls.interrupted(&loss);
        self.stop_file(file_lost()).await;
        self.files.refuse(Some(FileUse::Paste), &reconnecting());
        self.tell(Told::Interrupted(loss)).await;
        None
    }

    /// Whether nobody looks. An app that shows only the chat has no view of the screen open.
    /// Nobody waits for a session that never came.
    fn is_unseen(&self) -> bool {
        self.screen.views().is_empty() && (*self.hidden.borrow() || self.screen.size().is_none())
    }

    fn is_idle(&self) -> bool {
        self.controls.is_idle()
            && !self.connection.typing.is_unconfirmed()
            && self.files.is_idle()
            && self.screen.is_idle()
            && self.held.is_empty()
            && self.steps.is_empty()
            && self.carrying.is_empty()
    }

    fn hold(&mut self, work: Held) {
        if self.link.lost_too_long() {
            work(Err(Error::Text(reconnecting())));
        } else if self.link == Link::Open {
            work(Ok(self));
        } else if self.held.len() < MOST_HELD {
            self.held.push_back(work);
        } else {
            work(Err(Error::Busy));
        }
    }

    fn refuse_held(&mut self, reason: &Text) {
        for work in self.held.drain(..) {
            work(Err(Error::Text(reason.clone())));
        }
    }

    async fn take_control(&mut self, queued: Queued) -> Result<()> {
        if !matches!(queued.control, TerminalControl::Resize { .. }) {
            self.wake().await;
        }
        let typing = &self.connection.typing;
        let too_late = if queued.is_input() {
            self.link.typing_is_over()
        } else {
            self.link.lost_too_long()
        };
        if too_late {
            queued.lose(typing, Error::Text(reconnecting()));
        } else {
            let lost = self.link.is_lost();
            self.controls.queue(queued, &self.screen, typing, lost);
        }
        Ok(())
    }

    /// Asks the other computer for a snapshot, if a view needs one.
    async fn ask_for_screen(&mut self) -> Result<()> {
        if self.link == Link::Open && self.screen.needs_snapshot() {
            self.host.request_checkpoint()?;
            self.screen.asked();
        }
        Ok(())
    }

    async fn update(&mut self, update: Option<RemoteUpdate>) -> Turn {
        let closed = matches!(update, Some(RemoteUpdate::Closed(_)));
        if (closed || matches!(update, None | Some(RemoteUpdate::Ended(_))))
            && let Some(answer) = self.controls.last_answer()
            && let Err(error) = self.controls.answered(answer)
            && !closed
        {
            return Turn::Failed(error.text());
        }
        let outcome = match update {
            None => return Turn::Failed(connection_lost()),
            Some(RemoteUpdate::Ended(end)) => return Turn::Ended(end),
            Some(RemoteUpdate::Closed(reason)) => return Turn::Failed(reason),
            Some(RemoteUpdate::Raw { sequence, bytes }) => self.screen.output(sequence, bytes),
            Some(RemoteUpdate::Resize(to)) => self.screen.resized(to),
            Some(RemoteUpdate::Checkpoint {
                checkpoint,
                next_sequence,
            }) => {
                let metadata = checkpoint.metadata.clone();
                let shown = self.screen.snapshot(checkpoint, next_sequence);
                if shown.is_ok()
                    && let Some(metadata) = metadata
                {
                    self.tell(Told::Metadata(*metadata)).await;
                }
                shown
            }
            Some(RemoteUpdate::Resync) => {
                self.screen.start_over();
                Ok(())
            }
            Some(RemoteUpdate::Metadata(metadata)) => {
                self.tell(Told::Metadata(metadata)).await;
                Ok(())
            }
            Some(RemoteUpdate::Stalled(stalled)) => {
                self.tell(Told::Stalled(stalled)).await;
                Ok(())
            }
            Some(RemoteUpdate::WordsLost(carried)) => {
                self.tell(Told::WordsLost(carried)).await;
                Ok(())
            }
            Some(RemoteUpdate::Direct(direct)) => {
                self.tell(Told::Direct(direct)).await;
                Ok(())
            }
            Some(RemoteUpdate::File { sent, total }) => {
                self.file_progress(sent, total).await;
                Ok(())
            }
        };
        outcome.into()
    }

    async fn maintain(&mut self) -> Result<()> {
        if self.link.typing_is_over() {
            self.controls
                .refuse_words(&self.connection.typing, &reconnecting());
        }
        if self.link.lost_too_long() {
            self.controls.refuse_waiting(&reconnecting());
            self.refuse_held(&reconnecting());
        }
        self.screen.tend();
        if self.screen.may_look_again() {
            self.ask_for_screen().await?;
        }
        Ok(())
    }

    fn due(&self) -> Option<Instant> {
        let waits = self.controls.has_waiting() || !self.held.is_empty();
        let given_up = match self.link {
            Link::Lost { words, .. } if self.controls.words_since().is_some() => {
                Some(words.monotonic + RECONNECT_WAIT)
            }
            Link::Lost { since, .. } if waits => Some(since + RECONNECT_WAIT),
            _ => None,
        };
        let screen = self.screen.due(self.link == Link::Open);
        given_up
            .into_iter()
            .chain(screen)
            .chain(self.files.due())
            .min()
    }

    async fn turn(&mut self, mut timer: Pin<&mut tokio::time::Sleep>) -> Turn {
        let open = self.link == Link::Open;
        if open && *self.hidden.borrow() && self.is_idle() {
            self.pause().await;
            return Turn::Next;
        }
        if open {
            for work in std::mem::take(&mut self.held) {
                work(Ok(self));
            }
            self.controls
                .send_next(&self.screen, &self.host, &self.connection.typing);
        }
        self.send_next_file().await;
        let due = self.due();
        if let Some(at) = due
            && timer.deadline() != at
        {
            timer.as_mut().reset(at);
        }
        let outcome = tokio::select! {
            () = self.cancellation.cancelled() => return Turn::Stop(connection_lost()),
            answer = self.controls.answer() => self.controls.answered(answer),
            () = self.connection.typing.room(), if open && self.controls.waits_for_room(&self.connection.typing) => Ok(()),
            (file, result) = self.files.sent() => { self.file_sent(file, result).await; Ok(()) }
            update = self.connection.updates.recv(), if open => match self.update(update).await {
                Turn::Next => Ok(()),
                turn => return turn,
            },
            step = self.steps.recv() => match step {
                Some(step) => step(self).await,
                None => return Turn::Stop(connection_lost()),
            },
            () = self.screen.views().stirred() => {
                if self.screen.views().behind() {
                    self.wake().await;
                }
                Ok(())
            }
            () = self.screen.views().read_up(), if open && self.screen.reads_on() => Ok(()),
            Some(_) = self.carrying.next() => Ok(()),
            Ok(()) = self.hidden.changed() => Ok(()),
            () = timer, if due.is_some() => Ok(()),
        };
        match outcome {
            Ok(()) => self.maintain().await.into(),
            failed => failed.into(),
        }
    }

    async fn run(mut self) {
        let timer = tokio::time::sleep_until(Instant::now());
        tokio::pin!(timer);
        let (reason, ended) = loop {
            if self.cancellation.is_cancelled() || self.link.is_lost() && self.is_unseen() {
                break (connection_lost(), None);
            }
            match self.turn(timer.as_mut()).await {
                Turn::Next => {}
                Turn::Failed(failure) => {
                    if let Some(reason) = self.interrupt(failure).await {
                        break (reason, None);
                    }
                }
                Turn::Stop(reason) => break (reason, None),
                Turn::Ended(end) => break (end.reason, Some(end.final_sequence)),
            }
        };
        self.cancellation.cancel();
        self.connection.disconnect();
        self.steps.close();
        self.screen.close(&reason, ended);
        self.stop_file(reason.clone()).await;
        self.files.refuse(None, &reason);
        self.controls.close(&self.connection.typing, &reason);
        self.refuse_held(&reason);
        self.tell(if ended.is_some() {
            Told::Ended
        } else {
            Told::Closed(reason)
        })
        .await;
    }
}

#[cfg(test)]
mod tests;

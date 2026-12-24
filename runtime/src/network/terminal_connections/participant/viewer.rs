//! A view of a session of another computer, for as long as it runs.

use std::{collections::BTreeMap, sync::Arc};

use bytes::Bytes;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};
use tokio_util::{
    sync::{CancellationToken, DropGuard},
    task::AbortOnDropHandle,
};
use uuid::Uuid;

use super::{
    super::{channel::Transport, media, peers::Media, route::Path},
    answers::{self, Answers, Reply},
    host_trusted,
    screen::{self, Keyframe, Receipts},
    upload::{self, Upload, file_not_confirmed},
};
use crate::network::{
    BackendClient, Error, RemoteUpdate, Result,
    http::Credentials,
    invalid,
    terminal_connections::{
        CHANNEL_SILENCE, TRUST_CHECK,
        channel::{self, Channel},
        pipe,
        route::{self, Finder},
        traffic::{RemoteRequest, TerminalControl},
        typing::{self, Carried, Line, TypingLine},
        wire::Frame,
    },
    wire::{self, ControlResult, FileArrival, FileOffer, FileStep, FileUse, SessionDto},
};

struct ViewerPipe {
    incoming: pipe::Incoming,
    _forwarder: DropGuard,
    video: Video,
}

enum Video {
    Idle,
    Offered(u16),
    Playing {
        media: Media,
        _receiver: AbortOnDropHandle<()>,
    },
}

impl ViewerPipe {
    fn relink(&mut self, link: Option<&Media>) {
        match (&self.video, link) {
            (Video::Offered(flow), Some(media)) => {
                self.video = match media::receive(media, *flow, self.incoming.frames.clone()) {
                    Some(receiver) => Video::Playing {
                        media: media.clone(),
                        _receiver: receiver,
                    },
                    None => Video::Idle,
                };
            }
            (Video::Playing { media, .. }, Some(current)) if media.same(current) => {}
            (Video::Playing { .. }, _) | (Video::Offered(_), None) => self.video = Video::Idle,
            _ => {}
        }
    }
}

pub(super) struct Viewer<T> {
    channel: Channel<T>,
    commands: mpsc::Receiver<RemoteRequest>,
    updates: mpsc::Sender<RemoteUpdate>,
    closing: mpsc::OwnedPermit<RemoteUpdate>,
    heard: Instant,
    heartbeat: u32,
    has_screen: bool,
    /// The session has shown its screen, or it has none.
    started: bool,
    ended: bool,
    keyframe: Keyframe,
    receipts: Receipts,
    typing: Arc<TypingLine>,
    line: watch::Receiver<Line>,
    /// This connection sent everything of the line before this. It waits until the session said how
    /// far it has a line that another connection carried before.
    sent: Option<u64>,
    answers: Answers,
    late: watch::Receiver<bool>,
    stalled: bool,
    path: watch::Receiver<Path>,
    told_path: Path,
    link: watch::Receiver<Option<Media>>,
    pipes: BTreeMap<Uuid, ViewerPipe>,
    finder: Finder,
    upload: Option<Upload>,
}

impl<T: Transport> Viewer<T> {
    pub(super) fn new(
        channel: Channel<T>,
        commands: mpsc::Receiver<RemoteRequest>,
        updates: mpsc::Sender<RemoteUpdate>,
        finder: Finder,
        typing: Arc<TypingLine>,
        (late, path, link): (
            watch::Receiver<bool>,
            watch::Receiver<Path>,
            watch::Receiver<Option<Media>>,
        ),
        terminal: bool,
    ) -> Result<Self> {
        // A full output queue must neither lose the final receipt nor block shutdown.
        let closing = updates
            .clone()
            .try_reserve_owned()
            .map_err(|_| Error::Closed)?;
        Ok(Self {
            channel,
            commands,
            updates,
            closing,
            heard: Instant::now(),
            heartbeat: 0,
            has_screen: terminal,
            started: !terminal,
            ended: false,
            keyframe: Keyframe::default(),
            receipts: Receipts::default(),
            line: typing.follow(),
            typing,
            sent: None,
            answers: Answers::default(),
            late,
            stalled: false,
            path,
            told_path: Path::Relay,
            link,
            pipes: BTreeMap::new(),
            finder,
            upload: None,
        })
    }

    pub(super) async fn finish(mut self, result: &Result<()>, cancel: &CancellationToken) {
        let gone = |error: &Error| matches!(error, Error::Backend { status: 404, .. });
        if self.ended || result.as_ref().is_err_and(gone) {
            self.answers.closed();
        }
        if !cancel.is_cancelled() {
            let reason = result.as_ref().err().map_or_else(
                || text!("The connection to the session ended."),
                Error::text,
            );
            drop(self.closing.send(RemoteUpdate::Closed(reason)));
        }
        cancel.cancel();
        self.channel.close().await;
    }

    pub(super) async fn run(
        &mut self,
        network: &BackendClient,
        credentials: &Credentials,
        dto: &SessionDto,
        public: &[u8],
    ) -> Result<()> {
        let timer = tokio::time::sleep_until(Instant::now());
        tokio::pin!(timer);
        let mut trust = tokio::time::interval(TRUST_CHECK);
        trust.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        trust.tick().await;
        self.name_line().await?;
        loop {
            if self.step(timer.as_mut(), &mut trust).await? {
                match host_trusted(network, credentials, dto, public).await {
                    Err(error) if error.unanswered() => {
                        tracing::warn!(%error, "host trust check got no answer; it will be tried again");
                    }
                    result => result?,
                }
            }
            if self.updates.is_closed() {
                return Ok(());
            }
        }
    }

    pub(super) async fn step(
        &mut self,
        mut timer: std::pin::Pin<&mut tokio::time::Sleep>,
        trust: &mut tokio::time::Interval,
    ) -> Result<bool> {
        let due = self.due();
        if due < timer.deadline() || timer.is_elapsed() {
            timer.as_mut().reset(due);
        }
        let receipt = self.receipts.due;
        tokio::select! {
            _ = trust.tick() => return Ok(true),
            () = timer => self.expire()?,
            () = self.updates.closed() => {}
            Ok(()) = self.late.changed() => {}
            Ok(()) = self.path.changed() => {}
            Ok(()) = self.link.changed() => {
                let media = self.link.borrow_and_update();
                for pipe in self.pipes.values_mut() {
                    pipe.relink(media.as_ref());
                }
            }
            () = std::future::ready(()), if self.upload.as_ref().is_some_and(Upload::wants_part) => self.send_part().await?,
            () = async { tokio::time::sleep_until(receipt.unwrap_or_else(Instant::now)).await }, if receipt.is_some() => {
                self.acknowledge().await?;
            }
            Ok(()) = self.line.changed() => self.send_typed().await?,
            // What was typed before goes first.
            request = self.commands.recv(), if self.sent.is_some() || !self.has_screen => match request {
                Some(request) => self.request(request).await?,
                None => return Err(Error::Closed),
            },
            frame = self.channel.receive() => match frame? {
                Some((frame, size)) => self.frame(frame, size as u64).await?,
                None => return Err(Error::Closed),
            },
            Some(frame) = self.finder.next() => {
                self.channel.send(&frame).await?;
            }
        }
        self.tell_stalled().await?;
        self.tell_path().await?;
        Ok(false)
    }

    fn due(&self) -> Instant {
        let upload = self.upload.as_ref().map(|upload| upload.deadline);
        [self.answers.next_deadline(), upload]
            .into_iter()
            .flatten()
            .fold(self.heard + CHANNEL_SILENCE, std::cmp::min)
    }

    fn expire(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.heard.elapsed() >= CHANNEL_SILENCE {
            return Err(Error::Text(text!("The session's computer did not answer.")));
        }
        self.answers.expire(now);
        if let Some(upload) = self.upload.take_if(|upload| upload.deadline <= now) {
            drop(upload.reply.send(Err(Error::Text(file_not_confirmed()))));
        }
        Ok(())
    }

    async fn acknowledge(&mut self) -> Result<()> {
        if let Some(receipt) = self.receipts.unsent() {
            self.channel.send(&receipt).await?;
        }
        Ok(())
    }

    pub(super) async fn name_line(&mut self) -> Result<()> {
        if self.has_screen {
            let line = self.typing.id;
            self.channel.send(&Frame::Typing { line }).await?;
            self.sent = self.typing.starts();
            self.send_typed().await?;
        }
        Ok(())
    }

    async fn send_typed(&mut self) -> Result<()> {
        while let Some(offset) = self.sent
            && let Some(bytes) = self.typing.after(offset)
        {
            let sent = offset + bytes.len() as u64;
            self.channel
                .send(&Frame::Input {
                    offset,
                    heartbeat: self.heartbeat,
                    bytes,
                })
                .await?;
            self.sent = Some(sent);
        }
        Ok(())
    }

    async fn send_request(&mut self, frame: Frame, reply: Reply) -> Result<Option<Reply>> {
        let encoded = match frame.encode() {
            Ok(encoded) => encoded,
            Err(error) => {
                drop(reply.send(Err(error)));
                return Ok(None);
            }
        };
        drop(frame);
        if let Err(error) = self.channel.send_encoded(encoded).await {
            drop(reply.send(Err(invalid(error.to_string()))));
            return Err(error);
        }
        Ok(Some(reply))
    }

    async fn request(&mut self, request: RemoteRequest) -> Result<()> {
        self.send_typed().await?;
        match request {
            RemoteRequest::Checkpoint => {
                if self.started {
                    self.channel.send(&Frame::Refresh).await?;
                }
            }
            RemoteRequest::File { file, to, reply } => self.offer(file, to, reply).await?,
            RemoteRequest::Control { control, reply } => {
                let read = matches!(
                    control,
                    TerminalControl::Canvas {
                        request: crate::canvas::CanvasRequest::Read { .. }
                    }
                );
                // A read names its file and revision; it doesn't act on the terminal's screen.
                if !self.started && !read {
                    drop(reply.send(Err(Error::Text(text!(
                        "Wait for the session to open before you change it."
                    )))));
                    return Ok(());
                }
                if !self.answers.has_room() {
                    drop(reply.send(Err(Error::Busy)));
                    return Ok(());
                }
                let request_id = Uuid::now_v7();
                let closes = matches!(control, TerminalControl::Close);
                let frame = Frame::Control {
                    request_id,
                    control,
                };
                let Some(reply) = self.send_request(frame, reply).await? else {
                    return Ok(());
                };
                self.answers.wait(request_id, reply, closes, read);
            }
            RemoteRequest::PipeOpen {
                pipe,
                key,
                name,
                frames,
                lifetime,
            } => {
                self.pipes.insert(
                    pipe,
                    ViewerPipe {
                        incoming: pipe::Incoming::new(frames),
                        _forwarder: lifetime.drop_guard(),
                        video: Video::Idle,
                    },
                );
                self.channel
                    .send(&Frame::PipeOpen { pipe, key, name })
                    .await?;
            }
            RemoteRequest::PipeData { pipe, more, part } => {
                if self.pipes.contains_key(&pipe) {
                    self.channel
                        .send(&Frame::PipeData { pipe, more, part })
                        .await?;
                }
            }
            RemoteRequest::PipeClose { pipe } => {
                if self.pipes.remove(&pipe).is_some() {
                    self.channel.send(&Frame::PipeClose { pipe }).await?;
                }
            }
        }
        Ok(())
    }

    async fn pipe_part(&mut self, pipe: Uuid, more: bool, part: Bytes) -> Result<()> {
        let Some(open) = self.pipes.get_mut(&pipe) else {
            return Ok(());
        };
        if !open.incoming.accept(part, more)? {
            self.pipes.remove(&pipe);
            self.channel.send(&Frame::PipeClose { pipe }).await?;
        }
        Ok(())
    }

    async fn frame(&mut self, frame: Frame, size: u64) -> Result<()> {
        self.heard = Instant::now();
        if frame.carries_output()
            && let Some(receipt) = self.receipts.got(size)
        {
            self.channel.send(&receipt).await?;
        }
        match frame {
            Frame::Keyframe {
                next_sequence,
                more,
                part,
            } => {
                let Some(checkpoint) = self.keyframe.take(next_sequence, more, &part)? else {
                    return Ok(());
                };
                self.acknowledge().await?;
                if std::mem::replace(&mut self.started, true) {
                    self.update(RemoteUpdate::Resync).await?;
                }
                self.update(RemoteUpdate::Checkpoint {
                    checkpoint,
                    next_sequence,
                })
                .await?;
            }
            Frame::Output {
                first_sequence,
                chunks,
            } => {
                for (sequence, bytes) in (first_sequence..).zip(chunks) {
                    self.update(RemoteUpdate::Raw { sequence, bytes }).await?;
                }
            }
            Frame::Resize(resize) => self.update(RemoteUpdate::Resize(resize)).await?,
            Frame::Metadata(metadata) => self.update(RemoteUpdate::Metadata(metadata)).await?,
            Frame::Heartbeat { number, .. } => {
                self.heartbeat = number;
                self.channel.send(&self.receipts.receipt()).await?;
            }
            Frame::End(end) => {
                self.ended = true;
                self.typing.confirm_all();
                self.update(RemoteUpdate::Ended(end)).await?;
                return Err(Error::Closed);
            }
            Frame::Typed { offset } => {
                if self.sent.is_none() {
                    let carried = self.typing.go_on(offset);
                    self.sent = Some(offset);
                    self.send_typed().await?;
                    if carried != Carried::On {
                        self.update(RemoteUpdate::WordsLost(carried)).await?;
                    }
                }
            }
            Frame::InputAck { offset } => {
                self.typing.confirm(offset)?;
                self.tell_stalled().await?;
            }
            Frame::ControlResult(ControlResult {
                request_id,
                accepted,
                message,
            }) => {
                let refused = || text!("The session's computer refused the request.");
                let result = accepted.then_some(Value::Null);
                self.answers.done(
                    request_id,
                    result.ok_or_else(|| Error::Text(message.unwrap_or_else(refused))),
                );
            }
            Frame::ControlValue { request_id, value } => self.answers.value(request_id, value)?,
            Frame::CanvasPart {
                request_id,
                more,
                part,
            } => self.answers.part(request_id, more, &part)?,
            Frame::PipeData { pipe, more, part } => self.pipe_part(pipe, more, part).await?,
            Frame::PipeClose { pipe } => {
                self.pipes.remove(&pipe);
            }
            Frame::MediaOffer { pipe, flow } => {
                if let Some(open) = self.pipes.get_mut(&pipe) {
                    // The host can offer a flow before the viewer announces its lane.
                    open.video = Video::Offered(flow);
                    if let Some(media) = self.link.borrow().as_ref() {
                        open.relink(Some(media));
                    }
                }
            }
            frame @ Frame::PathAnswer { .. } => self.finder.heard(frame),
            Frame::FileArrival(arrival) => self.file_arrival(arrival).await?,
            _ => return Err(invalid("Unsupported terminal host frame.")),
        }
        Ok(())
    }

    async fn offer(
        &mut self,
        file: crate::terminal::SentFile,
        to: FileUse,
        reply: oneshot::Sender<Result<Option<String>>>,
    ) -> Result<()> {
        if !self.started {
            drop(reply.send(Err(Error::Text(text!(
                "Wait for the terminal snapshot before sending a file."
            )))));
            return Ok(());
        }
        if self.upload.is_some() {
            drop(reply.send(Err(Error::Busy)));
            return Ok(());
        }
        let id = Uuid::now_v7();
        self.channel
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256: file.sha256(),
                name: file.name.clone(),
                to,
            }))
            .await?;
        self.upload = Some(Upload::new(id, file, reply, Instant::now()));
        Ok(())
    }

    async fn send_part(&mut self) -> Result<()> {
        let Some(upload) = self.upload.as_mut() else {
            return Ok(());
        };
        let frame = upload.part(Instant::now())?;
        self.channel.send(&frame).await.map(|_| ())
    }

    async fn file_arrival(&mut self, arrival: FileArrival) -> Result<()> {
        let Some(mut upload) = self.upload.take_if(|upload| upload.id == arrival.id) else {
            return Ok(());
        };
        if arrival.step != FileStep::Receiving {
            upload.ends(arrival);
            return Ok(());
        }
        let progress = upload.goes_on(arrival.received, arrival.at, Instant::now())?;
        self.upload = Some(upload);
        if let Some((sent, total)) = progress {
            self.update(RemoteUpdate::File { sent, total }).await?;
        }
        Ok(())
    }

    async fn tell_stalled(&mut self) -> Result<()> {
        let waits = self.typing.is_unconfirmed() || !self.answers.is_empty();
        let stalled = waits && *self.late.borrow();
        if stalled == self.stalled {
            return Ok(());
        }
        self.stalled = stalled;
        self.update(RemoteUpdate::Stalled(stalled)).await
    }

    async fn tell_path(&mut self) -> Result<()> {
        let path = *self.path.borrow();
        if path == self.told_path {
            return Ok(());
        }
        self.told_path = path;
        self.update(RemoteUpdate::Direct(path == Path::Direct))
            .await
    }

    async fn update(&mut self, update: RemoteUpdate) -> Result<()> {
        self.updates.send(update).await.map_err(|_| Error::Closed)
    }
}

#[cfg(test)]
mod tests;

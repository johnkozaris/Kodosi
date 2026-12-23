//! What a view of a session of this computer gets, and what it asks.

use std::collections::VecDeque;

use futures_util::stream::{FuturesOrdered, FuturesUnordered};
use tokio::sync::watch;

use super::{
    channel::{Channel, Transport},
    media,
    pacer::Pacer,
    peers::Media,
    route::Finder,
    wire::{ControlResult, End, FileArrival, FileOffer, FileStep, FileUse, Frame},
    *,
};
use crate::{
    canvas::PIPE_QUEUE,
    network::{CheckpointCut, HostFile},
    terminal::{SessionView, TerminalMetadata},
    text::Text,
};

mod admission;
mod files;
mod pipes;

pub(super) use admission::stay_reachable;
use files::{FileAnswer, Receiving};

const HEARTBEAT: Duration = Duration::from_secs(15);
const LATE_HEARTBEATS: u32 = 2;
const SEND_BURST: usize = 4;
const KEYFRAME_SPACING: Duration = Duration::from_millis(500);
const EXACT_AFTER_QUIET: Duration = Duration::from_secs(1);
const UNCONFIRMED_INPUT: u64 = 256 * 1024;

type Reply = oneshot::Receiver<std::result::Result<Value, Text>>;
type Inputs = FuturesOrdered<std::pin::Pin<Box<dyn Future<Output = (u64, bool)> + Send>>>;
type Controls = FuturesUnordered<std::pin::Pin<Box<dyn Future<Output = ControlReply> + Send>>>;

enum ControlReply {
    Result(ControlResult),
    Value(Uuid, Value),
    Read(Uuid, Bytes),
}

struct Controller {
    connection: Uuid,
    authorization: CancellationToken,
}

enum Waiting {
    Output {
        sequence: u64,
        bytes: Bytes,
    },
    Resize {
        rows: u16,
        cols: u16,
        cell: crate::terminal::CellPixels,
        at_sequence: u64,
    },
}

#[derive(PartialEq, Eq)]
enum Exact {
    Held,
    Owed,
    Due,
}

enum Captured {
    Cut(CheckpointCut),
    Again,
    Ended(End),
}

struct Stream<'a, T> {
    channel: Channel<T>,
    output: PublicationOutput,
    requests: &'a mpsc::Sender<HostRequest>,
    controller: Controller,
    finder: Finder,
    pacer: Pacer,
    parts: VecDeque<Bytes>,
    waiting: VecDeque<Waiting>,
    waiting_bytes: usize,
    terminal_run: usize,
    terminal: bool,
    live: bool,
    exact: Exact,
    next_sequence: u64,
    output_at: tokio::time::Instant,
    heard: tokio::time::Instant,
    keyframe_bytes: usize,
    keyframe_at: Option<tokio::time::Instant>,
    metadata: Option<TerminalMetadata>,
    shown: SessionView,
    heartbeat: u32,
    input_offset: u64,
    input_confirmed: u64,
    typed_at: Option<tokio::time::Instant>,
    inputs: Inputs,
    controls: Controls,
    pipes: pipes::Pipes,
    link: watch::Receiver<Option<Media>>,
    file: Option<Receiving>,
    file_answer: Option<FileAnswer>,
    file_arrival: Option<FileArrival>,
}

enum Skip {
    Reached,
    Lost,
    Ended(End),
}

impl<'a, T: Transport> Stream<'a, T> {
    fn new(
        channel: Channel<T>,
        output: PublicationOutput,
        requests: &'a mpsc::Sender<HostRequest>,
        controller: Controller,
        finder: Finder,
        link: watch::Receiver<Option<Media>>,
        terminal: bool,
    ) -> Self {
        Self {
            channel,
            output,
            requests,
            controller,
            finder,
            pacer: Pacer::default(),
            parts: VecDeque::new(),
            waiting: VecDeque::new(),
            waiting_bytes: 0,
            terminal_run: 0,
            terminal,
            live: !terminal,
            exact: if terminal { Exact::Owed } else { Exact::Held },
            next_sequence: 0,
            output_at: tokio::time::Instant::now(),
            heard: tokio::time::Instant::now(),
            keyframe_bytes: 0,
            keyframe_at: None,
            metadata: None,
            shown: SessionView::default(),
            heartbeat: 0,
            input_offset: 0,
            input_confirmed: 0,
            typed_at: None,
            inputs: Inputs::new(),
            controls: Controls::new(),
            pipes: pipes::Pipes::default(),
            link,
            file: None,
            file_answer: None,
            file_arrival: None,
        }
    }

    async fn send(&mut self, frame: &Frame) -> Result<usize> {
        let size = self.channel.queue(frame.encode()?)?;
        if frame.carries_output() {
            self.pacer.sent(size as u64, tokio::time::Instant::now());
        }
        if matches!(frame, Frame::Keyframe { .. }) {
            self.pacer.bulk();
        }
        while let Some(incoming) = self.channel.flush_or_receive().await? {
            self.received(incoming).await?;
        }
        Ok(size)
    }

    async fn serve(&mut self) -> Result<()> {
        let mut heartbeat = tokio::time::interval(HEARTBEAT);
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut metadata = tokio::time::interval(Duration::from_secs(1));
        metadata.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let mut remaining = SEND_BURST;
            if let Some(end) = self.send_ready(&mut remaining).await? {
                self.channel.send(&Frame::End(end)).await?;
                return Ok(());
            }
            let switching = self
                .metadata
                .as_ref()
                .is_some_and(|next| next.view() != self.shown);
            let snapshot = self.snapshot_at().filter(|_| self.pacer.in_transit() == 0);
            tokio::select! {
                biased;
                () = self.controller.authorization.cancelled() => return Ok(()),
                Ok(()) = self.link.changed() => self.pipes.relink(self.link.borrow_and_update().as_ref()),
                Some((offset, accepted)) = self.inputs.next(), if !self.inputs.is_empty() => {
                    if !accepted {
                        return Err(Error::Text(text!("The terminal did not accept input from this connection.")));
                    }
                    self.input_confirmed = offset;
                    self.send(&Frame::InputAck { offset }).await?;
                }
                Some(answer) = self.controls.next(), if !self.controls.is_empty() => {
                    match answer {
                        ControlReply::Result(result) => {
                            self.send(&Frame::ControlResult(result)).await?;
                        }
                        ControlReply::Value(request_id, value) => {
                            self.send(&Frame::ControlValue { request_id, value }).await?;
                        }
                        ControlReply::Read(id, data) => self.pipes.answers.push_back((id, data)),
                    }
                }
                Some(frame) = self.finder.next() => {
                    self.send(&frame).await?;
                }
                () = std::future::ready(()), if self.file_arrival.is_some() => {
                    if let Some(arrival) = self.file_arrival.take() {
                        self.send(&Frame::FileArrival(arrival)).await?;
                    }
                }
                answer = async { match self.file_answer.as_mut() { Some(answer) => answer.await, None => std::future::pending().await } }, if self.file_answer.is_some() => {
                    self.file_answer = None;
                    self.file_answered(answer).await?;
                }
                _ = heartbeat.tick() => {
                    if self.heard.elapsed() >= CHANNEL_SILENCE {
                        return Err(invalid("The viewer did not answer."));
                    }
                    self.heartbeat = self.heartbeat.wrapping_add(1);
                    self.send(&Frame::Heartbeat { number: self.heartbeat, next_sequence: self.next_sequence }).await?;
                }
                () = async {
                    if !switching {
                        metadata.tick().await;
                    }
                }, if self.metadata.is_some() && self.live => {
                    if let Some(current) = self.metadata.take() {
                        self.shown = current.view();
                        self.send(&Frame::Metadata(current)).await?;
                        if switching {
                            metadata.reset();
                        }
                    }
                }
                frame = self.channel.receive() => match frame? {
                    Some((frame, _)) => self.received(frame).await?,
                    None => return Err(Error::Closed),
                },
                () = std::future::ready(()), if remaining == 0 => continue,
                mut published = self.output.recv() => {
                    for count in 1..=wire::RAW_BATCH_LIMIT {
                        if let Some(end) = self.published(published) {
                            self.drain().await?;
                            self.channel.send(&Frame::End(end)).await?;
                            return Ok(());
                        }
                        if count == wire::RAW_BATCH_LIMIT {
                            break;
                        }
                        published = match self.output.try_recv() {
                            Ok(frame) => Ok(frame),
                            Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                                Err(broadcast::error::RecvError::Lagged(missed))
                            }
                            Err(broadcast::error::TryRecvError::Closed) => {
                                Err(broadcast::error::RecvError::Closed)
                            }
                            Err(broadcast::error::TryRecvError::Empty) => break,
                        };
                    }
                }
                () = self.pipes.read(), if self.pipes.listening() => {}
                () = async { tokio::time::sleep_until(snapshot.unwrap_or_else(tokio::time::Instant::now)).await }, if snapshot.is_some() => {}
            }
        }
    }

    fn snapshot_at(&self) -> Option<tokio::time::Instant> {
        if !self.parts.is_empty() {
            return None;
        }
        let next = self.keyframe_at.map(|at| at + KEYFRAME_SPACING);
        if !self.live {
            return Some(next.unwrap_or_else(tokio::time::Instant::now));
        }
        if self.exact != Exact::Owed || !self.waiting.is_empty() || !self.output.is_empty() {
            return None;
        }
        let quiet = self.output_at + EXACT_AFTER_QUIET;
        Some(next.map_or(quiet, |next| quiet.max(next)))
    }

    async fn send_ready(&mut self, remaining: &mut usize) -> Result<Option<End>> {
        while *remaining > 0 && !self.link.has_changed().unwrap_or(false) {
            if self
                .snapshot_at()
                .is_some_and(|at| at <= tokio::time::Instant::now())
            {
                if self.pacer.in_transit() != 0 {
                    self.pacer.blocked();
                    break;
                }
                self.pacer.idle();
                if self.live {
                    self.live = false;
                    self.exact = Exact::Due;
                }
                if let Some(end) = self.capture().await? {
                    return Ok(Some(end));
                }
                if !self.live {
                    break;
                }
                continue;
            }

            let terminal = !self.parts.is_empty() || (self.live && !self.waiting.is_empty());
            let canvas_turn = self.terminal_run >= SEND_BURST - 1;
            if !terminal && self.live && !canvas_turn && !self.output.is_empty() {
                break;
            }
            let canvas =
                self.parts.is_empty() && (!terminal || canvas_turn) && self.pipes.pending();
            if !terminal && !canvas {
                if self.live && self.output.is_empty() {
                    self.pacer.idle();
                }
                break;
            }
            if !self.pacer.project() {
                break;
            }
            let typing = self
                .typed_at
                .is_some_and(|at| at.elapsed() < crate::terminal::TYPING);
            let frame = if canvas
                && self
                    .pacer
                    .canvas_ready(typing, !self.pipes.answers.is_empty())
            {
                self.terminal_run = 0;
                self.pipes.take()
            } else if terminal {
                self.terminal_run = self.terminal_run.saturating_add(1);
                self.next_frame()
            } else {
                break;
            };
            let Some(frame) = frame else { break };
            self.send(&frame).await?;
            *remaining -= 1;
        }
        Ok(None)
    }

    fn next_frame(&mut self) -> Option<Frame> {
        if let Some(part) = self.parts.pop_front() {
            return Some(Frame::Keyframe {
                next_sequence: self.next_sequence,
                more: !self.parts.is_empty(),
                part,
            });
        }
        if !self.live {
            return None;
        }
        Some(match self.waiting.pop_front()? {
            Waiting::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => Frame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            },
            Waiting::Output { sequence, bytes } => {
                let limit = wire::OUTPUT_FRAME.min(self.window());
                let mut size = bytes.len();
                self.waiting_bytes -= bytes.len();
                let mut chunks = vec![bytes];
                while chunks.len() < wire::RAW_BATCH_LIMIT
                    && let Some(Waiting::Output { bytes, .. }) = self.waiting.front()
                    && size + bytes.len() <= limit
                    && let Some(Waiting::Output { bytes, .. }) = self.waiting.pop_front()
                {
                    size += bytes.len();
                    self.waiting_bytes -= bytes.len();
                    chunks.push(bytes);
                }
                self.next_sequence = sequence + chunks.len() as u64;
                Frame::Output {
                    first_sequence: sequence,
                    chunks,
                }
            }
        })
    }

    async fn cut(&mut self, full: bool) -> Result<Captured> {
        self.keyframe_at = Some(tokio::time::Instant::now());
        let marker = Uuid::now_v7();
        let (reply, response) = oneshot::channel();
        let request = HostRequest::Bootstrap {
            request_id: marker,
            history: full,
            image_data_bytes: self.pacer.image_data_bytes(),
            reply,
        };
        if self.requests.try_send(request).is_err() {
            return Ok(Captured::Again);
        }
        let response = tokio::time::timeout(Duration::from_secs(5), response);
        tokio::pin!(response);
        let cut = loop {
            tokio::select! {
                biased;
                result = &mut response => match result {
                    Ok(Ok(Ok(cut))) => break cut,
                    Ok(Ok(Err(reason))) => {
                        tracing::warn!(%reason, "a terminal snapshot for a viewer failed; it will be tried again");
                        return Ok(Captured::Again);
                    }
                    _ => return Ok(Captured::Again),
                },
                incoming = self.channel.receive() => {
                    let (frame, _) = incoming?.ok_or(Error::Closed)?;
                    self.received(frame).await?;
                }
            }
        };
        Ok(match self.skip(marker) {
            Skip::Reached => Captured::Cut(cut),
            Skip::Lost => Captured::Again,
            Skip::Ended(end) => Captured::Ended(end),
        })
    }

    async fn capture(&mut self) -> Result<Option<End>> {
        let full = self.exact == Exact::Due
            || (self.keyframe_bytes > 0 && self.keyframe_bytes <= self.window() / 2);
        let cut = match self.cut(full).await? {
            Captured::Cut(cut) => cut,
            Captured::Again => return Ok(None),
            Captured::Ended(end) => return Ok(Some(end)),
        };
        self.parts = wire::snapshot_parts(&cut.checkpoint)?.into();
        if full {
            self.keyframe_bytes = self.parts.iter().map(Bytes::len).sum();
        }
        self.next_sequence = cut.next_sequence;
        self.waiting.clear();
        self.waiting_bytes = 0;
        self.metadata = None;
        self.shown = cut
            .checkpoint
            .metadata
            .as_deref()
            .map_or_default(TerminalMetadata::view);
        self.live = true;
        self.exact = if full { Exact::Held } else { Exact::Owed };
        Ok(None)
    }

    fn skip(&mut self, marker: Uuid) -> Skip {
        loop {
            match self.output.try_recv() {
                Ok(PublishedFrame::BootstrapBarrier { request_id }) if request_id == marker => {
                    return Skip::Reached;
                }
                Ok(PublishedFrame::Closed {
                    reason,
                    final_sequence,
                }) => {
                    return Skip::Ended(End {
                        final_sequence,
                        reason,
                    });
                }
                Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => return Skip::Lost,
            }
        }
    }

    fn window(&self) -> usize {
        usize::try_from(self.pacer.window()).unwrap_or(usize::MAX)
    }

    fn behind(&mut self) {
        if !self.terminal {
            return;
        }
        self.live = false;
        self.waiting.clear();
        self.waiting_bytes = 0;
    }

    fn published(
        &mut self,
        published: std::result::Result<PublishedFrame, broadcast::error::RecvError>,
    ) -> Option<End> {
        match published {
            Ok(PublishedFrame::Metadata(current)) => self.metadata = Some(current),
            Ok(PublishedFrame::BootstrapBarrier { .. }) => {}
            Ok(PublishedFrame::Raw { sequence, bytes }) => {
                if !self.admit(sequence) {
                    return None;
                }
                self.output_at = tokio::time::Instant::now();
                self.waiting_bytes += bytes.len();
                self.waiting.push_back(Waiting::Output { sequence, bytes });
            }
            Ok(PublishedFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            }) => {
                if self.admit(at_sequence) {
                    self.waiting.push_back(Waiting::Resize {
                        rows,
                        cols,
                        cell,
                        at_sequence,
                    });
                }
            }
            Ok(PublishedFrame::Closed {
                reason,
                final_sequence,
            }) => {
                return Some(End {
                    final_sequence,
                    reason,
                });
            }
            Err(broadcast::error::RecvError::Lagged(_)) => self.behind(),
            Err(broadcast::error::RecvError::Closed) => {
                return Some(End {
                    final_sequence: self.next_sequence,
                    reason: text!("The session closed."),
                });
            }
        }
        None
    }

    fn admit(&mut self, sequence: u64) -> bool {
        if !self.terminal || !self.live {
            return false;
        }
        let expected = match self.waiting.back() {
            Some(Waiting::Output { sequence, .. }) => sequence + 1,
            Some(Waiting::Resize { at_sequence, .. }) => *at_sequence,
            None => self.next_sequence,
        };
        if sequence < expected {
            return false;
        }
        // Resizes affect wrapping even without output. Preserve their order until
        // the queue fills, then restore the screen with a fresh snapshot.
        let queued = self.waiting_bytes + self.waiting.len() * size_of::<Waiting>();
        if sequence != expected || queued >= self.window() {
            self.behind();
            return false;
        }
        true
    }

    async fn drain(&mut self) -> Result<()> {
        while let Some(frame) = self.next_frame() {
            self.channel.send(&frame).await?;
        }
        Ok(())
    }

    async fn received(&mut self, frame: Frame) -> Result<()> {
        self.heard = tokio::time::Instant::now();
        match frame {
            Frame::Ack { received } => self
                .pacer
                .acknowledge(received, tokio::time::Instant::now())?,
            Frame::Refresh if !self.terminal => {
                return Err(invalid("This session has no terminal to send again."));
            }
            Frame::Refresh => {
                if self.exact == Exact::Held {
                    self.exact = Exact::Owed;
                }
                self.behind();
            }
            Frame::Input {
                offset,
                heartbeat,
                bytes,
            } => {
                if offset != self.input_offset
                    || self.input_offset - self.input_confirmed > UNCONFIRMED_INPUT
                {
                    return Err(invalid("Terminal input is out of order."));
                }
                if self.heartbeat.wrapping_sub(heartbeat) > LATE_HEARTBEATS {
                    return Err(Error::Text(text!(
                        "Your typing arrived too late, and the session's computer did not use it."
                    )));
                }
                self.input_offset += bytes.len() as u64;
                self.typed_at = Some(tokio::time::Instant::now());
                let end = self.input_offset;
                let response = self
                    .submit(TerminalControl::Input {
                        bytes: bytes.into(),
                    })
                    .await?;
                self.inputs.push_back(Box::pin(async move {
                    (end, matches!(response.await, Ok(Ok(_))))
                }));
            }
            Frame::Control {
                request_id,
                control,
            } => {
                if self.controls.len() + self.pipes.answers.len() >= 64 {
                    return Err(Error::Busy);
                }
                let answers = matches!(
                    control,
                    TerminalControl::Canvas { .. } | TerminalControl::Paste { .. }
                );
                let read = matches!(
                    control,
                    TerminalControl::Canvas {
                        request: crate::canvas::CanvasRequest::Read { .. }
                    }
                );
                let response = self.submit(control).await?;
                let authorization = self.controller.authorization.clone();
                self.controls.push(Box::pin(async move {
                    let confirmed = authorization
                        .run_until_cancelled(tokio::time::timeout(CONTROL_TIMEOUT, response))
                        .await;
                    let result = match confirmed {
                        None => Err(text!("This connection to the session is no longer authorized.")),
                        Some(Ok(Ok(result))) => result,
                        Some(_) => Err(text!(
                            "The session did not confirm the operation, and Kodosi did not send it again."
                        )),
                    };
                    let message = match result {
                        Ok(value) if read => match wire::pack_canvas_read(&value) {
                            Ok(body) => return ControlReply::Read(request_id, body),
                            Err(_) => Some(text!("The answer does not fit one message.")),
                        },
                        Ok(value) if answers && wire::answer_fits(&value) => return ControlReply::Value(request_id, value),
                        Ok(_) if answers => Some(text!("The answer does not fit one message.")),
                        result => result.err(),
                    };
                    ControlReply::Result(ControlResult {
                        request_id,
                        accepted: message.is_none(),
                        message,
                    })
                }));
            }
            Frame::PipeOpen { pipe, key, name } => {
                let media = self.link.borrow();
                self.pipes.open(
                    pipe,
                    key,
                    name,
                    self.controller.connection,
                    self.requests,
                    media.as_ref().filter(|_| !media.has_changed()),
                );
            }
            Frame::PipeData { pipe, more, part } => self.pipes.accept(pipe, more, part)?,
            Frame::PipeClose { pipe } => self.pipes.close(pipe),
            frame @ Frame::PathOffer { .. } => self.finder.heard(frame),
            Frame::File(offer) => self.offered(offer).await?,
            Frame::FilePart { id, offset, bytes } => self.part(id, offset, &bytes).await?,
            _ => return Err(invalid("Unsupported terminal viewer frame.")),
        }
        Ok(())
    }

    async fn submit(&mut self, control: TerminalControl) -> Result<Reply> {
        ask(self.requests, |reply| HostRequest::Control {
            connection_id: self.controller.connection,
            control,
            authorization: self.controller.authorization.clone(),
            reply,
        })
        .await
    }
}

/// Hands the session a request, which it has to take soon.
async fn ask<T>(
    requests: &mpsc::Sender<HostRequest>,
    request: impl FnOnce(oneshot::Sender<T>) -> HostRequest,
) -> Result<oneshot::Receiver<T>> {
    let (reply, answer) = oneshot::channel();
    tokio::time::timeout(Duration::from_secs(5), requests.send(request(reply)))
        .await
        .map_err(|_| Error::Busy)?
        .map_err(|_| Error::Closed)?;
    Ok(answer)
}

#[cfg(test)]
mod tests;

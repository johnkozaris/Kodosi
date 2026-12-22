use std::time::{Duration, Instant};

use bytes::Bytes;
use stream::{Ask, Encoded, EncoderCommand, FrameKind, viewer::Frame};

use super::{Live, Seat, Watching};
use crate::link::{EncodedFrame, ToEngine};

pub(super) const RETRY_CAPTURE: Duration = Duration::from_secs(1);

/// A tab in front, and how often another one was in between.
pub(super) type Front = (i64, Option<u32>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Coming,
    Shows(u32),
    Missing,
}

impl Live {
    pub(super) fn raise_pace(&mut self, now: Instant) {
        if let Some(pace) = self.pacer.acted(now) {
            self.engine
                .command(self.encoder(EncoderCommand::Pace(pace)));
        }
    }

    pub(super) fn stop_video(&mut self) {
        self.flow.stopped();
        for seat in self.seats.values_mut() {
            seat.mailbox.pictures.retire();
            seat.still_since = None;
        }
    }

    pub(super) fn start_video(&mut self, now: Instant) {
        if self.capturing.is_some()
            && let Some(ask) = self.flow.start(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask_if_needed(&mut self, now: Instant) {
        if self.capturing.is_some()
            && let Some(ask) = self.flow.ask(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask(&mut self, ask: Ask) {
        let command = self.flow.repair(ask);
        self.engine.command(self.encoder(command));
    }

    pub(super) fn frame(&mut self, frame: EncodedFrame) {
        if self.capturing.is_none() {
            return;
        }
        if let Some(ask) = self.flow.broadcast(frame.picture, Instant::now()) {
            self.ask(ask);
        }
    }

    pub(super) fn still(&mut self, picture: Encoded) {
        if self.layering.is_none() {
            return;
        }
        let now = Instant::now();
        let message = Frame {
            id: self.flow.latest(),
            codec: picture.codec,
            kind: FrameKind::Key,
            region: picture.region,
            detail: None,
            data: picture.data,
        }
        .encode();
        for seat in self
            .seats
            .values_mut()
            .filter(|seat| seat.hosts_layer() && seat.still_since.is_none())
        {
            if seat.mailbox.pictures.push(message.clone()) {
                seat.still_since = Some(now);
            }
        }
    }

    pub(super) fn encoder(&self, command: EncoderCommand) -> ToEngine {
        ToEngine::Encoder {
            window: self.id,
            command,
        }
    }

    pub(super) fn send_bitrate(&mut self) {
        if self.capturing.is_some() {
            self.engine
                .command(self.encoder(EncoderCommand::Bitrate(self.flow.bitrate())));
        }
    }

    pub(super) fn listen(
        &mut self,
        viewer: &str,
        selection: u32,
        stream: Option<u32>,
        now: Instant,
    ) {
        if self.state.selection == Some(selection)
            && let Some(seat) = self.seats.get_mut(viewer)
            && seat.watching.is_some()
            && seat.listener.map(|(id, _)| id) != stream
        {
            seat.mailbox.silence();
            seat.listener = stream.map(|id| (id, now));
            self.update_sound();
        }
    }

    fn update_sound(&mut self) {
        let Some(selection) = self.state.selection else {
            return;
        };
        let listened = self.seats.values().any(|seat| seat.listener.is_some());
        if listened == self.sound.is_some() {
            return;
        }
        self.sound = listened.then(|| {
            self.next_sound = self.next_sound.wrapping_add(1);
            self.next_sound
        });
        self.engine.command(ToEngine::Listen {
            window: self.id,
            selection,
            stream: self.sound,
        });
    }

    pub(super) fn update_capture(&mut self) {
        self.update_sound();
        let format = stream::choose(self.engine.encodable(), self.flow.viewings());
        let window = self.id;
        let front = self.active.map(|tab| (tab, self.state.selection));
        let video = front.filter(|_| !self.flow.is_empty());
        if video != self.capturing {
            self.engine.command(match video {
                Some((tab, _)) => ToEngine::Capture {
                    window,
                    tab,
                    settings: stream::Settings {
                        format,
                        bitrate: self.flow.bitrate(),
                        pace: self.pacer.pace(),
                    },
                },
                None => ToEngine::Stop { window },
            });
            self.capturing = video;
            self.format = format;
            if video.is_some() {
                self.flow.keyframe_asked(Instant::now());
            } else {
                self.stop_video();
            }
        } else if video.is_some() && format != self.format {
            self.engine
                .command(self.encoder(EncoderCommand::Format(format)));
            self.format = format;
            self.flow.keyframe_asked(Instant::now());
        }
        let layer = front.filter(|_| self.seats.values().any(Seat::hosts_layer));
        if layer != self.layering {
            self.layering = layer;
            let tab = layer.map(|(tab, _)| tab);
            self.engine.command(ToEngine::Layer { window, tab });
            if layer.is_none() && !cfg!(target_os = "macos") && self.layer != Layer::Missing {
                self.layer = Layer::Coming;
            }
        }
    }

    pub(super) fn show_layer(&mut self, context: u32, revision: u32) {
        if self.layer == Layer::Missing || (!cfg!(target_os = "macos") && self.layering.is_none()) {
            return;
        }
        if !cfg!(target_os = "macos") && revision <= self.layer_revision {
            if revision == self.layer_revision && self.layer == Layer::Shows(context) {
                for seat in self.seats.values().filter(|seat| seat.hosts_layer()) {
                    let pictures = &seat.mailbox.pictures;
                    if pictures.queued() == 0 {
                        pictures.push(Bytes::from_static(b"\0{\"paint\":true}"));
                    }
                }
            }
            return;
        }
        self.layer_revision = revision;
        self.layer = Layer::Shows(context);
        self.publish();
    }

    pub(super) fn take_video(&mut self) {
        let now = Instant::now();
        self.layer = Layer::Missing;
        let mut moved = false;
        for (viewer, seat) in &mut self.seats {
            if seat.hosts_layer() {
                seat.watching = Some(Watching::Video);
                seat.still_since = None;
                let (pictures, local) = (&seat.mailbox.pictures, seat.viewer.local);
                self.flow
                    .watch(viewer, seat.viewing(), pictures, local, now);
                moved = true;
            }
        }
        self.update_capture();
        if moved {
            self.start_video(now);
            self.publish();
        }
    }
}

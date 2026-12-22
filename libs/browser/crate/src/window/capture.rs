use std::time::{Duration, Instant};

use bytes::Bytes;
use stream::{Ask, Encoded, EncoderCommand, FrameKind, viewer::Frame};

use super::{Live, Seat, Watching};
use crate::link::{EncodedFrame, ToEngine};

pub(super) const RETRY_CAPTURE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Feed {
    Off,
    Current,
    Retired,
}

impl Feed {
    fn for_tab(tab: Option<i64>) -> Self {
        if tab.is_some() {
            Self::Current
        } else {
            Self::Off
        }
    }

    pub(super) fn retire(&mut self) {
        if *self == Self::Current {
            *self = Self::Retired;
        }
    }
}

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
        if self.capturing == Feed::Current
            && let Some(ask) = self.flow.start(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask_if_needed(&mut self, now: Instant) {
        if self.capturing == Feed::Current
            && let Some(ask) = self.flow.ask(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask(&mut self, ask: Ask) {
        let Some(slot) = self.engine.command_slot() else {
            self.flow.unsent(ask);
            return;
        };
        let command = self.flow.repair(ask);
        slot.send(self.encoder(command));
    }

    pub(super) fn frame(&mut self, frame: EncodedFrame) {
        if self.capturing != Feed::Current {
            return;
        }
        if let Some(ask) = self.flow.broadcast(frame.picture, Instant::now()) {
            self.ask(ask);
        }
    }

    pub(super) fn still(&mut self, picture: Encoded) {
        if self.layering != Feed::Current {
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
        self.retry_bitrate = self.capturing == Feed::Current
            && !self
                .engine
                .try_command(self.encoder(EncoderCommand::Bitrate(self.flow.bitrate())));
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
        if self.seats.values().any(|seat| seat.listener.is_some()) {
            if self.sound.is_none() {
                self.next_sound = self.next_sound.wrapping_add(1);
                self.sound = Some(self.next_sound);
            }
        } else {
            self.sound = None;
        }
        if self.sound != self.sent_sound
            && self.configure(ToEngine::Listen {
                window: self.id,
                selection,
                stream: self.sound,
            })
        {
            self.sent_sound = self.sound;
        }
    }

    pub(super) fn update_capture(&mut self) {
        self.update_sound();
        let format = stream::choose(self.engine.encodable(), self.flow.viewings());
        let window = self.id;
        let video = self.active.filter(|_| !self.flow.is_empty());
        if Feed::for_tab(video) != self.capturing {
            let command = match video {
                Some(tab) => ToEngine::Capture {
                    window,
                    tab,
                    settings: stream::Settings {
                        format,
                        bitrate: self.flow.bitrate(),
                        pace: self.pacer.pace(),
                    },
                },
                None => ToEngine::Stop { window },
            };
            if !self.configure(command) {
                return;
            }
            self.capturing = Feed::for_tab(video);
            self.retry_bitrate = false;
            self.format = format;
            if video.is_some() {
                self.flow.keyframe_asked(Instant::now());
            } else {
                self.stop_video();
            }
        } else if video.is_some() && format != self.format {
            if !self.configure(self.encoder(EncoderCommand::Format(format))) {
                return;
            }
            self.format = format;
            self.flow.keyframe_asked(Instant::now());
        }
        let layer = self
            .active
            .filter(|_| self.seats.values().any(Seat::hosts_layer));
        if Feed::for_tab(layer) != self.layering
            && self.configure(ToEngine::Layer { window, tab: layer })
        {
            self.layering = Feed::for_tab(layer);
            if layer.is_none() && !cfg!(target_os = "macos") && self.layer != Layer::Missing {
                self.layer = Layer::Coming;
            }
        }
    }

    pub(super) fn configure(&mut self, command: ToEngine) -> bool {
        let sent = self.engine.try_command(command);
        self.retry_view |= !sent;
        sent
    }

    pub(super) fn show_layer(&mut self, context: u32, revision: u32) {
        if self.layer == Layer::Missing
            || (!cfg!(target_os = "macos") && self.layering != Feed::Current)
        {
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

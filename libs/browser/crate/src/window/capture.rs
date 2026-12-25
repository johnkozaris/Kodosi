use std::time::{Duration, Instant};

use bytes::Bytes;
use stream::{Encoded, FrameKind, viewer::Frame};

use super::{Live, Seat, Watching};
use crate::link::{EngineTab, ToEngine};

const RETRY_CAPTURE: Duration = Duration::from_secs(1);

/// A tab in front, and how often another one was in between.
type Front = (i64, Option<u32>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Coming,
    Shows(u32),
    Missing,
}

/// What the engine sends of the page in front: a video, or for people at this computer the layer itself.
pub(super) struct Capture {
    video: Option<Front>,
    /// The engine could not record then. It tries again after a while.
    failed_at: Option<Instant>,
    layered: Option<Front>,
    pub(super) layer: Layer,
    revision: u32,
}

impl Capture {
    pub(super) const fn new() -> Self {
        Self {
            video: None,
            failed_at: None,
            layered: None,
            layer: Layer::Coming,
            revision: 0,
        }
    }

    pub(super) fn takes_up_again(&mut self, now: Instant) -> bool {
        let over = |at: &mut Instant| now.duration_since(*at) >= RETRY_CAPTURE;
        self.failed_at.take_if(over).is_some()
    }

    /// The layer to show, and how often it changed.
    pub(super) fn shows(&self) -> Option<(u32, u32)> {
        match self.layer {
            Layer::Shows(context) => Some((context, self.revision)),
            Layer::Coming | Layer::Missing => None,
        }
    }
}

impl Live {
    /// The tab in front, whose page people see.
    pub(super) fn front(&self) -> Option<&EngineTab> {
        self.tabs.iter().find(|tab| tab.selection.is_some())
    }

    pub(super) fn stop_video(&mut self) {
        self.flow.stop();
        for seat in self.seats.values_mut() {
            seat.place.mailbox.pictures.retire();
            seat.still_since = None;
        }
    }

    pub(crate) fn capture_failed(&mut self) {
        self.stop_video();
        self.capture.video = None;
        self.capture.failed_at = Some(Instant::now());
    }

    pub(crate) fn frame(&mut self, picture: Encoded) {
        self.flow.frame(picture, Instant::now());
    }

    pub(crate) fn still(&mut self, picture: Encoded) {
        if self.capture.layered.is_none() {
            return;
        }
        let now = Instant::now();
        let picture = Encoded {
            kind: FrameKind::Key,
            detail: None,
            ..picture
        };
        let id = self.flow.latest();
        let message = Frame { id, picture }.encode();
        for seat in self
            .seats
            .values_mut()
            .filter(|seat| seat.hosts_layer() && seat.still_since.is_none())
        {
            if seat.place.mailbox.pictures.push(message.clone()) {
                seat.still_since = Some(now);
            }
        }
    }

    pub(super) fn update_capture(&mut self) {
        self.update_sound();
        let window = self.id;
        let front = self.front().map(|tab| (tab.id, tab.selection));
        let video = front.filter(|_| !self.flow.is_empty());
        if video != self.capture.video {
            self.capture.video = video;
            if let Some((tab, _)) = video {
                let control = self.control.as_ref().map(|control| control.viewer.as_str());
                let settings = self.flow.start(control, Instant::now());
                self.engine.command(ToEngine::Capture {
                    window,
                    tab,
                    settings,
                });
            } else {
                self.stop_video();
                self.engine.command(ToEngine::Stop { window });
            }
        }
        let layer = front.filter(|_| self.seats.values().any(Seat::hosts_layer));
        if layer != self.capture.layered {
            self.capture.layered = layer;
            let tab = layer.map(|(tab, _)| tab);
            self.engine.command(ToEngine::Layer { window, tab });
            let shown = &mut self.capture.layer;
            if layer.is_none() && !cfg!(target_os = "macos") && *shown != Layer::Missing {
                *shown = Layer::Coming;
            }
        }
    }

    pub(crate) fn show_layer(&mut self, context: u32, revision: u32) {
        let mac = cfg!(target_os = "macos");
        let capture = &mut self.capture;
        if capture.layer == Layer::Missing || (!mac && capture.layered.is_none()) {
            return;
        }
        if mac || revision > capture.revision {
            capture.revision = revision;
            capture.layer = Layer::Shows(context);
            self.publish();
        } else if capture.shows() == Some((context, revision)) {
            for seat in self.seats.values().filter(|seat| seat.hosts_layer()) {
                let pictures = &seat.place.mailbox.pictures;
                if pictures.queued() == 0 {
                    pictures.push(Bytes::from_static(b"\0{\"paint\":true}"));
                }
            }
        }
    }

    pub(crate) fn take_video(&mut self) {
        let now = Instant::now();
        self.capture.layer = Layer::Missing;
        let mut moved = false;
        for (viewer, seat) in &mut self.seats {
            if seat.hosts_layer() {
                seat.watching = Some(Watching::Video);
                seat.still_since = None;
                let (viewing, pictures) = (seat.viewing.clone(), &seat.place.mailbox.pictures);
                let local = seat.place.viewer.local;
                self.flow.watch(viewer, viewing, pictures, local, now);
                moved = true;
            }
        }
        self.update_capture();
        if moved {
            self.publish();
        }
    }
}

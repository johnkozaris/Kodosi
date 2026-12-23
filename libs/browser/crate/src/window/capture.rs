use std::time::{Duration, Instant};

use bytes::Bytes;
use stream::{Encoded, FrameKind, viewer::Frame};

use super::{Live, Seat, Watching};
use crate::link::{EngineTab, ToEngine};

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
        self.capturing = None;
        self.capture_failed_at = Some(Instant::now());
    }

    pub(crate) fn frame(&mut self, picture: Encoded) {
        self.flow.frame(picture, Instant::now());
    }

    pub(crate) fn still(&mut self, picture: Encoded) {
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
            if seat.place.mailbox.pictures.push(message.clone()) {
                seat.still_since = Some(now);
            }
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
            seat.place.mailbox.silence();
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
        let window = self.id;
        let front = self.front().map(|tab| (tab.id, tab.selection));
        let video = front.filter(|_| !self.flow.is_empty());
        if video != self.capturing {
            self.capturing = video;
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
        if layer != self.layering {
            self.layering = layer;
            let tab = layer.map(|(tab, _)| tab);
            self.engine.command(ToEngine::Layer { window, tab });
            if layer.is_none() && !cfg!(target_os = "macos") && self.layer != Layer::Missing {
                self.layer = Layer::Coming;
            }
        }
    }

    pub(crate) fn show_layer(&mut self, context: u32, revision: u32) {
        if self.layer == Layer::Missing || (!cfg!(target_os = "macos") && self.layering.is_none()) {
            return;
        }
        if !cfg!(target_os = "macos") && revision <= self.layer_revision {
            if revision == self.layer_revision && self.layer == Layer::Shows(context) {
                for seat in self.seats.values().filter(|seat| seat.hosts_layer()) {
                    let pictures = &seat.place.mailbox.pictures;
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

    pub(crate) fn take_video(&mut self) {
        let now = Instant::now();
        self.layer = Layer::Missing;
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

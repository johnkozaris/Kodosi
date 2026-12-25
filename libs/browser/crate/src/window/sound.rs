//! The sound of the page in front, for those who listen to it.

use std::time::Instant;

use super::Live;
use crate::link::ToEngine;

/// The stream that the engine sends while somebody listens.
#[derive(Default)]
pub(super) struct Sound {
    stream: Option<u32>,
    last: u32,
}

impl Live {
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

    pub(super) fn update_sound(&mut self) {
        let Some(selection) = self.state.selection else {
            return;
        };
        let listened = self.seats.values().any(|seat| seat.listener.is_some());
        if listened == self.sound.stream.is_some() {
            return;
        }
        self.sound.stream = listened.then(|| {
            self.sound.last = self.sound.last.wrapping_add(1);
            self.sound.last
        });
        self.engine.command(ToEngine::Listen {
            window: self.id,
            selection,
            stream: self.sound.stream,
        });
    }

    pub(crate) fn hear(&mut self, packet: &stream::sound::Packet, at: Instant) {
        if self.sound.stream == Some(packet.stream) {
            for seat in self.seats.values() {
                if let Some((stream, since)) = seat.listener
                    && at > since
                {
                    seat.place.mailbox.hear(packet.for_listener(stream), at);
                }
            }
        }
    }

    /// Nobody listens any more, because another page is in front.
    pub(super) fn silence(&mut self) {
        self.sound.stream = None;
        for seat in self.seats.values_mut() {
            seat.listener = None;
            seat.place.mailbox.silence();
        }
    }
}

//! The pictures of one encoder on their way to its viewers: who has which, what the next one may
//! build on, how much the network carries, and what the encoder has to do for that.

mod seat;
mod speed;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;

use crate::{
    Codec, Encoded, EncoderCommand, FrameKind, Pace, Settings, Viewing, codec,
    pictures::Pictures,
    precedes,
    viewer::{Frame, Receipt},
};
use seat::{Broken, Holds, Seat};
use speed::Speed;

/// A key frame is large, and everyone pays for it.
const KEY_EVERY: Duration = Duration::from_secs(1);
const LOST_KEY_RETRY: Duration = Duration::from_millis(250);
const ANCHOR_EVERY: Duration = Duration::from_millis(250);
/// So long a key frame can start another viewer.
const FRESH_FOR: Duration = Duration::from_millis(50);
const MOST_KEPT: usize = 2 * 1024 * 1024;
const UNCHANGED_EVERY: Duration = Duration::from_millis(250);
const STOOD_STILL: Duration = Duration::from_millis(500);
const ACTING: Duration = Duration::from_secs(2);
/// Who takes nothing for this long is gone.
pub const HOPELESS: Duration = Duration::from_secs(15);
const LOWEST_BITRATE: u32 = 250_000;
const HIGHEST_BITRATE: u32 = 40_000_000;

/// A picture that the encoder can build on, once every viewer that got it has it.
struct Mark {
    id: u32,
    mark: u64,
    waiting: HashSet<String>,
    taken: bool,
}

enum Key {
    /// The encoder has to make one.
    Wanted,
    /// The encoder was asked, and it is not here yet.
    Asked,
    Sent,
    /// It is the newest picture.
    Newest {
        id: u32,
        codec: Codec,
        bytes: usize,
        message: Bytes,
    },
}

/// What belongs to one run of the encoder.
struct Run {
    /// What the encoder was told.
    settings: Settings,
    key: Key,
    key_at: Instant,
    /// The encoder made pictures that later ones can build on.
    anchors: bool,
    marks: Vec<Mark>,
    held: Vec<u64>,
    repaired_at: Option<Instant>,
    /// When the picture counts as still, if nothing comes until then.
    still_at: Option<Instant>,
}

impl Run {
    fn drop_marks(&mut self, viewer: &str, broken: &Broken) {
        self.marks
            .retain(|mark| !(broken.has(mark.id) && mark.waiting.contains(viewer)));
        self.settle();
    }

    fn settle(&mut self) {
        let held = &mut self.held;
        self.marks.retain(|mark| {
            let settled = mark.waiting.is_empty();
            if settled && mark.taken {
                held.push(mark.mark);
            }
            !settled
        });
    }

    fn forget(&mut self, viewer: &str) {
        for mark in &mut self.marks {
            mark.waiting.remove(viewer);
        }
        self.settle();
    }
}

pub struct Flow {
    encodable: Vec<Codec>,
    seats: HashMap<String, Seat>,
    latest: u32,
    run: Option<Run>,
    acted_at: Option<Instant>,
    ticked_at: Option<Instant>,
}

impl Flow {
    pub fn new(encodable: Vec<Codec>) -> Self {
        Self {
            encodable,
            seats: HashMap::new(),
            latest: 0,
            run: None,
            acted_at: None,
            ticked_at: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }

    /// The number of the last picture that was sent.
    pub const fn latest(&self) -> u32 {
        self.latest
    }

    /// Gives the pictures to a viewer. One that already watches in the same way keeps its place,
    /// and the answer is no.
    pub fn watch(
        &mut self,
        viewer: &str,
        viewing: Viewing,
        pictures: &Arc<Pictures>,
        local: bool,
        now: Instant,
    ) -> bool {
        let known = self.seats.get(viewer);
        if known.is_some_and(|seat| seat.viewing == viewing) {
            return false;
        }
        pictures.retire();
        self.forget(viewer);
        let seat = Seat::new(viewing, Arc::clone(pictures), local, now);
        self.seats.insert(viewer.to_owned(), seat);
        true
    }

    pub fn leave(&mut self, viewer: &str) {
        if self.seats.remove(viewer).is_some() {
            self.forget(viewer);
        }
        if self.seats.is_empty() {
            self.stop();
        }
    }

    fn forget(&mut self, viewer: &str) {
        if let Some(run) = &mut self.run {
            run.forget(viewer);
        }
    }

    pub fn receipt(&mut self, viewer: &str, receipt: Receipt, now: Instant) {
        let Some(seat) = self.seats.get_mut(viewer) else {
            return;
        };
        if let Receipt::Rate { bitrate } = receipt {
            seat.named = (bitrate > 0).then(|| Self::encoder_bitrate(bitrate));
            if seat.named.is_none() {
                seat.speed = Speed::new(now);
            }
        }
        let Some(run) = &mut self.run else {
            return;
        };
        match receipt {
            Receipt::Ack { frame } => {
                if let Some(broken) = seat.took(frame, now) {
                    run.drop_marks(viewer, &broken);
                }
                for mark in &mut run.marks {
                    if precedes(mark.id, frame) && mark.waiting.remove(viewer) {
                        mark.taken = true;
                    }
                }
                run.settle();
            }
            Receipt::Lost { frame } => {
                if let Some(broken) = seat.lost(frame, now) {
                    run.drop_marks(viewer, &broken);
                }
            }
            Receipt::Detail { tile } => {
                // While pictures are on their way, one part of the exact picture at a time is enough.
                let still = seat.holds == Holds::Stream && seat.drained();
                let rate = seat.rate().unwrap_or(run.settings.bitrate);
                let rate = if still {
                    rate.min(run.settings.bitrate)
                } else {
                    0
                };
                seat.pictures.received(tile, rate);
            }
            Receipt::Keyframe => {
                seat.holds = Holds::Nothing;
                run.forget(viewer);
            }
            Receipt::Rate { .. } => {}
        }
    }

    pub fn encoder_bitrate(bitrate: u64) -> u32 {
        u32::try_from(bitrate)
            .unwrap_or(u32::MAX)
            .clamp(LOWEST_BITRATE, HIGHEST_BITRATE)
    }

    /// Someone uses what the pictures show, so they come faster for a while.
    pub fn acted(&mut self, now: Instant) {
        self.acted_at = Some(now);
    }

    /// What the encoder should work with. The network of the one who controls decides, or else
    /// the slowest.
    pub fn settings(&self, control: Option<&str>, now: Instant) -> Settings {
        let control = control.and_then(|viewer| self.seats.get(viewer));
        let bitrate = control
            .and_then(Seat::rate)
            .or_else(|| self.seats.values().filter_map(Seat::rate).min());
        let acting = self
            .acted_at
            .is_some_and(|at| now.saturating_duration_since(at) < ACTING);
        Settings {
            format: codec::choose(
                &self.encodable,
                self.seats.values().map(|seat| &seat.viewing),
            ),
            bitrate: bitrate.unwrap_or(HIGHEST_BITRATE),
            pace: if acting { Pace::Acting } else { Pace::Watching },
        }
    }

    /// The encoder starts with these settings, and with a key frame.
    pub fn start(&mut self, control: Option<&str>, now: Instant) -> Settings {
        let settings = self.settings(control, now);
        self.run = Some(Run {
            settings,
            key: Key::Asked,
            key_at: now,
            anchors: false,
            marks: Vec::new(),
            held: Vec::new(),
            repaired_at: None,
            still_at: None,
        });
        settings
    }

    /// The encoder ended. Nothing of what it made counts any more.
    pub fn stop(&mut self) {
        self.run = None;
        for seat in self.seats.values_mut() {
            seat.start_over();
        }
    }

    /// The newest picture is not what there is to see now.
    pub fn outdate(&mut self) {
        if let Some(run) = &mut self.run
            && matches!(run.key, Key::Newest { .. })
        {
            run.key = Key::Sent;
        }
    }

    /// Everyone needs to see what there is now, also if nothing changes.
    pub fn refresh(&mut self) {
        if let Some(run) = &mut self.run {
            run.key = Key::Wanted;
        }
    }

    /// Sends a picture of the encoder to those who can show it.
    pub fn frame(&mut self, picture: Encoded, now: Instant) {
        let Some(run) = &mut self.run else {
            return;
        };
        let codec = picture.codec;
        if let Some(tile) = picture.detail.as_ref().filter(|update| update.is_tile()) {
            for seat in self.seats.values() {
                if seat.holds == Holds::Stream {
                    seat.deliver(codec, tile.bytes().clone());
                }
            }
            return;
        }
        self.latest = self.latest.wrapping_add(1);
        let (id, bytes) = (self.latest, picture.payload_len());
        let (kind, mark) = (picture.kind, picture.mark);
        let message = Frame { id, picture }.encode();
        let mut taken = HashSet::new();
        for (viewer, seat) in &mut self.seats {
            if seat.takes(kind, now) && seat.deliver(codec, message.clone()) {
                seat.sent(id, kind, bytes, run.settings.bitrate, now);
                taken.insert(viewer.clone());
            } else {
                seat.skip(kind, now);
            }
        }
        run.still_at = (kind == FrameKind::Delta).then(|| now + UNCHANGED_EVERY);
        if kind == FrameKind::Key {
            run.marks.clear();
            run.held.clear();
            run.anchors = false;
            run.key_at = now;
            run.key = if taken.is_empty() || bytes > MOST_KEPT {
                Key::Sent
            } else {
                Key::Newest {
                    id,
                    codec,
                    bytes,
                    message,
                }
            };
        } else if matches!(run.key, Key::Newest { .. }) {
            run.key = Key::Sent;
        }
        if let Some(mark) = mark {
            run.anchors = true;
            let gap = self.seats.values().any(|seat| seat.holds == Holds::Gap);
            if !gap && !taken.is_empty() {
                run.marks.push(Mark {
                    id,
                    mark,
                    waiting: taken,
                    taken: false,
                });
            }
        }
    }

    /// What the encoder has to do now. The host asks after each of its steps.
    pub fn commands(&mut self, control: Option<&str>, now: Instant) -> Vec<EncoderCommand> {
        let wanted = self.settings(control, now);
        let Some(run) = &mut self.run else {
            return Vec::new();
        };
        let earlier = std::mem::replace(&mut run.settings, wanted);
        let mut commands = Vec::new();
        if wanted != earlier {
            commands.push(EncoderCommand::Settings(wanted));
        }
        if wanted.format != earlier.format {
            commands.push(EncoderCommand::Keyframe);
            (run.key, run.key_at) = (Key::Asked, now);
        }
        if !run.held.is_empty() {
            commands.push(EncoderCommand::Held(std::mem::take(&mut run.held)));
        }
        commands.extend(self.repair(control, now));
        commands
    }

    /// The picture that puts viewers in step who are not, once it is time for it.
    fn repair(&mut self, control: Option<&str>, now: Instant) -> Option<EncoderCommand> {
        let run = self.run.as_mut()?;
        if now.saturating_duration_since(run.key_at) >= FRESH_FOR
            && matches!(run.key, Key::Newest { .. })
        {
            run.key = Key::Sent;
        }
        let mut joining = false;
        for (viewer, seat) in &mut self.seats {
            if seat.holds != Holds::Joining {
                continue;
            }
            if let Key::Newest {
                id,
                codec,
                bytes,
                message,
            } = &run.key
                && seat.deliver(*codec, message.clone())
            {
                seat.sent(*id, FrameKind::Key, *bytes, run.settings.bitrate, now);
                if let Some(mark) = run.marks.last_mut().filter(|mark| mark.id == *id) {
                    mark.waiting.insert(viewer.clone());
                }
            } else {
                joining = true;
            }
        }
        let run = self.run.as_ref()?;
        let still = run.still_at.is_some_and(|at| now >= at);
        let costs_others = !still && (self.seats.values()).any(|seat| seat.holds == Holds::Stream);
        let may = |viewer: &str, after: Option<Instant>| {
            !costs_others || control == Some(viewer) || after.is_none_or(|after| now >= after)
        };
        let needs_key = |(viewer, seat): (&String, &Seat)| {
            let needs = match seat.holds {
                Holds::Joining | Holds::Nothing | Holds::LostKey => true,
                Holds::Gap => !run.anchors,
                Holds::Stream => seat.drained() && seat.pictures.needs_detail(now),
            };
            needs && seat.keeps_up(now) && may(viewer, seat.key_after)
        };
        let needs_anchor = |(viewer, seat): (&String, &Seat)| {
            seat.holds == Holds::Gap
                && seat.can_repair()
                && seat.keeps_up(now)
                && may(viewer, seat.anchor_after)
        };
        let key = match run.key {
            Key::Wanted => true,
            Key::Asked if now.saturating_duration_since(run.key_at) < KEY_EVERY => false,
            _ => joining || self.key_due(run, now) && self.seats.iter().any(needs_key),
        };
        let anchor = !key
            && run.anchors
            && run
                .repaired_at
                .is_none_or(|at| now.saturating_duration_since(at) >= ANCHOR_EVERY)
            && self.seats.iter().any(needs_anchor);
        let run = self.run.as_mut()?;
        if key {
            (run.key, run.key_at, run.still_at) = (Key::Asked, now, None);
            return Some(EncoderCommand::Keyframe);
        }
        if anchor {
            run.repaired_at = Some(now);
            return Some(EncoderCommand::Recover);
        }
        None
    }

    /// One key frame that the network lost is worth another try soon, if that holds nobody up.
    fn key_due(&self, run: &Run, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(run.key_at);
        if elapsed >= KEY_EVERY {
            return true;
        }
        let (lost, others): (Vec<_>, Vec<_>) = self
            .seats
            .values()
            .partition(|seat| seat.holds == Holds::LostKey);
        elapsed >= LOST_KEY_RETRY
            && matches!(lost[..], [seat] if seat.named.is_some() && !seat.falls_often())
            && others
                .iter()
                .all(|seat| seat.holds == Holds::Stream && seat.can_repair() && seat.keeps_up(now))
    }

    /// Says to those who wait that nothing changed. The answer names those who are gone.
    pub fn tick(&mut self, now: Instant) -> Vec<String> {
        let gone: Vec<String> = self
            .seats
            .iter()
            .filter(|(_, seat)| seat.gone(now))
            .map(|(viewer, _)| viewer.clone())
            .collect();
        for viewer in &gone {
            self.leave(viewer);
        }
        // After a pause of the whole computer nobody knows yet what changed.
        let stood_still = self
            .ticked_at
            .replace(now)
            .is_some_and(|at| now.saturating_duration_since(at) >= STOOD_STILL);
        if !stood_still {
            for seat in self.seats.values_mut() {
                seat.say_unchanged(UNCHANGED_EVERY, now);
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Watched {
        flow: Flow,
        viewers: Vec<(&'static str, Arc<Pictures>)>,
        now: Instant,
    }

    impl Watched {
        fn by(viewers: &[&'static str]) -> Self {
            let mut watched = Self {
                flow: Flow::new(vec![Codec::H264]),
                viewers: Vec::new(),
                now: Instant::now(),
            };
            for viewer in viewers {
                watched.join(viewer);
            }
            watched.flow.start(None, watched.now);
            watched
        }

        fn join(&mut self, viewer: &'static str) {
            let pictures = Arc::default();
            let viewing = Viewing {
                decoders: Vec::new(),
                anchors: true,
            };
            assert!(self.flow.watch(viewer, viewing, &pictures, false, self.now));
            self.viewers.push((viewer, pictures));
        }

        /// Sends the next picture, and says who got it.
        fn frame(&mut self, kind: FrameKind, mark: Option<u64>) -> Vec<&'static str> {
            let picture = Encoded {
                codec: Codec::H264,
                kind,
                size: [320, 200],
                mark,
                region: None,
                detail: None,
                data: Bytes::from_static(b"picture"),
            };
            self.flow.frame(picture, self.now);
            self.got()
        }

        fn got(&self) -> Vec<&'static str> {
            let got = self.viewers.iter().filter(|(_, pictures)| {
                let message = pictures.take();
                message.is_some_and(|message| Frame::decode(&message).is_some())
            });
            got.map(|(viewer, _)| *viewer).collect()
        }

        fn ack(&mut self, viewer: &str, frame: u32) {
            let receipt = Receipt::Ack { frame };
            self.flow.receipt(viewer, receipt, self.now);
        }

        fn lost(&mut self, viewer: &str, frame: u32) {
            let receipt = Receipt::Lost { frame };
            self.flow.receipt(viewer, receipt, self.now);
        }

        fn asked(&mut self) -> Vec<EncoderCommand> {
            self.flow.commands(None, self.now)
        }
    }

    use EncoderCommand::{Held, Keyframe, Recover};
    use FrameKind::{Anchor, Delta, Key};

    #[test]
    fn the_encoder_builds_only_on_what_every_viewer_has() {
        let mut watched = Watched::by(&["a", "b"]);
        assert_eq!(watched.frame(Key, None), ["a", "b"]);
        watched.frame(Delta, Some(20));
        for (viewer, frame) in [("a", 1), ("a", 2), ("b", 1)] {
            watched.ack(viewer, frame);
        }
        assert_eq!(watched.asked(), []);
        watched.ack("b", 2);
        assert_eq!(watched.asked(), [Held(vec![20])]);
        for (id, mark) in [(3, 30), (4, 40)] {
            watched.frame(Delta, Some(mark));
            watched.ack("a", id);
        }
        // This shows that the picture before it did not arrive.
        watched.ack("b", 4);
        assert_eq!(watched.asked(), [Recover]);
        watched.frame(Anchor, Some(50));
        watched.ack("a", 5);
        watched.flow.leave("b");
        assert_eq!(watched.asked(), [Held(vec![50])]);
    }

    #[test]
    fn a_lost_picture_holds_up_only_its_own_viewer() {
        let mut watched = Watched::by(&["a", "b"]);
        watched.frame(Key, Some(10));
        for viewer in ["a", "b"] {
            watched.ack(viewer, 1);
        }
        assert_eq!(watched.asked(), [Held(vec![10])]);
        assert_eq!(watched.frame(Delta, None), ["a", "b"]);
        watched.lost("a", 2);
        assert_eq!(watched.frame(Delta, None), ["b"]);
        assert_eq!(watched.asked(), [Recover]);
        assert_eq!(watched.frame(Anchor, None), ["a", "b"]);
        assert_eq!(watched.frame(Delta, None), ["a", "b"]);

        let (_, blocked) = &watched.viewers[1];
        while blocked.push(crate::viewer::unchanged()) {}
        for _ in 0..5 {
            assert_eq!(watched.frame(Delta, None), ["a"]);
        }
    }

    #[test]
    fn a_short_stall_does_not_stop_a_quiet_picture() {
        let mut watched = Watched::by(&["a"]);
        watched.frame(Key, None);
        watched.now += Duration::from_millis(60);
        watched.ack("a", 1);
        // The way stands still for 200 ms, and a small picture goes out every 33 ms.
        for _ in 0..7 {
            watched.now += Duration::from_millis(33);
            assert_eq!(watched.frame(Delta, None), ["a"]);
        }
    }

    #[test]
    fn a_viewer_starts_at_a_key_frame_that_is_still_the_newest_picture() {
        let mut watched = Watched::by(&["a"]);
        assert_eq!(watched.frame(Delta, None), Vec::<&str>::new());
        assert_eq!(watched.frame(Key, None), ["a"]);
        watched.join("b");
        assert_eq!(watched.asked(), []);
        assert_eq!(watched.got(), ["b"]);
        assert_eq!(watched.frame(Delta, None), ["a", "b"]);
        watched.join("c");
        assert_eq!(watched.asked(), [Keyframe]);
        assert_eq!(watched.asked(), []);
        assert_eq!(watched.frame(Delta, None), ["a", "b"]);
        assert_eq!(watched.frame(Key, None), ["a", "b", "c"]);
        watched.flow.stop();
        assert_eq!(watched.frame(Key, None), Vec::<&str>::new());
    }
}

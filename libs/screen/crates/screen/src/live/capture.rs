use std::time::{Duration, Instant};

use stream::{Ask, Encoded, EncoderCommand, Format, FrameKind, Region, Size};

use super::{Live, Wanted, tokio_now};
use crate::link::{self, Source, ToHelper, Window};

pub(super) const RETRY_CAPTURE: Duration = Duration::from_secs(1);

const SMALLEST_REGION: f64 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Capture {
    source: Source,
    pub(super) size: (f64, f64),
    region: Option<Region>,
    width: u32,
    height: u32,
    format: Format,
}

impl Live {
    pub(super) fn show(&mut self, source: Option<Source>) {
        if source != self.source {
            self.source = source;
            self.resizing = None;
            for seat in self.seats.values_mut() {
                seat.look = None;
            }
        }
        self.update_capture();
        self.dirty = true;
    }

    pub(super) fn raise_pace(&mut self, now: Instant) {
        if let Some(pace) = self.pacer.acted(now) {
            self.encode(EncoderCommand::Pace(pace));
        }
    }

    pub(super) fn stop_video(&mut self) {
        // End held gestures before Stop or a new source. A later disconnect must
        // not replay these releases against a different capture.
        self.release_inputs();
        self.pointer = None;
        self.dirty = true;
        self.flow.stopped();
        for seat in self.seats.values_mut() {
            seat.initial = None;
            seat.fresh_after = self.flow.latest();
            seat.fresh = false;
            seat.mailbox.pictures.retire();
        }
    }

    pub(super) fn start_video(&mut self, now: Instant) {
        if self.capture.is_some()
            && let Some(ask) = self.flow.start(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask_if_needed(&mut self, now: Instant) {
        if self.capture.is_some()
            && let Some(ask) = self.flow.ask(now)
        {
            self.ask(ask);
        }
    }

    pub(super) fn ask(&mut self, ask: Ask) {
        let command = self.flow.repair(ask);
        self.encode(command);
    }

    pub(super) fn encode(&mut self, command: EncoderCommand) {
        self.say(ToHelper::Encoder { command });
    }

    pub(super) fn frame(&mut self, picture: Encoded) {
        self.failure = None;
        if self.resizing.is_some() && picture.kind == FrameKind::Key {
            self.resizing = None;
            self.publish();
        }
        if let Some(ask) = self.flow.broadcast(picture, tokio_now()) {
            self.ask(ask);
        }
    }

    pub(super) fn pick(&self) -> Option<Source> {
        if let Some((_, target)) = self.pinned {
            return self
                .sources
                .windows
                .iter()
                .find(|w| w.identity() == target)
                .map(|w| Source::Window { id: w.id });
        }
        self.wanted_window().or_else(|| self.sources.main())
    }

    pub(super) fn visible_source(&self) -> Option<Source> {
        match (self.pinned, self.source) {
            (Some(_), Some(Source::Window { .. })) => Some(Source::Window { id: 1 }),
            (Some(_), _) => None,
            (None, source) => source,
        }
    }

    fn wanted_window(&self) -> Option<Source> {
        self.sources
            .windows
            .iter()
            .find(|window| self.wants(window))
            .map(|window| Source::Window { id: window.id })
    }

    fn wants(&self, window: &Window) -> bool {
        let Wanted::Window(words) = &self.wanted else {
            return false;
        };
        let words = words.to_lowercase();
        window.app.to_lowercase().contains(&words) || window.title.to_lowercase().contains(&words)
    }

    pub(super) fn next_source(&self) -> Option<Source> {
        if self.pinned.is_some() {
            return self.pick();
        }
        if !self.access.screen
            && self.sources.displays.is_empty()
            && self.sources.windows.is_empty()
        {
            return self.source;
        }
        let shown = self
            .source
            .filter(|source| self.sources.size(*source).is_some());
        let shows_wanted = shown.is_some_and(|source| match source {
            Source::Window { id } => self
                .sources
                .windows
                .iter()
                .any(|window| window.id == id && self.wants(window)),
            Source::Display { .. } => false,
        });
        match self.wanted_window() {
            Some(window) if !self.chosen && !shows_wanted => Some(window),
            _ => shown.or_else(|| self.pick()),
        }
    }

    pub(super) fn within(&self, region: Region) -> Option<Region> {
        let (width, height, _) = self.sources.size(self.source?)?;
        let fit = |offset: f64, length: f64, whole: f64| {
            let length = length.clamp(SMALLEST_REGION.min(whole), whole);
            (offset.clamp(0.0, whole - length), length)
        };
        let (x, region_width) = fit(region.x, region.width, width);
        let (y, region_height) = fit(region.y, region.height, height);
        let whole = region_width >= width && region_height >= height;
        (!whole).then_some(Region {
            x,
            y,
            width: region_width,
            height: region_height,
        })
    }

    pub(super) fn update_capture(&mut self) {
        let wanted = self.wanted_capture();
        if wanted == self.capture {
            return;
        }
        let previous = std::mem::replace(&mut self.capture, wanted);
        match wanted {
            Some(capture) => {
                // A late callback from another display or before lock can
                // outlive Stop. Resizing the same source keeps its encoder.
                let restart = previous.is_none_or(|old| {
                    old.source != capture.source
                        || self.pinned.is_some() && old.size != capture.size
                });
                if restart {
                    self.generation = self.generation.wrapping_add(1);
                    if previous.is_some() {
                        self.stop_video();
                    }
                }
                if restart || previous.is_some_and(|old| old.format != capture.format) {
                    self.flow.keyframe_asked(tokio_now());
                } else {
                    self.flow.invalidate_picture();
                }
                self.say(ToHelper::Capture(link::Capture {
                    generation: self.generation,
                    source: capture.source,
                    size: capture.size,
                    region: capture.region,
                    width: capture.width,
                    height: capture.height,
                    settings: stream::Settings {
                        format: capture.format,
                        bitrate: self.flow.bitrate(),
                        pace: self.pacer.pace(),
                    },
                }));
            }
            None => {
                self.stop_video();
                self.say(ToHelper::Stop);
            }
        }
    }

    pub(super) fn available(&self) -> bool {
        self.access.screen && self.away.is_none()
    }

    fn wanted_capture(&self) -> Option<Capture> {
        if !self.available() {
            return None;
        }
        if self.capture_failed_at.is_some() {
            return self.capture;
        }
        let source = self.source?;
        let (width, height, scale) = self.sources.size(source)?;
        let seat = self
            .control
            .as_ref()
            .and_then(|control| self.seats.get(control))
            .filter(|seat| seat.watching)?;
        let view = seat.size?;
        let whole = Region {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let look = seat.look.and_then(|look| self.within(look));
        let region = match source {
            Source::Display { .. } => look,
            Source::Window { .. } => None,
        };
        let (width, height) = capture_size(
            view,
            look.unwrap_or(whole),
            region.unwrap_or(whole),
            scale,
            self.largest,
        );
        Some(Capture {
            source,
            size: (whole.width, whole.height),
            region,
            width,
            height,
            format: stream::choose(&self.encodable, self.flow.viewings()),
        })
    }
}

pub(super) fn reshaped(before: Option<Capture>, after: Option<Capture>) -> bool {
    let pixels = |capture: Capture| (capture.width, capture.height);
    before.zip(after).is_some_and(|(before, after)| {
        before.source == after.source
            && before.size != after.size
            && pixels(before) != pixels(after)
    })
}

fn capture_size(
    view: Size,
    looked: Region,
    captured: Region,
    pixels_per_point: f64,
    largest: (f64, f64),
) -> (u32, u32) {
    let shown = (
        f64::from(view.width) * f64::from(view.scale),
        f64::from(view.height) * f64::from(view.scale),
    );
    let (long, short) = if captured.width >= captured.height {
        (captured.width, captured.height)
    } else {
        (captured.height, captured.width)
    };
    let fit = (shown.0 / looked.width)
        .min(shown.1 / looked.height)
        .min(pixels_per_point)
        .min(largest.0 / long)
        .min(largest.1 / short);
    (even(captured.width * fit), even(captured.height * fit))
}

fn even(pixels: f64) -> u32 {
    ((pixels / 2.0).round().max(1.0) as u32) * 2
}

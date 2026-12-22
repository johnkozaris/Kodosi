use std::time::{Duration, Instant};

use crate::{Pace, Settings, due, retry_after};

const SETTLED: Duration = Duration::from_millis(50);
pub(crate) const SHARP: u8 = 22;
const COARSEST: u8 = 51;
const LEVELS: usize = COARSEST as usize + 1;
const HALVING: f64 = 8.0;
const BURST: Duration = Duration::from_millis(67);
const PASS: Duration = Duration::from_millis(33);
const MOTION: Duration = Duration::from_millis(50);
const MOVING_AREA: f64 = 1.0 / 8.0;
const LARGE_CHANGE: f64 = 0.5;
const MOTION_QUALITY: u8 = 29;
const BUSY_MOTION_QUALITY: u8 = 35;
const BUSY_SHARE: f64 = 0.75;
const START_BUDGET: f64 = 0.7;
const QUIET: Duration = Duration::from_millis(250);
const UNSEEN: f64 = 2.0;
const FIRST_MOTION: f64 = 0.5;
const SIMPLEST: f64 = 0.1;
const TRANSLATION: f64 = 0.025;
const MOST_COMPLEX: f64 = 20.0;
const LEARNS_FROM: f64 = 2048.0;
const MOST_CORRECTION: f64 = 8.0;
const SPECK: f64 = 1e-4;
const SHORTEST_WAIT: f64 = 0.001;
const LONGEST_WAIT: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Detail,
    Motion,
    LargeMotion,
}

#[derive(Debug)]
#[must_use = "complete or cancel this reservation with Rate::coded"]
pub(crate) struct Choice {
    pub(crate) quantizer: u8,
    expected: f64,
    content: Content,
    complexity: f64,
}

pub(crate) struct Rate {
    speed: f64,
    pace: Pace,
    pictured_at: Option<Instant>,
    early_at: Option<Instant>,
    busy_at: Option<Instant>,
    reserved: f64,
    queued: f64,
    at: Instant,
    detail: f64,
    motion: f64,
    coded: [f64; LEVELS],
    changed_at: Option<Instant>,
}

pub(crate) fn pixels(width: usize, height: usize) -> f64 {
    f64::from(u32::try_from(width.saturating_mul(height)).unwrap_or(u32::MAX))
}

fn scale(quantizer: u8) -> f64 {
    (-f64::from(quantizer) / HALVING).exp2()
}

fn speed(bitrate: u32) -> f64 {
    f64::from(bitrate.max(8_000)) / 8.0
}

impl Rate {
    fn new(settings: Settings, now: Instant) -> Self {
        Self {
            speed: speed(settings.bitrate),
            pace: settings.pace,
            pictured_at: None,
            early_at: None,
            busy_at: None,
            reserved: 0.0,
            queued: 0.0,
            at: now,
            detail: UNSEEN,
            motion: FIRST_MOTION,
            coded: [0.0; LEVELS],
            changed_at: None,
        }
    }

    pub(crate) fn configure(&mut self, settings: Settings, now: Instant) {
        self.drain(now);
        (self.speed, self.pace) = (speed(settings.bitrate), settings.pace);
    }

    pub(crate) fn sharp(&self) -> bool {
        self.coarsest().is_none()
    }

    fn picture(
        &mut self,
        changed: f64,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Instant> {
        if !whole && let Err(later) = due(self.pace, self.pictured_at, now) {
            if self.pace == Pace::Acting || !self.motion_fits(changed, pixels, now) {
                return Err(later);
            }
            due(Pace::Acting, self.pictured_at, now)?;
            self.early_at = Some(now);
        }
        let choice = self.choose(changed, whole, pixels, now)?;
        self.pictured_at = Some(now);
        Ok(choice)
    }

    fn motion_fits(&mut self, changed: f64, pixels: f64, now: Instant) -> bool {
        if changed < MOVING_AREA || !self.changed_within(now, MOTION) {
            return false;
        }
        self.drain(now);
        let budget = self.carried(Pace::Acting.frame_time());
        let cost = pixels * changed * self.motion.max(SIMPLEST) * scale(SHARP);
        if self.queued + self.reserved > budget || cost > budget {
            self.early_at = None;
            return false;
        }
        cost <= budget * START_BUDGET
            || self
                .early_at
                .is_some_and(|at| now.saturating_duration_since(at) < QUIET)
    }

    fn busy(&self, now: Instant) -> bool {
        self.busy_at
            .is_some_and(|at| now.saturating_duration_since(at) < QUIET)
    }

    fn changed_within(&self, now: Instant, span: Duration) -> bool {
        self.changed_at
            .is_some_and(|at| now.saturating_duration_since(at) < span)
    }

    fn repair(&mut self, whole: bool, pixels: f64, now: Instant) -> Result<Choice, Instant> {
        if whole
            && self.pace == Pace::Acting
            && let Some(last) = self.pictured_at
        {
            let frame = self.pace.frame_time();
            let deadline = last + frame + frame / 4;
            if now < deadline {
                return Err(deadline);
            }
        }
        self.choose(1.0, whole, pixels, now)
    }

    fn choose(
        &mut self,
        changed: f64,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Instant> {
        self.drain(now);
        let share = self.carried(self.pace.frame_time());
        let burst = self.carried(BURST);
        let pending = self.queued + self.reserved;
        let room = burst - pending;
        if room < share {
            return Err(self.after(share - room));
        }
        let fresh = if whole { 1.0 } else { changed.clamp(0.0, 1.0) };
        let moving = !whole && self.changed_within(now, MOTION);
        let (content, complexity, moved) = if moving {
            if self.pace == Pace::Acting && fresh >= LARGE_CHANGE {
                if pending > share * BUSY_SHARE {
                    self.busy_at = Some(now);
                }
                (Content::LargeMotion, self.motion, 1.0)
            } else {
                (Content::Motion, self.motion.max(SIMPLEST), 1.0)
            }
        } else {
            let interactive = self.pace == Pace::Acting && self.changed_within(now, QUIET);
            let detail = if whole && !interactive {
                self.detail
            } else {
                self.detail.max(UNSEEN)
            };
            (Content::Detail, detail, 1.0 - fresh)
        };
        if fresh > 0.0 {
            self.changed_at = Some(now);
        }
        let motion_quality = if self.busy(now) {
            BUSY_MOTION_QUALITY
        } else {
            MOTION_QUALITY
        };
        let costs = |quantizer: u8| {
            (
                pixels * complexity * fresh * scale(quantizer),
                pixels * self.detail * moved * self.refining(quantizer),
            )
        };
        let target = room.min((burst - share).mul_add(fresh, share));
        let spare = self.carried(PASS) - pending;
        let small_motion = moving && fresh < MOVING_AREA;
        let probe = small_motion && pending == 0.0;
        let translating =
            content == Content::LargeMotion && self.motion < SIMPLEST && pending == 0.0;
        let step = if moving && (target < spare || probe || translating) {
            self.coarsest().map(|level| level - 1)
        } else {
            None
        };
        let fine = (share - pending / 4.0).max(share / 2.0);
        let quantizer = (SHARP..=COARSEST)
            .find(|&quantizer| {
                if small_motion
                    && self.pace == Pace::Watching
                    && pixels * fresh * UNSEEN * scale(quantizer) > burst
                {
                    return false;
                }
                let (new, refined) = costs(quantizer);
                let budget = if content == Content::LargeMotion && quantizer < motion_quality {
                    fine
                } else {
                    target
                };
                new + refined <= budget
                    || (step == Some(quantizer)
                        && ((new <= share && new + refined <= spare)
                            || (probe && new <= share / 4.0)))
            })
            .unwrap_or(COARSEST);
        let (new, refined) = costs(quantizer);
        self.code(quantizer, 1.0 - fresh, fresh);
        let (content, complexity) = if new >= refined {
            (content, complexity)
        } else {
            (Content::Detail, self.detail)
        };
        Ok(self.reserve(Choice {
            quantizer,
            expected: new + refined,
            content,
            complexity,
        }))
    }

    fn pass(&mut self, pixels: f64, now: Instant) -> Option<Result<Choice, Instant>> {
        let coarsest = self.coarsest()?;
        self.drain(now);
        let limit = self.carried(PASS);
        let room = limit - self.queued - self.reserved;
        let cost = |quantizer: u8| pixels * self.detail * self.refining(quantizer);
        let quantizer = (SHARP..coarsest)
            .find(|quantizer| cost(*quantizer) <= room)
            .unwrap_or(coarsest - 1);
        let expected = cost(quantizer);
        let step = expected.min(limit);
        if step > room {
            return Some(Err(self.after(step - room)));
        }
        if let Some(quiet) = self
            .changed_at
            .map(|at| at + QUIET)
            .filter(|quiet| expected > limit && *quiet > now)
        {
            return Some(Err(quiet));
        }
        self.code(quantizer, 1.0, 0.0);
        Some(Ok(self.reserve(Choice {
            quantizer,
            expected,
            content: Content::Detail,
            complexity: self.detail,
        })))
    }

    fn reserve(&mut self, mut choice: Choice) -> Choice {
        choice.expected = choice.expected.round();
        self.reserved += choice.expected;
        choice
    }

    pub(crate) fn coded(&mut self, choice: Choice, bytes: usize, now: Instant) {
        self.drain(now);
        self.reserved -= choice.expected;
        let bytes = f64::from(u32::try_from(bytes).unwrap_or(u32::MAX));
        self.queued += bytes;
        if bytes == 0.0 || choice.expected.max(bytes) < LEARNS_FROM {
            return;
        }
        let ratio = (bytes / choice.expected).clamp(MOST_CORRECTION.recip(), MOST_CORRECTION);
        let correction = if choice.content == Content::LargeMotion {
            1.0 + (ratio - 1.0) / 8.0
        } else {
            ratio.sqrt()
        };
        let floor = if choice.content == Content::LargeMotion && !self.busy(now) {
            TRANSLATION
        } else {
            SIMPLEST
        };
        let learned = (choice.complexity * correction).clamp(floor, MOST_COMPLEX);
        match choice.content {
            Content::Detail => self.detail = learned,
            Content::Motion | Content::LargeMotion => self.motion = learned,
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn skipped(&mut self, choice: Choice, sharp: bool, now: Instant) {
        self.coded(choice, 0, now);
        if sharp {
            self.coded.fill(0.0);
            self.coded[usize::from(SHARP)] = 1.0;
        }
    }

    fn carried(&self, time: Duration) -> f64 {
        self.speed * time.as_secs_f64()
    }

    fn drain(&mut self, now: Instant) {
        let carried = self.carried(now.saturating_duration_since(self.at));
        self.queued = (self.queued - carried).max(0.0);
        self.at = self.at.max(now);
    }

    fn after(&self, excess: f64) -> Instant {
        self.at + Duration::from_secs_f64((excess / self.speed).clamp(SHORTEST_WAIT, LONGEST_WAIT))
    }

    fn coarsest(&self) -> Option<u8> {
        (SHARP + 1..=COARSEST)
            .rev()
            .find(|level| self.coded[usize::from(*level)] > SPECK)
    }

    fn refining(&self, quantizer: u8) -> f64 {
        let target = scale(quantizer);
        (quantizer + 1..=COARSEST)
            .map(|level| self.coded[usize::from(level)] * (target - scale(level)))
            .sum()
    }

    fn code(&mut self, quantizer: u8, kept: f64, fresh: f64) {
        let at = usize::from(quantizer);
        for share in &mut self.coded {
            *share *= kept;
        }
        let sharpened: f64 = self.coded[at + 1..].iter_mut().map(std::mem::take).sum();
        self.coded[at] += sharpened + fresh;
    }
}

/// What a hardware encoder makes next, and when: a new picture, the last one again for those who
/// miss something, or a sharper pass over it.
pub(crate) struct Turn {
    pub(crate) rate: Rate,
    drawn_at: Instant,
    again_at: Option<Instant>,
    refusals: u32,
}

impl Turn {
    pub(crate) fn new(settings: Settings, now: Instant) -> Self {
        Self {
            rate: Rate::new(settings, now),
            drawn_at: now,
            again_at: None,
            refusals: 0,
        }
    }

    /// Whether the last picture goes out again now for someone who misses something.
    fn repairs(&self, missed: bool, now: Instant) -> bool {
        self.again_at.map_or(missed, |at| at <= now)
    }

    /// `changed` is the new part of a picture that waits. `whole` says that it builds on none
    /// before. The answer can also be when to ask again.
    pub(crate) fn next(
        &mut self,
        changed: Option<f64>,
        missed: bool,
        whole: bool,
        pixels: f64,
        now: Instant,
    ) -> Result<Choice, Option<Instant>> {
        let settled = self.drawn_at + SETTLED;
        let choice = if let Some(changed) = changed {
            self.rate.picture(changed, whole, pixels, now)
        } else if self.repairs(missed, now) {
            self.rate.repair(whole, pixels, now)
        } else if self.again_at.is_some() {
            return Err(self.again_at);
        } else if self.rate.sharp() {
            return Err(None);
        } else if now < settled {
            return Err(Some(settled));
        } else {
            self.rate.pass(pixels, now).ok_or(None)?
        }
        .map_err(Some)?;
        if changed.is_some() {
            self.drawn_at = now;
        }
        self.again_at = None;
        Ok(choice)
    }

    /// The same for single pictures, which have no rate.
    #[cfg(target_os = "macos")]
    pub(crate) fn still(
        &mut self,
        fresh: bool,
        missed: bool,
        now: Instant,
    ) -> Result<(), Option<Instant>> {
        if !fresh && !self.repairs(missed, now) {
            return Err(self.again_at);
        }
        self.again_at = None;
        Ok(())
    }

    pub(crate) fn taken(&mut self) {
        self.refusals = 0;
    }

    /// Nobody took the picture, so it goes out again after a while.
    pub(crate) fn refused(&mut self, now: Instant) {
        self.refusals += 1;
        self.again_at = Some(now + retry_after(self.refusals));
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn failed(&mut self, now: Instant) {
        self.again_at = Some(now + crate::RETRY);
    }
}

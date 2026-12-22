//! Which parts of a picture a viewer has exactly, and which are due.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use stream::{
    Codec, FrameKind, Region,
    detail::{BLOCK, MAX_REFRESH, MAX_TILE_PIXELS, Update},
};

#[cfg(target_os = "macos")]
use super::read_surface;
#[cfg(target_os = "macos")]
use crate::videotoolbox::Original;

pub(super) const SETTLE: Duration = Duration::from_millis(160);
const EDIT: Duration = Duration::from_millis(65);
const MOVING: Duration = Duration::from_millis(450);
pub(super) static STAMPS: AtomicU32 = AtomicU32::new(1);

#[cfg(target_os = "macos")]
pub(super) struct Rounding {
    before: Original,
    until: Instant,
    pending: Vec<u8>,
}

fn precedes(earlier: u32, later: u32) -> bool {
    later.wrapping_sub(earlier) < u32::MAX / 2
}

#[derive(Default, Clone, Copy)]
pub(super) struct Block {
    clear: Option<u32>,
    pub(super) due: Option<Instant>,
    moving: bool,
    edit: bool,
    #[cfg(target_os = "linux")]
    refined: bool,
}

impl Block {
    fn change(&mut self, stamp: u32, now: Instant, due: Instant) {
        *self = Self {
            clear: (self.clear.is_some() || self.due.is_none()).then_some(stamp),
            due: Some(due),
            moving: self.due.is_some_and(|at| at > now),
            edit: due - now == EDIT,
            ..Self::default()
        };
    }

    fn ready_at(&self, quiet: Option<Instant>) -> Option<Instant> {
        let due = self.due.filter(|_| self.clear.is_none())?;
        Some(
            if self.moving
                && !self.edit
                && let Some(quiet) = quiet
            {
                due.max(quiet.min(due + (MOVING - SETTLE)))
            } else {
                due
            },
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Rect {
    pub(super) x: usize,
    pub(super) y: usize,
    pub(super) width: usize,
    pub(super) height: usize,
}

impl Rect {
    pub(super) fn pixels(self, [width, height]: [u16; 2]) -> [u16; 4] {
        let [x, y, w, h] = [self.x, self.y, self.width, self.height]
            .map(|n| u16::try_from(n * BLOCK).unwrap_or(u16::MAX));
        [x, y, w.min(width - x), h.min(height - y)]
    }
}

pub(super) struct State {
    pub(super) stamp: u32,
    pub(super) since: u32,
    pub(super) shown: Option<u32>,
    pub(super) size: [u16; 2],
    pub(super) region: Option<Region>,
    pub(super) pixels: Arc<Vec<u8>>,
    #[cfg(target_os = "macos")]
    pub(super) desktop: Option<Original>,
    #[cfg(target_os = "macos")]
    pub(super) rounding: Option<Rounding>,
    pub(super) blocks: Vec<Block>,
    pub(super) reset: bool,
    pub(super) codec: Codec,
    pub(super) bitrate: u32,
    pub(super) busy_until: Instant,
    pub(super) spent: usize,
    pub(super) last_motion: Option<Instant>,
    #[cfg(target_os = "linux")]
    next_region: usize,
    pub(super) stop: bool,
}

impl State {
    pub(super) fn new(bitrate: u32) -> Self {
        Self {
            stamp: 0,
            since: 0,
            shown: None,
            size: [0, 0],
            region: None,
            pixels: Arc::default(),
            #[cfg(target_os = "macos")]
            desktop: None,
            #[cfg(target_os = "macos")]
            rounding: None,
            blocks: Vec::new(),
            reset: true,
            codec: Codec::H264,
            bitrate,
            busy_until: Instant::now(),
            spent: 0,
            last_motion: None,
            #[cfg(target_os = "linux")]
            next_region: 0,
            stop: false,
        }
    }

    pub(super) fn columns(&self) -> usize {
        usize::from(self.size[0]).div_ceil(BLOCK)
    }

    pub(super) fn begin(&mut self, size: [u16; 2], region: Option<Region>) {
        self.stamp = STAMPS.fetch_add(1, Ordering::Relaxed);
        if self.size != size || self.region != region {
            self.since = self.stamp;
            self.reset = true;
        }
        self.size = size;
        self.region = region;
        if self.reset {
            #[cfg(target_os = "macos")]
            {
                self.rounding = None;
            }
            self.blocks.resize(
                self.columns() * usize::from(size[1]).div_ceil(BLOCK),
                Block::default(),
            );
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn track(&mut self, mask: &[u32], changed: f64, now: Instant) {
        let faint = mask.iter().filter(|&&level| level == 1).count();
        let visible = mask.iter().filter(|&&level| level > 1).count();
        let starting = self.rounding.is_none();
        if starting
            && self.spent < MAX_REFRESH
            && matches!(self.desktop, Some(Original::Screen(_)))
            && faint >= 32
            && faint * 2 < mask.len()
            && visible * 50 < mask.len()
            && let Some(before) = self.desktop.take()
        {
            self.rounding = Some(Rounding {
                before,
                until: now + Duration::from_millis(1250),
                pending: vec![0; mask.len()],
            });
        }
        let due = now
            + if changed < 0.02 || visible * 50 < mask.len() {
                EDIT
            } else {
                SETTLE
            };
        let mut changes = 0;
        for (i, (block, &level)) in self.blocks.iter_mut().zip(mask).enumerate() {
            if level == 0 {
                continue;
            }
            if let Some(rounding) = &mut self.rounding {
                let shifts = &mut rounding.pending[i];
                if level == 1 && (*shifts == 1 || (starting && block.due.is_none())) {
                    *shifts += 1;
                    continue;
                }
                *shifts = 0;
            }
            block.change(self.stamp, now, due);
            changes += 1;
        }
        self.moved(changes, now);
    }

    #[cfg(target_os = "macos")]
    fn settle_rounding(&mut self, now: Instant) -> Option<Instant> {
        let until = self.rounding.as_ref()?.until;
        if now < until {
            return Some(until);
        }
        let check = self.rounding.take()?;
        let [width, height] = self.size.map(usize::from);
        let columns = self.columns();
        let before = check.before.surface()?;
        let after = self.desktop.as_ref()?.surface()?;
        read_surface(&before, |old, _, _, a| {
            read_surface(&after, |new, _, _, b| {
                for (i, &shifts) in check.pending.iter().enumerate() {
                    if shifts == 0 {
                        continue;
                    }
                    let x = (i % columns) * BLOCK;
                    let y = (i / columns) * BLOCK;
                    let end = (x + BLOCK).min(width) * 4;
                    if (y..(y + BLOCK).min(height)).any(|row| {
                        old.get(row * a + x * 4..row * a + end)
                            != new.get(row * b + x * 4..row * b + end)
                    }) {
                        self.blocks[i].due = Some(now);
                    }
                }
                Some(())
            })
        })?;
        None
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn capture(
        &mut self,
        source: &[u8],
        size: [u16; 2],
        stride: usize,
        region: Option<Region>,
        changed: f64,
    ) {
        if !self.compare(source, size, stride, region, changed) {
            return;
        }
        let [w, h] = size.map(usize::from);
        let row = w * 4;
        if Arc::get_mut(&mut self.pixels).is_none() {
            self.pixels = Arc::default();
        }
        let pixels = Arc::make_mut(&mut self.pixels);
        pixels.clear();
        pixels.reserve(row * h);
        if stride == row {
            pixels.extend_from_slice(&source[..row * h]);
        } else {
            for bytes in source.chunks(stride).take(h) {
                pixels.extend_from_slice(&bytes[..row]);
            }
        }
    }

    pub(super) fn compare(
        &mut self,
        source: &[u8],
        size: [u16; 2],
        stride: usize,
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.reset |= self.desktop.take().is_some();
        }
        self.begin(size, region);
        if self.reset {
            return true;
        }
        let columns = self.columns();
        let row = usize::from(size[0]) * 4;
        let now = Instant::now();
        let due = now + if changed < 0.02 { EDIT } else { SETTLE };
        let mut changes = 0;
        for (y, (old, new)) in self
            .pixels
            .chunks_exact(row)
            .zip(source.chunks(stride))
            .enumerate()
        {
            let new = &new[..row];
            if old == new {
                continue;
            }
            let offset = y / BLOCK * columns;
            for (x, (a, b)) in old.chunks(BLOCK * 4).zip(new.chunks(BLOCK * 4)).enumerate() {
                let cell = &mut self.blocks[offset + x];
                if cell.due != Some(due) && a != b {
                    cell.change(self.stamp, now, due);
                    changes += 1;
                }
            }
        }
        self.moved(changes, now);
        changes != 0
    }

    fn moved(&mut self, changes: usize, now: Instant) {
        if changes * 50 >= self.blocks.len() {
            self.last_motion = Some(now);
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn refine(&mut self, limit: usize, now: Instant) -> Vec<[u16; 4]> {
        let mut areas = Vec::new();
        if self
            .last_motion
            .is_none_or(|at| now.saturating_duration_since(at) > SETTLE)
        {
            return areas;
        }
        let cols = self.columns();
        let count = self.blocks.len();
        let mut left = (count / 32).max(1);
        let mut scanned = 0;
        let ready =
            |b: &Block| !b.refined && !b.moving && b.due.is_some_and(|at| at <= now + SETTLE / 2);
        let mut at = self.next_region % count;
        while scanned < count && left != 0 && areas.len() < limit {
            let x = at % cols;
            let row = &mut self.blocks[at..at + (cols - x).min(count - scanned)];
            let Some(offset) = row.iter().position(ready) else {
                scanned += row.len();
                at = (at + row.len()) % count;
                continue;
            };
            let width = row[offset..]
                .iter()
                .take(left)
                .take_while(|b| ready(b))
                .count();
            for block in &mut row[offset..offset + width] {
                block.refined = true;
            }
            areas.push(
                Rect {
                    x: x + offset,
                    y: at / cols,
                    width,
                    height: 1,
                }
                .pixels(self.size),
            );
            scanned += offset + width;
            at = (at + offset + width) % count;
            left -= width;
        }
        self.next_region = at;
        areas
    }

    pub(super) fn describe(&mut self, stamp: u32, kind: FrameKind, now: Instant) -> Option<Update> {
        let columns = self.columns();
        let mut areas: Vec<Rect> = Vec::new();
        if !self.reset && kind == FrameKind::Delta {
            for (y, row) in self.blocks.chunks_mut(columns).enumerate() {
                let mut x = 0;
                while let Some(start) = row[x..].iter().position(|b| b.clear.is_some()) {
                    x += start;
                    let width = row[x..].iter().take_while(|b| b.clear.is_some()).count();
                    for b in &mut row[x..x + width] {
                        b.clear = b.clear.filter(|&edit| !precedes(edit, stamp));
                    }
                    if let Some(area) = areas
                        .iter_mut()
                        .rev()
                        .find(|r| r.x == x && r.width == width && r.y + r.height == y)
                    {
                        area.height += 1;
                    } else {
                        areas.push(Rect {
                            x,
                            y,
                            width,
                            height: 1,
                        });
                    }
                    x += width;
                    if areas.len() > 128 {
                        self.reset = true;
                        break;
                    }
                }
                if self.reset {
                    break;
                }
            }
        }
        if self.reset || kind != FrameKind::Delta {
            #[cfg(target_os = "macos")]
            {
                self.rounding = None;
            }
            if !precedes(self.since, stamp) {
                self.reset = true;
                return None;
            }
            self.blocks.fill(Block {
                due: Some(now + SETTLE),
                ..Block::default()
            });
            self.last_motion = None;
            self.spent = 0;
            self.reset = false;
            Some(Update::reset(stamp, self.size))
        } else {
            if !areas.is_empty() {
                self.spent = 0;
            }
            let rects: Vec<_> = areas.iter().map(|r| r.pixels(self.size)).collect();
            Some(Update::clear(stamp, self.size, &rects))
        }
    }

    pub(super) fn charge(&mut self, bytes: usize, now: Instant) {
        self.busy_until = self.busy_until.max(now)
            + Duration::from_secs_f64(bytes as f64 * 8.0 / f64::from(self.bitrate.max(8_000)));
    }

    pub(super) fn next(&mut self, now: Instant) -> Result<Rect, Option<Instant>> {
        #[cfg(target_os = "macos")]
        if self.spent >= MAX_REFRESH {
            self.rounding = None;
        }
        if self.reset || self.shown.is_none() || self.spent >= MAX_REFRESH {
            return Err(None);
        }
        let quiet = self.last_motion.map(|at| at + SETTLE);
        #[cfg(target_os = "macos")]
        let mut wake = self.settle_rounding(now);
        #[cfg(not(target_os = "macos"))]
        let mut wake = None;
        let mut waiting = None;
        for (i, block) in self.blocks.iter().enumerate() {
            let Some(due) = block.ready_at(quiet) else {
                continue;
            };
            let ready = due.max(self.busy_until);
            if ready > now {
                wake = Some(ready.min(wake.unwrap_or(ready)));
            } else if block.edit {
                return Ok(self.area(i, now, quiet));
            } else if waiting.is_none() {
                let area = self.area(i, now, quiet);
                if area.width * area.height < 8
                    && let Some(at) = quiet.map(|at| at.min(due + MOVING)).filter(|at| *at > now)
                {
                    wake = Some(at.min(wake.unwrap_or(at)));
                } else {
                    waiting = Some(area);
                }
            }
        }
        waiting.ok_or(wake)
    }

    fn area(&self, first: usize, now: Instant, quiet: Option<Instant>) -> Rect {
        let columns = self.columns();
        let ready = |block: &Block| {
            block.edit == self.blocks[first].edit
                && block.ready_at(quiet).is_some_and(|at| at <= now)
        };
        let max_blocks = MAX_TILE_PIXELS / (BLOCK * BLOCK);
        let x = first % columns;
        let width = self.blocks[first..]
            .iter()
            .take((columns - x).min(max_blocks))
            .take_while(|b| ready(b))
            .count();
        let height = self.blocks[first..]
            .chunks(columns)
            .take(max_blocks / width)
            .take_while(|row| row.len() >= width && row[..width].iter().all(ready))
            .count();
        Rect {
            x,
            y: first / columns,
            width,
            height,
        }
    }

    pub(super) fn copy(&self, area: Rect) -> Option<Vec<u8>> {
        let [x, y, w, h] = area.pixels(self.size).map(usize::from);
        let extract = |data: &[u8], stride: usize| {
            let mut bgra = Vec::with_capacity(w * h * 4);
            for row in y..y + h {
                let at = row * stride + x * 4;
                bgra.extend_from_slice(data.get(at..at + w * 4)?);
            }
            Some(bgra)
        };
        #[cfg(target_os = "macos")]
        if let Some(desktop) = &self.desktop {
            let surface = desktop.surface()?;
            return read_surface(&surface, |data, _, _, stride| extract(data, stride));
        }
        extract(&self.pixels, usize::from(self.size[0]) * 4)
    }
}

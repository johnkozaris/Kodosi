//! The picture and the pointer that a stream shows now, on their way to the encoder.

use std::{
    collections::{HashMap, hash_map::Entry},
    os::fd::{AsRawFd as _, RawFd},
    ptr::NonNull,
    sync::Arc,
};

use pipewire::{
    self as pw,
    spa::{
        param::video::{VideoFormat, VideoInfoRaw},
        pod::Pod,
    },
    sys as pw_sys,
};
use screen::link::Pointer;
use stream::Region;
use stream_encode::{Crop, Dmabuf, Imported, Picture};

use super::{
    capture::Wanted,
    hand::Hand,
    lent::{Format, Image, Lent},
    params::{LINEAR, modifier},
    wayland::{Steps, Wayland},
};
use crate::{
    common::{Cursor, Frames},
    taking::{self, Rows, Scaler},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Transfer {
    Import,
    RequestCopies,
    Copies,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Plane {
    fd: RawFd,
    offset: u32,
    pitch: u32,
}

pub(super) struct Drawing {
    wanted: Wanted,
    pub(super) frames: Arc<Frames>,
    desktop: Steps,
    format: Option<Format>,
    first: Option<(u32, u32)>,
    scale: f64,
    held: Option<NonNull<pw_sys::pw_buffer>>,
    imported: HashMap<NonNull<pw_sys::pw_buffer>, (Plane, Imported)>,
    pub(super) transfer: Transfer,
    scaler: Scaler,
    fresh: bool,
    pub(super) pointer: Pointing,
}

impl Drawing {
    pub(super) fn new(
        wanted: Wanted,
        frames: Arc<Frames>,
        pointer: Pointing,
        desktop: Steps,
    ) -> Self {
        Self {
            wanted,
            frames,
            desktop,
            format: None,
            first: None,
            scale: 1.0,
            held: None,
            imported: HashMap::new(),
            transfer: Transfer::Import,
            scaler: Scaler::default(),
            fresh: true,
            pointer,
        }
    }

    pub(super) fn want(&mut self, wanted: Wanted, frames: Arc<Frames>) -> bool {
        let native = |view: Wanted| {
            view.region.is_none() && view.stream.or(self.first) == Some((view.width, view.height))
        };
        let imports = self.transfer == Transfer::Copies
            && !native(self.wanted)
            && native(wanted)
            && frames.imports();
        if !Arc::ptr_eq(&self.frames, &frames) {
            self.imported.clear();
            self.pointer.cursor.follow(frames.generation);
        }
        self.wanted = wanted;
        self.frames = frames;
        self.redraw();
        if imports {
            self.transfer = Transfer::Import;
        }
        imports
    }

    pub(super) fn redraw(&mut self) {
        self.fresh = true;
        self.draw(1.0);
    }

    pub(super) fn take_copy_request(&mut self) -> bool {
        if self.transfer != Transfer::RequestCopies {
            return false;
        }
        self.transfer = Transfer::Copies;
        true
    }

    pub(super) fn release(&mut self, stream: &pw::stream::Stream) {
        if let Some(held) = self.held.take() {
            // SAFETY: this buffer is still dequeued from this stream.
            unsafe { stream.queue_raw_buffer(held.as_ptr()) };
        }
    }

    pub(super) fn negotiated(&mut self, stream: &pw::stream::Stream, param: Option<&Pod>) {
        self.release(stream);
        self.imported.clear();
        self.format = None;
        let Some(param) = param else {
            return;
        };
        let mut info = VideoInfoRaw::new();
        if info.parse(param).is_err() {
            return;
        }
        let red_first = match info.format() {
            VideoFormat::BGRx | VideoFormat::BGRA => false,
            VideoFormat::RGBx | VideoFormat::RGBA => true,
            _ => {
                let problem = "the display's stream has a format that the helper does not take";
                self.frames.failed(problem.to_owned());
                return;
            }
        };
        let size = info.size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.format = Some(Format {
            width: size.width,
            height: size.height,
            red_first,
            linear: modifier(param, &info) == Some(LINEAR),
        });
        self.first.get_or_insert((size.width, size.height));
        self.fresh = true;
        let node = self.wanted.node;
        let sized = move |desktop: &mut Wayland| desktop.sized(node, (size.width, size.height));
        drop(self.desktop.send(Box::new(sized)));
    }

    fn fits(&self, format: Format) -> bool {
        let size = (format.width, format.height);
        self.wanted
            .stream
            .map_or_else(|| self.first == Some(size), |stream| stream == size)
    }

    pub(super) fn removed(&mut self, buffer: *mut pw_sys::pw_buffer) {
        if self.held.is_some_and(|held| held.as_ptr() == buffer) {
            self.held = None;
        }
        if let Some(buffer) = NonNull::new(buffer) {
            self.imported.remove(&buffer);
        }
    }

    pub(super) fn take(&mut self, stream: &pw::stream::Stream) {
        let mut newest = None;
        let mut changed = None;
        loop {
            // SAFETY: the stream is valid during its callback.
            let buffer = unsafe { pw_sys::pw_stream_dequeue_buffer(stream.as_raw_ptr()) };
            let Some(buffer) = NonNull::new(buffer) else {
                break;
            };
            let scale = self.pixels_per_point();
            // SAFETY: `buffer` is dequeued, and `lent` is not used after `buffer` is queued back.
            let lent = unsafe { Lent::of(buffer) };
            if !self.frames.showing() {
                // SAFETY: `buffer` was just dequeued and is no longer used.
                unsafe { stream.queue_raw_buffer(buffer.as_ptr()) };
                continue;
            }
            self.pointer.look(&lent, scale, self.wanted.origin);
            if let Some(format) = self.format
                && let Some(image) = lent.video(format)
            {
                if self.fresh || matches!(image, Image::Black | Image::NeedsCopy) {
                    changed = Some(1.0);
                } else if changed != Some(1.0)
                    && let Some(area) = lent.changed(
                        format,
                        self.crop(format).0,
                        (self.wanted.width, self.wanted.height),
                    )
                {
                    changed = Some((changed.unwrap_or_default() + area).min(1.0));
                }
                if let Some(older) = newest.replace(buffer) {
                    // SAFETY: `older` was dequeued from `stream` and has not been queued back.
                    unsafe { stream.queue_raw_buffer(older.as_ptr()) };
                }
            } else {
                // SAFETY: `buffer` was dequeued from `stream` and has not been queued back.
                unsafe { stream.queue_raw_buffer(buffer.as_ptr()) };
            }
        }
        let Some(newest) = newest else {
            return;
        };
        self.release(stream);
        self.held = Some(newest);
        if let Some(changed) = changed {
            self.draw(changed);
        }
    }

    fn pixels_per_point(&mut self) -> f64 {
        if let Some(format) = self.format.filter(|format| self.fits(*format)) {
            self.scale = f64::from(format.width) / self.wanted.logical.0.max(1.0);
        }
        self.scale
    }

    fn draw(&mut self, changed: f64) {
        if !self.frames.showing() {
            return;
        }
        let (Some(held), Some(format)) = (self.held, self.format) else {
            return;
        };
        if !self.fits(format) {
            return;
        }
        // SAFETY: `held` stays dequeued while `lent` is in use.
        let lent = unsafe { Lent::of(held) };
        let Some(video) = lent.video(format) else {
            return;
        };
        self.fresh = matches!(video, Image::Black);
        let (crop, region) = self.crop(format);
        let target = (self.wanted.width, self.wanted.height);
        let (width, height) = (target.0 as usize, target.1 as usize);
        let bgra = match video {
            Image::Dma(buffer)
                if self.transfer == Transfer::Import
                    && self.draw_imported(held, &buffer, crop, region, changed) =>
            {
                return;
            }
            Image::Dma(_) | Image::NeedsCopy => {
                if self.transfer == Transfer::Import {
                    self.imported.clear();
                    self.transfer = Transfer::RequestCopies;
                }
                return;
            }
            Image::Black => Some(self.scaler.black(target)),
            Image::Pixels(pixels, row) => {
                let rows = Rows {
                    pixels,
                    row,
                    width: format.width,
                    height: format.height,
                };
                if format.red_first {
                    self.scaler.fit_red_first(rows, crop, target)
                } else {
                    self.scaler.fit(rows, crop, target)
                }
            }
        };
        let Some(bgra) = bgra else {
            return;
        };
        self.frames.encode(
            Picture::Pixels {
                bgra,
                width,
                height,
            },
            region,
            changed,
        );
    }

    fn draw_imported(
        &mut self,
        held: NonNull<pw_sys::pw_buffer>,
        buffer: &Dmabuf<'_>,
        crop: Crop,
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        let plane = Plane {
            fd: buffer.fd.as_raw_fd(),
            offset: buffer.offset,
            pitch: buffer.pitch,
        };
        let imported = match self.imported.entry(held) {
            Entry::Occupied(entry) if entry.get().0 == plane => entry.into_mut(),
            entry => {
                let Some(imported) = self.frames.import(buffer) else {
                    return false;
                };
                entry.insert_entry((plane, imported)).into_mut()
            }
        };
        let size = (
            usize::try_from(self.wanted.width).unwrap_or_default(),
            usize::try_from(self.wanted.height).unwrap_or_default(),
        );
        self.frames
            .encode_imported(&imported.1, crop, size, region, changed)
    }

    fn crop(&self, format: Format) -> (Crop, Option<Region>) {
        taking::crop(
            self.wanted.region,
            self.wanted.logical,
            (f64::from(format.width), f64::from(format.height)),
        )
    }
}

pub(super) struct Pointing {
    pub(super) cursor: Cursor,
    pub(super) hand: Arc<Hand>,
    pub(super) shape: Option<u64>,
}

impl Pointing {
    fn look(&mut self, lent: &Lent<'_>, scale: f64, origin: (f64, f64)) {
        let Some(found) = lent.cursor() else {
            return;
        };
        if let Some((x, y)) = found.at {
            self.hand
                .shown((origin.0 + x / scale, origin.1 + y / scale));
        }
        if let Some(picture) = found.picture
            && let Some(rgba) = picture.straight()
        {
            let size = (picture.width, picture.height);
            let shape = self
                .cursor
                .learn_pixels(&rgba, size, picture.hotspot, scale);
            self.shape = shape.or(self.shape);
        }
        match found.at {
            Some((x, y)) => self.place((x / scale, y / scale)),
            None => drop(self.cursor.show(None)),
        }
    }

    pub(super) fn place(&self, (x, y): (f64, f64)) {
        if let Some(shape) = self.shape {
            self.cursor.show(Some(Pointer { x, y, shape }));
        }
    }
}

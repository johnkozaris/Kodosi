//! What the captures of Linux and Windows share: a thread that takes pictures, and how a picture
//! gets the part and the size that a viewer asked for.

use std::{sync::Arc, thread::JoinHandle};

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use stream::Region;
use stream_encode::Crop;
use tokio::sync::{oneshot, watch};

use crate::common::Frames;

/// A thread that takes what it is told last.
pub(crate) struct Taker<W> {
    pub(crate) frames: Arc<Frames>,
    wanted: watch::Sender<W>,
    thread: Option<JoinHandle<()>>,
}

impl<W: Copy + Send + Sync + 'static> Taker<W> {
    /// `open` finds the source, and `take` takes it until the frames are stopped.
    pub(crate) async fn start<T>(
        wanted: W,
        frames: Arc<Frames>,
        open: impl FnOnce(watch::Receiver<W>) -> Result<T, String> + Send + 'static,
        take: impl FnOnce(T) -> Result<(), String> + Send + 'static,
    ) -> Result<Self, String> {
        let (wanted, wants) = watch::channel(wanted);
        let (ready, started) = oneshot::channel();
        let output = Arc::clone(&frames);
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-capture".to_owned())
            .spawn(move || match open(wants) {
                Ok(opened) => {
                    drop(ready.send(Ok(())));
                    if let Err(problem) = take(opened) {
                        output.failed(problem);
                    }
                }
                Err(problem) => drop(ready.send(Err(problem))),
            })
            .map_err(|error| error.to_string())?;
        let started = started.await;
        started.unwrap_or_else(|_| Err("the capture did not start".to_owned()))?;
        Ok(Self {
            frames,
            wanted,
            thread: Some(thread),
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn wanted(&self) -> W {
        *self.wanted.borrow()
    }

    pub(crate) fn update(&self, wanted: W) {
        self.wanted.send_replace(wanted);
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn redraw(&self) {
        self.wanted.send_modify(|_| {});
    }

    pub(crate) async fn stop(mut self) {
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            drop(tokio::task::spawn_blocking(move || thread.join()).await);
        }
    }
}

impl<W> Drop for Taker<W> {
    fn drop(&mut self) {
        self.frames.revoke();
    }
}

/// What it wants now, if that is new.
pub(crate) fn news<W: Copy>(wants: &mut watch::Receiver<W>) -> Option<W> {
    let changed = wants.has_changed().unwrap_or_default();
    changed.then(|| *wants.borrow_and_update())
}

/// The part of a source that a viewer sees, in its pixels, and nothing for the region when that
/// is all of it.
pub(crate) fn crop(
    region: Option<Region>,
    points: (f64, f64),
    pixels: (f64, f64),
) -> (Crop, Option<Region>) {
    const WHOLE: f64 = 0.5;

    let (width, height) = pixels;
    let whole = Crop {
        left: 0.0,
        top: 0.0,
        width,
        height,
    };
    let Some(region) = region else {
        return (whole, None);
    };
    let (across, down) = (width / points.0.max(1.0), height / points.1.max(1.0));
    let left = (region.x * across).clamp(0.0, width - 1.0);
    let top = (region.y * down).clamp(0.0, height - 1.0);
    let crop = Crop {
        left,
        top,
        width: (region.width * across).clamp(1.0, width - left),
        height: (region.height * down).clamp(1.0, height - top),
    };
    let shows_all = crop.left < WHOLE
        && crop.top < WHOLE
        && (crop.width - width).abs() < WHOLE
        && (crop.height - height).abs() < WHOLE;
    if shows_all {
        (whole, None)
    } else {
        (crop, Some(region))
    }
}

/// Four bytes to a pixel, in rows that can be longer than the picture.
#[derive(Clone, Copy)]
pub(crate) struct Rows<'a> {
    pub(crate) pixels: &'a [u8],
    pub(crate) row: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Default)]
pub(crate) struct Scaler {
    resizer: Resizer,
    scaled: Vec<u8>,
}

impl Scaler {
    pub(crate) fn fit<'a>(
        &'a mut self,
        rows: Rows<'a>,
        crop: Crop,
        size: (u32, u32),
    ) -> Option<&'a [u8]> {
        let near = |one: f64, other: u32| (one - f64::from(other)).abs() < f64::EPSILON;
        let untouched = (rows.width, rows.height) == size
            && rows.row == rows.width
            && near(crop.left, 0)
            && near(crop.top, 0)
            && near(crop.width, rows.width)
            && near(crop.height, rows.height);
        if untouched {
            return Some(rows.pixels);
        }
        let source = ImageRef::new(rows.row, rows.height, rows.pixels, PixelType::U8x4).ok()?;
        let scaled = Self::sized(&mut self.scaled, size);
        let mut target = Image::from_slice_u8(size.0, size.1, scaled, PixelType::U8x4).ok()?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
            .crop(crop.left, crop.top, crop.width, crop.height)
            .use_alpha(false);
        self.resizer.resize(&source, &mut target, &options).ok()?;
        Some(&self.scaled)
    }

    fn sized(scaled: &mut Vec<u8>, (width, height): (u32, u32)) -> &mut [u8] {
        scaled.resize(width as usize * height as usize * 4, 0);
        scaled
    }

    /// Turns pixels whose red comes first into BGRA.
    #[cfg(target_os = "linux")]
    pub(crate) fn fit_red_first(
        &mut self,
        rows: Rows<'_>,
        crop: Crop,
        size: (u32, u32),
    ) -> Option<&[u8]> {
        let fitted = self.fit(rows, crop, size)?;
        if std::ptr::eq(fitted.as_ptr(), rows.pixels.as_ptr()) {
            self.scaled.clear();
            self.scaled.extend_from_slice(rows.pixels);
        }
        for pixel in self.scaled.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some(&self.scaled)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn black(&mut self, size: (u32, u32)) -> &[u8] {
        self.scaled.clear();
        Self::sized(&mut self.scaled, size)
    }
}

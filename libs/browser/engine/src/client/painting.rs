//! What a page draws, on its way to the local layer and to the encoder.

use std::{os::raw::c_int, rc::Rc};

use cef::*;
#[cfg(target_os = "macos")]
use objc2_io_surface::IOSurfaceRef;
use stream_encode::Picture;

use super::id_of;
use crate::engine::{Painting, Shared};

const SCREEN_WIDTH: u32 = 1920;
const SCREEN_HEIGHT: u32 = 1080;
const MENU_BAR: c_int = 25;

pub(super) fn handler(shared: Rc<Shared>) -> RenderHandler {
    RenderHandlerBuilder::new(shared)
}

wrap_render_handler! {
    struct RenderHandlerBuilder {
        shared: Rc<Shared>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let size = self.shared.size.get();
                rect.width = c_int::try_from(size.width).unwrap_or(c_int::MAX);
                rect.height = c_int::try_from(size.height).unwrap_or(c_int::MAX);
            }
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> c_int {
            let Some(info) = info else { return 0 };
            let size = self.shared.size.get();
            let width = c_int::try_from(size.width.max(SCREEN_WIDTH)).unwrap_or(c_int::MAX);
            let height = c_int::try_from(size.height.max(SCREEN_HEIGHT)).unwrap_or(c_int::MAX);
            info.device_scale_factor = size.scale;
            info.depth = 24;
            info.depth_per_component = 8;
            info.rect = Rect { x: 0, y: 0, width, height };
            info.available_rect = Rect {
                x: 0,
                y: MENU_BAR,
                width,
                height: height - MENU_BAR,
            };
            1
        }

        fn on_paint(
            &self,
            browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            let (Some(tab), Ok(width), Ok(height)) = (id_of(browser), usize::try_from(width), usize::try_from(height)) else {
                return;
            };
            if type_ != PaintElementType::VIEW {
                return;
            }
            let length = width.checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4))
                .filter(|length| (1..=isize::MAX as usize).contains(length));
            let Some(length) = length.filter(|_| !buffer.is_null()
                && self.shared.takes(tab, width, height, Painting::Memory)) else {
                missed_paint(&self.shared, tab);
                return;
            };
            // SAFETY: CEF supplies the complete BGRA image for the duration of this callback.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, length) };
            let mut layer = self.shared.layer.borrow_mut();
            let layer = layer.as_mut().filter(|layer| layer.tab == Some(tab));
            #[cfg(target_os = "macos")]
            let local = layer.and_then(|layer| {
                layer.draw_pixels(pixels, width, height, self.shared.size.get(), dirty_rects)
            });
            #[cfg(not(target_os = "macos"))]
            if let Some(layer) = layer {
                let area = damage(dirty_rects, width, height);
                layer.draw_pixels(pixels, width, height, area.top..area.bottom);
            }
            let mut capture = self.shared.capture.borrow_mut();
            if let Some(capture) = capture.as_mut().filter(|capture| capture.tab == tab) {
                let changed = changed(dirty_rects, &self.shared);
                let picture = Picture::Pixels { bgra: pixels, width, height };
                #[cfg(target_os = "macos")]
                let picture = local.unwrap_or(picture);
                capture.encoder.encode(picture, None, changed);
            }
        }

        fn on_accelerated_paint(
            &self,
            browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            let Some(tab) = id_of(browser) else {
                return;
            };
            if type_ != PaintElementType::VIEW {
                return;
            }
            #[cfg(target_os = "macos")]
            {
                let Some(info) = info else {
                    missed_paint(&self.shared, tab);
                    return;
                };
                let surface = info.shared_texture_io_surface;
                // SAFETY: the IOSurface belongs to CEF for the duration of this callback.
                let Some(surface) = (unsafe { surface.cast::<IOSurfaceRef>().as_ref() }) else {
                    missed_paint(&self.shared, tab);
                    return;
                };
                let (width, height) = (surface.width(), surface.height());
                if !self.shared.takes(tab, width, height, Painting::Surface) {
                    missed_paint(&self.shared, tab);
                    return;
                }
                let mut layer = self.shared.layer.borrow_mut();
                let local = layer.as_mut()
                    .filter(|layer| layer.tab == Some(tab))
                    .and_then(|layer| {
                        layer.draw_surface(surface, self.shared.size.get(), dirty_rects)
                    });
                let mut capture = self.shared.capture.borrow_mut();
                if let Some(capture) = capture.as_mut().filter(|capture| capture.tab == tab) {
                    let changed = changed(dirty_rects, &self.shared);
                    // Only our local copy may outlive the callback. With no copy the encoder
                    // must finish reading the original surface before returning.
                    let picture = local.unwrap_or(Picture::Surface(surface));
                    capture.encoder.encode(picture, None, changed);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (tab, info, dirty_rects);
        }
    }
}

fn missed_paint(shared: &Shared, tab: i64) {
    if let Some(layer) = shared
        .layer
        .borrow_mut()
        .as_mut()
        .filter(|layer| layer.tab == Some(tab))
    {
        layer.invalidate();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    pub(crate) left: usize,
    pub(crate) top: usize,
    pub(crate) right: usize,
    pub(crate) bottom: usize,
}

impl Damage {
    pub(crate) fn full(width: usize, height: usize) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }

    pub(crate) fn include(&mut self, next: Self) {
        if self.right == 0 {
            *self = next;
            return;
        }
        self.left = self.left.min(next.left);
        self.top = self.top.min(next.top);
        self.right = self.right.max(next.right);
        self.bottom = self.bottom.max(next.bottom);
    }
}

pub(crate) fn damage(rects: Option<&[Rect]>, width: usize, height: usize) -> Damage {
    let mut area = Damage::default();
    for rect in rects.unwrap_or_default() {
        let (Ok(left), Ok(top), Ok(w), Ok(h)) = (
            usize::try_from(rect.x),
            usize::try_from(rect.y),
            usize::try_from(rect.width),
            usize::try_from(rect.height),
        ) else {
            return Damage::full(width, height);
        };
        let right = left.saturating_add(w);
        let bottom = top.saturating_add(h);
        if w == 0 || h == 0 || right > width || bottom > height {
            return Damage::full(width, height);
        }
        area.include(Damage {
            left,
            top,
            right,
            bottom,
        });
    }
    if area.right == 0 {
        Damage::full(width, height)
    } else {
        area
    }
}

fn changed(dirty_rects: Option<&[Rect]>, shared: &Shared) -> f64 {
    let size = shared.size.get();
    let pixels = |points: u32| f64::from(points) * f64::from(size.scale);
    let page = pixels(size.width) * pixels(size.height);
    let changed = dirty_rects.map_or(page, |rects| {
        rects
            .iter()
            .map(|rect| f64::from(rect.width.max(0)) * f64::from(rect.height.max(0)))
            .sum()
    });
    (changed / page.max(1.0)).min(1.0)
}

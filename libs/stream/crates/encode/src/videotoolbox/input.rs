//! A picture on its way to the encoder, and how long the one who made it must keep it.

use objc2_core_foundation::{CFRetained, Type};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetIOSurface, CVPixelBufferGetWidth,
};
use objc2_io_surface::IOSurfaceRef;
use stream::Region;

use super::{Gate, convert::Converter};
use crate::{Picture, detail};

pub(super) struct Buffer {
    pub(super) picture: CFRetained<CVPixelBuffer>,
    pub(super) region: Option<Region>,
    pub(super) ticket: Option<detail::Ticket>,
}

// SAFETY: Core Video retains buffers atomically, and nothing writes a picture the encoder has.
unsafe impl Send for Buffer {}

pub(crate) struct Lease(CFRetained<IOSurfaceRef>);

impl Lease {
    pub(super) fn new(surface: &IOSurfaceRef) -> Self {
        let retained = surface.retain();
        retained.increment_use_count();
        Self(retained)
    }
}

impl Clone for Lease {
    fn clone(&self) -> Self {
        Self::new(&self.0)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.0.decrement_use_count();
    }
}

#[derive(Clone)]
pub(crate) enum Original {
    Screen(CFRetained<CVPixelBuffer>),
    Browser(Lease),
}

// SAFETY: ScreenCaptureKit retains immutable pictures. The browser pool
// cannot reuse a surface until every lease releases its use count.
unsafe impl Send for Original {}

impl Original {
    pub(crate) fn surface(&self) -> Option<CFRetained<IOSurfaceRef>> {
        match self {
            Self::Screen(buffer) => CVPixelBufferGetIOSurface(Some(buffer)),
            Self::Browser(surface) => Some(surface.0.clone()),
        }
    }
}

pub(super) enum Input {
    Ready(Buffer),
    Original(Original, Option<Region>, f64),
}

impl Buffer {
    pub(super) fn size(&self) -> (usize, usize) {
        (
            CVPixelBufferGetWidth(&self.picture),
            CVPixelBufferGetHeight(&self.picture),
        )
    }
}

pub(super) fn even_size(surface: &IOSurfaceRef) -> (usize, usize) {
    (surface.width() & !1, surface.height() & !1)
}

impl Input {
    pub(super) fn size(&self) -> (usize, usize) {
        match self {
            Self::Ready(buffer) => buffer.size(),
            Self::Original(Original::Screen(buffer), ..) => (
                CVPixelBufferGetWidth(buffer) & !1,
                CVPixelBufferGetHeight(buffer) & !1,
            ),
            Self::Original(Original::Browser(surface), ..) => even_size(&surface.0),
        }
    }

    pub(super) fn prepare(
        self,
        converter: &mut Option<Converter>,
        gate: &Gate,
        can_skip: bool,
    ) -> Result<Option<Buffer>, String> {
        let (width, height) = self.size();
        match self {
            Self::Ready(buffer) => Ok(Some(buffer)),
            Self::Original(original, region, changed) => objc2::rc::autoreleasepool(|_| {
                let surface = original.surface().ok_or("no capture surface")?;
                let previous = gate.detail().reference();
                let reference = previous
                    .as_ref()
                    .and_then(Original::surface)
                    .filter(|surface| even_size(surface) == (width, height));
                let converter = converter_for(converter)?;
                let tracking = converter.tracking();
                let (picture, mask) =
                    converter.capture(&surface, width, height, reference.as_deref())?;
                let layer = gate.detail();
                // A borrowed CEF picture has to be copied before its paint
                // callback returns. Do not replace that newer copy here.
                if matches!(gate.lock().picture, Some(Input::Ready(_))) {
                    return Ok(None);
                }
                if can_skip
                    && mask.is_some_and(|blocks| blocks.iter().all(|&v| v == 0))
                    && layer.unchanged((width, height), region, None)
                {
                    return Ok(None);
                }
                let ticket = if tracking && (reference.is_none() || mask.is_some()) {
                    layer.captured(original, (width, height), region, changed, mask)
                } else {
                    layer.capture(Picture::Surface(&surface), region, changed)
                };
                Ok(Some(Buffer {
                    picture,
                    region,
                    ticket,
                }))
            }),
        }
    }
}

pub(super) fn converter_for(slot: &mut Option<Converter>) -> Result<&mut Converter, String> {
    if let Some(converter) = slot {
        return Ok(converter);
    }
    Ok(slot.insert(Converter::new()?))
}

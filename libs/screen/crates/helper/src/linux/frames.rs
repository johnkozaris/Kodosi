use stream::Region;
use stream_encode::{Crop, Dmabuf, Imported};

use crate::common::Frames;

pub(super) const LARGEST_POINTER: u16 = 256;

pub(super) fn unpremultiplied(color: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let straight = u16::from(color) * 255 / u16::from(alpha);
    u8::try_from(straight).unwrap_or(u8::MAX)
}

impl Frames {
    pub(super) fn imports(&self) -> bool {
        self.lock().encoder.imports()
    }

    pub(super) fn import(&self, buffer: &Dmabuf<'_>) -> Option<Imported> {
        self.lock().encoder.import(buffer)
    }

    pub(super) fn encode_imported(
        &self,
        frame: &Imported,
        crop: Crop,
        size: (usize, usize),
        region: Option<Region>,
        changed: f64,
    ) -> bool {
        self.lock()
            .encoder
            .encode_imported(frame, crop, size, region, changed)
    }
}

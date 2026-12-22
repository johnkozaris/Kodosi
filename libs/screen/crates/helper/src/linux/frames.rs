use stream::Region;
use stream_encode::{Crop, Dmabuf, Imported};

use crate::common::Frames;

pub(super) const LARGEST_POINTER: u16 = 256;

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

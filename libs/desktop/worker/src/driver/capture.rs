//! A picture of the window, by which a person's or an agent's click can be placed.

use std::time::{Duration, Instant};

use base64::{
    Engine as _,
    engine::{Simd, general_purpose::PAD},
};
use cua_driver_sdk::ImageContent;
use desktop::{Failure, Image, MAX_REPLY, Rect};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::controls::rect;

pub(super) const IMAGE_EDGE: u32 = 2048;
const LIFE: Duration = Duration::from_secs(30);

pub(super) struct Capture {
    pub(super) view: String,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) id: String,
    bounds: Rect,
    at: Instant,
    digest: [u8; 32],
}

impl Capture {
    /// Reads the one picture of an answer. A picture that is taken to check an `earlier` one is as old as that one.
    pub(super) fn read(
        body: &Value,
        mut images: Vec<ImageContent>,
        view: &str,
        earlier: Option<&Self>,
    ) -> Result<(Self, Image), Failure> {
        if images.len() != 1 {
            return Err(Failure::Refused);
        }
        let picture = images.pop().ok_or(Failure::Unsupported)?;
        if picture.data_base64.len() > MAX_REPLY / 2 || picture.mime_type != "image/png" {
            return Err(Failure::Refused);
        }
        let dimension = |name: &str| {
            body[name]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=IMAGE_EDGE).contains(n))
                .ok_or(Failure::Unsupported)
        };
        let width = dimension("screenshot_width")?;
        let height = dimension("screenshot_height")?;
        let bytes = Simd::standard(PAD)
            .decode(&picture.data_base64)
            .map_err(|_| Failure::Refused)?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            || bytes.get(16..20) != Some(&width.to_be_bytes())
            || bytes.get(20..24) != Some(&height.to_be_bytes())
            || !bytes.ends_with(b"\0\0\0\0IEND\xaeB`\x82")
        {
            return Err(Failure::Refused);
        }
        let bounds = rect(&body["window_bounds"]).ok_or(Failure::Unsupported)?;
        let id = body["capture_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or(Failure::Unsupported)?;
        let capture = Self {
            view: view.to_owned(),
            width,
            height,
            bounds,
            id: id.to_owned(),
            at: earlier.map_or_else(Instant::now, |earlier| earlier.at),
            digest: Sha256::digest(bytes).into(),
        };
        let image = Image {
            width,
            height,
            mime: picture.mime_type,
            data: picture.data_base64,
        };
        Ok((capture, image))
    }

    pub(super) fn is_old(&self) -> bool {
        self.at.elapsed() > LIFE
    }

    pub(super) fn matches(&self, fresh: &Self) -> bool {
        self.view == fresh.view
            && !self.is_old()
            && self.width == fresh.width
            && self.height == fresh.height
            && self.bounds == fresh.bounds
            && self.digest == fresh.digest
    }
}

/// Whether the answer shows all of the window, as it is now.
pub(super) fn is_whole(body: &Value) -> bool {
    !(body["screenshot_composited"] == true
        || body["screenshot_frame_valid"] == false
        || body["screenshot_file_path"].is_string()
        || body["frame_suppressed"] == true
        || body["truncated"] == true
        || body["observations_truncated"] == true
        || body["truncation_reason"].is_string()
        || body["on_current_space"] == false)
}

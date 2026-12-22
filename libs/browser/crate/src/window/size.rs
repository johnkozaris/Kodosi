use std::time::Duration;

use stream::Size;

use super::{Event, Live};
use crate::link::ToEngine;

const ANSWER_LIMIT: Duration = Duration::from_secs(1);

const SIZES: std::ops::RangeInclusive<u32> = 100..=4096;

const NARROWEST: u32 = 500;

const MOST_PICTURE: (u16, u16) = if cfg!(target_os = "macos") {
    (4096, 2304)
} else {
    (3840, 2160)
};

impl Live {
    pub(super) fn keep_size(&mut self, viewer: &str, size: Size) {
        if let Some(seat) = self.seats.get_mut(viewer) {
            seat.size = Some(size);
        }
        self.follow();
    }

    pub(super) fn follow(&mut self) {
        if self.answering {
            return;
        }
        let Some(size) = self
            .control
            .as_ref()
            .filter(|_| !self.device.dragging())
            .and_then(|control| self.seats.get(&control.viewer))
            .and_then(|seat| seat.size)
            .and_then(|size| fitted(size, self.seats.values().filter_map(|seat| seat.size)))
        else {
            return;
        };
        if size == self.size {
            return;
        }
        if let Some(answer) = self.answer.take() {
            self.answering = true;
            let events = self.events.clone();
            tokio::spawn(async move {
                drop(tokio::time::timeout(ANSWER_LIMIT, answer.wait()).await);
                if let Some(events) = events.upgrade() {
                    drop(events.send(Event::Answered).await);
                }
            });
            return;
        }
        self.resize(size);
    }

    fn resize(&mut self, size: Size) {
        if self.configure(ToEngine::Resize {
            window: self.id,
            size,
        }) {
            self.flow.invalidate_picture();
            self.size = size;
            self.state.width = size.width;
            self.state.height = size.height;
            self.publish();
        }
    }
}

fn fitted(size: Size, views: impl IntoIterator<Item = Size>) -> Option<Size> {
    if !usable(size) {
        return None;
    }
    let width = size.width.max(NARROWEST);
    let height = (u64::from(size.height) * u64::from(width) + u64::from(size.width) / 2)
        / u64::from(size.width);
    let height = u32::try_from(height).map_or(*SIZES.end(), |height| height.min(*SIZES.end()));
    let scale = size.scale * f32::from(u16::try_from(size.width).ok()?)
        / f32::from(u16::try_from(width).ok()?);
    let scale = views
        .into_iter()
        .filter_map(|view| shown(view, width, height))
        .fold(scale.clamp(1.0, 4.0), f32::max)
        .min(4.0);
    encodable(
        Size {
            width,
            height,
            scale,
        },
        MOST_PICTURE,
    )
}

fn usable(size: Size) -> bool {
    SIZES.contains(&size.width) && SIZES.contains(&size.height) && size.scale > 0.0
}

pub(super) fn shown(view: Size, width: u32, height: u32) -> Option<f32> {
    if !usable(view) {
        return None;
    }
    let side = |points: u32| u16::try_from(points).ok().map(f32::from);
    let fit = f32::min(
        side(view.width)? / side(width)?,
        side(view.height)? / side(height)?,
    );
    Some(fit * view.scale)
}

pub(super) fn encodable(size: Size, (most_long, most_short): (u16, u16)) -> Option<Size> {
    let tall = size.height > size.width;
    let (long, short) = if tall {
        (size.height, size.width)
    } else {
        (size.width, size.height)
    };
    let (longest, shortest) = (u32::from(most_long), u32::from(most_short));
    if long > longest || short > shortest {
        let (long, short) = if long * shortest >= short * longest {
            (longest, short * longest / long)
        } else {
            (long * shortest / short, shortest)
        };
        let (width, height) = if tall { (short, long) } else { (long, short) };
        return Some(Size {
            width: width.max(NARROWEST),
            height,
            scale: 1.0,
        });
    }
    let (long, short) = (
        f32::from(u16::try_from(long).ok()?),
        f32::from(u16::try_from(short).ok()?),
    );
    let (longest, shortest) = (f32::from(most_long), f32::from(most_short));
    let fits = |scale: f32| (long * scale).ceil() <= longest && (short * scale).ceil() <= shortest;
    let mut scale = size.scale.min(longest / long).min(shortest / short);
    while !fits(scale) {
        scale = scale.next_down();
    }
    Some(Size { scale, ..size })
}

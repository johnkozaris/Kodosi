use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec};
use screen::link::{Pointer, WindowId};
use stream::Region;
use stream_encode::{Crop, Picture};
use tokio::sync::{mpsc, watch};
use x11rb::{
    connection::Connection as _,
    protocol::{
        Event as Happened,
        screensaver::ConnectionExt as _,
        xfixes::ConnectionExt as _,
        xproto::{ConnectionExt as _, Window},
    },
    rust_connection::RustConnection,
};

use super::{
    Monitor, Server,
    picture::{Copied, Screen, within},
    problem,
};
use crate::{
    common::{Cursor, Frames},
    desktop::Event,
    linux::{
        frames::{LARGEST_POINTER, unpremultiplied},
        hand::Hand,
    },
    taking::{self, Rows, Scaler, Taker},
};

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 60);
const POINTER_EVERY: Duration = Duration::from_millis(16);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wanted {
    pub(super) monitor: Monitor,
    pub(super) window: Option<WindowId>,
    pub(super) region: Option<Region>,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) struct Capture(Taker<Wanted>);

impl Capture {
    pub(super) async fn start(
        server: Server,
        wanted: Wanted,
        frames: Arc<Frames>,
        cursor: Cursor,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
    ) -> Result<Self, String> {
        let output = Arc::clone(&frames);
        let open = move |wants| {
            let screen = Screen::open(server, &events, wanted)?;
            Taking::new(screen, wanted, wants)
        };
        let take = move |taking: Taking| {
            let pointing = Pointing {
                cursor,
                hand,
                shape: None,
            };
            taking.run(&output, pointing)
        };
        Taker::start(wanted, frames, open, take).await.map(Self)
    }

    pub(super) fn frames(&self) -> &Arc<Frames> {
        &self.0.frames
    }

    pub(super) fn window(&self) -> Option<WindowId> {
        self.0.wanted().window
    }

    /// Says whether it can: the picture of a window has one size.
    pub(super) fn update(&self, wanted: Wanted) -> bool {
        let current = self.0.wanted();
        let goes_on = current.window == wanted.window
            && (wanted.window.is_none() || current.monitor == wanted.monitor);
        if goes_on {
            self.0.update(wanted);
        }
        goes_on
    }

    pub(super) fn redraw(&self) {
        self.0.redraw();
    }

    pub(super) async fn stop(self) {
        self.0.stop().await;
    }
}

struct Taking {
    screen: Screen,
    copied: Copied,
    wants: watch::Receiver<Wanted>,
    wanted: Wanted,
    scaler: Scaler,
    damaged: bool,
    changed: f64,
    waiting: bool,
    encoded_at: Option<Instant>,
}

impl Taking {
    fn new(screen: Screen, wanted: Wanted, wants: watch::Receiver<Wanted>) -> Result<Self, String> {
        let copied = Copied::new(&screen, wanted.monitor)?;
        Ok(Self {
            screen,
            copied,
            wants,
            wanted,
            scaler: Scaler::default(),
            damaged: false,
            changed: 1.0,
            waiting: true,
            encoded_at: None,
        })
    }

    fn run(mut self, frames: &Frames, mut pointing: Pointing) -> Result<(), String> {
        if self.wanted.window.is_none() && frames.showing() {
            pointing.learn(&self.screen.x);
        }
        let taken = self.take_until_stopped(frames, &mut pointing);
        self.copied.free(&self.screen.x);
        drop(self.screen.x.screensaver_suspend(0));
        drop(self.screen.x.flush());
        taken
    }

    fn take_until_stopped(
        &mut self,
        frames: &Frames,
        pointing: &mut Pointing,
    ) -> Result<(), String> {
        while !frames.stopped() {
            if !frames.showing() {
                std::thread::sleep(POINTER_EVERY);
                continue;
            }
            if let Some(wanted) = taking::news(&mut self.wants) {
                self.follow(wanted)?;
            }
            while let Some(happened) = self.screen.x.poll_for_event().map_err(problem)? {
                match happened {
                    Happened::DamageNotify(_) => self.damaged = true,
                    Happened::XfixesCursorNotify(_) => pointing.learn(&self.screen.x),
                    Happened::Error(error) => return Err(problem(format!("{error:?}"))),
                    _ => {}
                }
            }
            if self.wanted.window.is_none() {
                pointing.look(&self.screen.x, self.screen.drawable, self.wanted.monitor);
            }
            let due = self.due();
            if (self.damaged || self.waiting) && due.is_zero() {
                if self.damaged {
                    self.take()?;
                }
                if self.waiting {
                    self.encode(frames);
                }
            }
            self.screen.x.flush().map_err(problem)?;
            let wait = if self.damaged || self.waiting {
                due.min(POINTER_EVERY)
            } else {
                POINTER_EVERY
            };
            let mut fds = [PollFd::new(self.screen.x.stream(), PollFlags::IN)];
            let timeout = Timespec::try_from(wait).ok();
            let _ = rustix::event::poll(&mut fds, timeout.as_ref());
        }
        Ok(())
    }

    fn follow(&mut self, wanted: Wanted) -> Result<(), String> {
        if wanted.monitor != self.copied.monitor {
            let copied = Copied::new(&self.screen, wanted.monitor)?;
            std::mem::replace(&mut self.copied, copied).free(&self.screen.x);
        }
        self.wanted = wanted;
        self.changed = 1.0;
        self.waiting = true;
        Ok(())
    }

    fn due(&self) -> Duration {
        self.encoded_at.map_or(Duration::ZERO, |at| {
            FRAME_INTERVAL.saturating_sub(at.elapsed())
        })
    }

    fn take(&mut self) -> Result<(), String> {
        self.damaged = false;
        let changed = self.screen.damaged()?;
        self.copied.take(&self.screen, &changed)?;
        let monitor = self.wanted.monitor;
        let (shown, _) = taking::crop(self.wanted.region, monitor.size(), monitor.size());
        let area = |part: &Crop| part.width * part.height;
        let share: f64 = changed
            .iter()
            .filter_map(|rectangle| within(*rectangle, monitor))
            .filter_map(|part| {
                overlap(
                    &Crop {
                        left: f64::from(part.x - monitor.x),
                        top: f64::from(part.y - monitor.y),
                        width: f64::from(part.width),
                        height: f64::from(part.height),
                    },
                    &shown,
                )
            })
            .map(|part| area(&part))
            .sum::<f64>()
            / area(&shown).max(1.0);
        if share > 0.0 {
            self.changed = (self.changed + share).min(1.0);
            self.waiting = true;
        }
        Ok(())
    }

    fn encode(&mut self, frames: &Frames) {
        self.encoded_at = Some(Instant::now());
        let monitor = self.copied.monitor;
        let (width, height) = (u32::from(monitor.width), u32::from(monitor.height));
        let target = (self.wanted.width, self.wanted.height);
        let (crop, region) = taking::crop(self.wanted.region, monitor.size(), monitor.size());
        let rows = Rows {
            pixels: self.copied.mapping.bytes(),
            row: width,
            width,
            height,
        };
        let picture = self.scaler.fit(rows, crop, target);
        if let Some(bgra) = picture {
            frames.encode(
                Picture::Pixels {
                    bgra,
                    width: usize::try_from(target.0).unwrap_or_default(),
                    height: usize::try_from(target.1).unwrap_or_default(),
                },
                region,
                std::mem::take(&mut self.changed),
            );
            self.waiting = false;
        }
    }
}

fn overlap(one: &Crop, other: &Crop) -> Option<Crop> {
    let left = one.left.max(other.left);
    let top = one.top.max(other.top);
    let right = (one.left + one.width).min(other.left + other.width);
    let bottom = (one.top + one.height).min(other.top + other.height);
    (left < right && top < bottom).then_some(Crop {
        left,
        top,
        width: right - left,
        height: bottom - top,
    })
}

struct Pointing {
    cursor: Cursor,
    hand: Arc<Hand>,
    shape: Option<u64>,
}

impl Pointing {
    fn learn(&mut self, x: &RustConnection) {
        let Some(image) = x
            .xfixes_get_cursor_image()
            .ok()
            .and_then(|asked| asked.reply().ok())
        else {
            return;
        };
        let (width, height) = (image.width, image.height);
        self.shape = None;
        if width == 0 || height == 0 || width > LARGEST_POINTER || height > LARGEST_POINTER {
            return;
        }
        let rgba: Vec<u8> = image
            .cursor_image
            .iter()
            .flat_map(|pixel| {
                let [blue, green, red, alpha] = pixel.to_le_bytes();
                [
                    unpremultiplied(red, alpha),
                    unpremultiplied(green, alpha),
                    unpremultiplied(blue, alpha),
                    alpha,
                ]
            })
            .collect();
        let hotspot = (f64::from(image.xhot), f64::from(image.yhot));
        let size = (width.into(), height.into());
        self.shape = self.cursor.learn_pixels(&rgba, size, hotspot, 1.0);
    }

    fn look(&self, x: &RustConnection, root: Window, monitor: Monitor) {
        let Some(at) = x
            .query_pointer(root)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .filter(|at| at.same_screen)
        else {
            return;
        };
        let at = (f64::from(at.root_x), f64::from(at.root_y));
        self.hand.shown(at);
        let (left, top) = monitor.origin();
        let shape = self.shape.filter(|_| monitor.holds(at));
        self.cursor.show(shape.map(|shape| Pointer {
            x: at.0 - left,
            y: at.1 - top,
            shape,
        }));
    }
}

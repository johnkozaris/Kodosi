//! What the X server shows of a screen or window, and the copy of it in shared memory.

use std::{ffi::c_void, os::fd::OwnedFd, ptr::NonNull};

use rustix::{
    fs::MemfdFlags,
    mm::{MapFlags, ProtFlags},
};
use tokio::sync::mpsc;
use x11rb::{
    NONE,
    connection::Connection as _,
    protocol::{
        damage::{self, ConnectionExt as _},
        screensaver::ConnectionExt as _,
        shm::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _},
        xproto::{
            self, ConnectionExt as _, CreateGCAux, ImageFormat, ImageOrder, Rectangle, ScreenSaver,
            SubwindowMode, Window,
        },
    },
    rust_connection::RustConnection,
};

use super::{Monitor, Server, capture::Wanted, problem, window};
use crate::desktop::Event;

pub(super) fn check(server: Server) -> Result<(), String> {
    let (x, screen) = server
        .connect()
        .map_err(|unreached| unreached.to_string())?;
    Capturable::of(&x, screen).map(drop)
}

struct Capturable {
    root: Window,
    depth: u8,
    shared_pixmaps: bool,
}

impl Capturable {
    fn of(x: &RustConnection, screen: usize) -> Result<Self, String> {
        let setup = x.setup();
        let shown = setup
            .roots
            .get(screen)
            .ok_or("the X server has no such screen")?;
        let (root, depth) = (shown.root, shown.root_depth);
        let bits = setup
            .pixmap_formats
            .iter()
            .find(|format| format.depth == depth)
            .map(|format| format.bits_per_pixel);
        let visual = shown
            .allowed_depths
            .iter()
            .flat_map(|allowed| &allowed.visuals)
            .find(|visual| visual.visual_id == shown.root_visual);
        let blue_last = visual.is_some_and(|visual| {
            (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff_0000, 0xff00, 0xff)
        });
        if bits != Some(32) || setup.image_byte_order != ImageOrder::LSB_FIRST || !blue_last {
            return Err(
                "the X server keeps its pixels in a way that Kodosi Screen does not take"
                    .to_owned(),
            );
        }
        let memory = x
            .shm_query_version()
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        if (memory.major_version, memory.minor_version) < (1, 2) {
            return Err("the X server's MIT-SHM is older than 1.2".to_owned());
        }
        x.damage_query_version(1, 1)
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        x.xfixes_query_version(5, 0)
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        Ok(Self {
            root,
            depth,
            shared_pixmaps: memory.shared_pixmaps
                && memory.pixmap_format == u8::from(ImageFormat::Z_PIXMAP),
        })
    }
}

pub(super) struct Screen {
    pub(super) x: RustConnection,
    pub(super) drawable: xproto::Drawable,
    depth: u8,
    damage: damage::Damage,
    region: xfixes::Region,
    shared_pixmaps: bool,
}

impl Screen {
    pub(super) fn open(
        server: Server,
        events: &mpsc::UnboundedSender<Event>,
        wanted: Wanted,
    ) -> Result<Self, String> {
        let (x, screen) = server
            .connect()
            .map_err(|unreached| unreached.report(events))?;
        let Capturable {
            root,
            depth,
            shared_pixmaps,
        } = Capturable::of(&x, screen)?;
        let (drawable, depth, watched) = if let Some(target) = wanted.window {
            let (pixmap, depth) = window::pixmap(&x, target, wanted.monitor)
                .ok_or("the X server cannot isolate that window")?;
            (
                pixmap,
                depth,
                Window::try_from(target.native).map_err(problem)?,
            )
        } else {
            x.xfixes_select_cursor_input(root, xfixes::CursorNotifyMask::DISPLAY_CURSOR)
                .map_err(problem)?;
            (root, depth, root)
        };
        let damage = x.generate_id().map_err(problem)?;
        x.damage_create(damage, watched, damage::ReportLevel::NON_EMPTY)
            .map_err(problem)?
            .check()
            .map_err(problem)?;
        let region = x.generate_id().map_err(problem)?;
        x.xfixes_create_region(region, &[]).map_err(problem)?;
        drop(x.force_screen_saver(ScreenSaver::RESET));
        if x.screensaver_query_version(1, 1)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some()
        {
            drop(x.screensaver_suspend(1));
        }
        x.flush().map_err(problem)?;
        Ok(Self {
            x,
            drawable,
            depth,
            damage,
            region,
            shared_pixmaps,
        })
    }

    pub(super) fn damaged(&self) -> Result<Vec<Rectangle>, String> {
        self.x
            .damage_subtract(self.damage, NONE, self.region)
            .map_err(problem)?;
        Ok(self
            .x
            .xfixes_fetch_region(self.region)
            .map_err(problem)?
            .reply()
            .map_err(problem)?
            .rectangles)
    }
}

pub(super) struct Mapping {
    map: NonNull<c_void>,
    length: usize,
}

impl Mapping {
    fn new(memory: &OwnedFd, length: usize) -> Result<Self, String> {
        // SAFETY: the kernel picks a fresh address range, and `memory` holds `length` bytes.
        let map = unsafe {
            rustix::mm::mmap(
                std::ptr::null_mut(),
                length,
                ProtFlags::READ,
                MapFlags::SHARED,
                memory,
                0,
            )
        }
        .map_err(|error| error.to_string())?;
        Ok(Self {
            map: NonNull::new(map).ok_or("the memory did not map")?,
            length,
        })
    }

    pub(super) fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping holds `length` bytes while `self` lives.
        unsafe { std::slice::from_raw_parts(self.map.as_ptr().cast::<u8>(), self.length) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: `new` mapped these `length` bytes, and no slice of them outlives `self`.
        let _ = unsafe { rustix::mm::munmap(self.map.as_ptr(), self.length) };
    }
}

pub(super) struct Copied {
    pub(super) monitor: Monitor,
    segment: shm::Seg,
    pixmap: Option<(xproto::Pixmap, xproto::Gcontext)>,
    pub(super) mapping: Mapping,
    _memory: OwnedFd,
}

impl Copied {
    pub(super) fn new(screen: &Screen, monitor: Monitor) -> Result<Self, String> {
        let length = monitor.pixels() * 4;
        let memory = rustix::fs::memfd_create("kodosi-screen", MemfdFlags::CLOEXEC)
            .map_err(|error| error.to_string())?;
        rustix::fs::ftruncate(
            &memory,
            u64::try_from(length).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let mapping = Mapping::new(&memory, length)?;
        let x = &screen.x;
        let segment = x.generate_id().map_err(problem)?;
        let given = memory.try_clone().map_err(|error| error.to_string())?;
        x.shm_attach_fd(segment, given, false).map_err(problem)?;
        let pixmap = if screen.shared_pixmaps {
            let pixmap = x.generate_id().map_err(problem)?;
            x.shm_create_pixmap(
                pixmap,
                screen.drawable,
                monitor.width,
                monitor.height,
                screen.depth,
                segment,
                0,
            )
            .map_err(problem)?;
            let drawing = x.generate_id().map_err(problem)?;
            x.create_gc(
                drawing,
                pixmap,
                &CreateGCAux::new()
                    .subwindow_mode(SubwindowMode::INCLUDE_INFERIORS)
                    .graphics_exposures(0),
            )
            .map_err(problem)?;
            Some((pixmap, drawing))
        } else {
            None
        };
        let copied = Self {
            monitor,
            segment,
            pixmap,
            mapping,
            _memory: memory,
        };
        copied.take(
            screen,
            &[Rectangle {
                x: monitor.x,
                y: monitor.y,
                width: monitor.width,
                height: monitor.height,
            }],
        )?;
        Ok(copied)
    }

    pub(super) fn take(&self, screen: &Screen, changed: &[Rectangle]) -> Result<(), String> {
        let x = &screen.x;
        let parts: Vec<Rectangle> = changed
            .iter()
            .filter_map(|rectangle| within(*rectangle, self.monitor))
            .collect();
        if parts.is_empty() {
            return Ok(());
        }
        if let Some((pixmap, drawing)) = self.pixmap {
            for part in &parts {
                x.copy_area(
                    screen.drawable,
                    pixmap,
                    drawing,
                    part.x,
                    part.y,
                    part.x - self.monitor.x,
                    part.y - self.monitor.y,
                    part.width,
                    part.height,
                )
                .map_err(problem)?;
            }
            x.get_input_focus()
                .map_err(problem)?
                .reply()
                .map_err(problem)?;
            return Ok(());
        }
        let top = parts.iter().map(|part| part.y).min().unwrap_or_default();
        let bottom = parts
            .iter()
            .map(|part| i32::from(part.y) + i32::from(part.height))
            .max()
            .unwrap_or_default();
        let rows = u16::try_from(bottom - i32::from(top)).map_err(|error| error.to_string())?;
        let offset = u32::try_from(
            usize::try_from(top - self.monitor.y).map_err(|error| error.to_string())?
                * usize::from(self.monitor.width)
                * 4,
        )
        .map_err(|error| error.to_string())?;
        x.shm_get_image(
            screen.drawable,
            self.monitor.x,
            top,
            self.monitor.width,
            rows,
            u32::MAX,
            ImageFormat::Z_PIXMAP.into(),
            self.segment,
            offset,
        )
        .map_err(problem)?
        .reply()
        .map_err(problem)?;
        Ok(())
    }

    pub(super) fn free(&self, x: &RustConnection) {
        if let Some((pixmap, drawing)) = self.pixmap {
            drop(x.free_gc(drawing));
            drop(x.free_pixmap(pixmap));
        }
        drop(x.shm_detach(self.segment));
    }
}

pub(super) fn within(changed: Rectangle, monitor: Monitor) -> Option<Rectangle> {
    let left = i32::from(changed.x).max(i32::from(monitor.x));
    let top = i32::from(changed.y).max(i32::from(monitor.y));
    let right = (i32::from(changed.x) + i32::from(changed.width))
        .min(i32::from(monitor.x) + i32::from(monitor.width));
    let bottom = (i32::from(changed.y) + i32::from(changed.height))
        .min(i32::from(monitor.y) + i32::from(monitor.height));
    Some(Rectangle {
        x: i16::try_from(left).ok()?,
        y: i16::try_from(top).ok()?,
        width: u16::try_from(right - left)
            .ok()
            .filter(|width| *width > 0)?,
        height: u16::try_from(bottom - top)
            .ok()
            .filter(|height| *height > 0)?,
    })
}

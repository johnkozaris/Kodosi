//! What the pages of one window share: their size, and who takes their pictures and sound.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use stream::Size;
use stream_encode::Encoder;

#[cfg(target_os = "macos")]
use super::with;
use super::{later, repaint};
use crate::layer::Layer;

const REPAINT_MS: i64 = 33;

pub(crate) struct Shared {
    pub size: Cell<Size>,
    pub sound: crate::sound::Output,
    pub(super) settling: Cell<Option<Settling>>,
    pub capture: RefCell<Option<Capture>>,
    pub layer: RefCell<Option<Layer>>,
}

pub(crate) struct Capture {
    pub tab: i64,
    pub encoder: Encoder,
}

#[derive(Clone, Copy)]
pub(super) struct Settling {
    pub(super) started: Instant,
    pub(super) phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Waiting,
    Preview(i64),
    Drawn,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Painting {
    Memory,
    #[cfg(target_os = "macos")]
    Surface,
}

impl Shared {
    pub(super) fn new(size: Size) -> Rc<Self> {
        Rc::new(Self {
            size: Cell::new(size),
            sound: Default::default(),
            settling: Cell::default(),
            capture: RefCell::default(),
            layer: RefCell::default(),
        })
    }

    pub(super) fn seen(&self) -> bool {
        self.layer
            .borrow()
            .as_ref()
            .is_some_and(|layer| layer.tab.is_some())
            || self.capture.borrow().is_some()
    }

    pub(super) fn displays(&self, tab: i64) -> bool {
        self.capture
            .borrow()
            .as_ref()
            .is_some_and(|capture| capture.tab == tab)
            || self
                .layer
                .borrow()
                .as_ref()
                .is_some_and(|layer| layer.tab == Some(tab))
    }

    pub(super) fn resize(&self, size: Size, started: Instant) -> bool {
        if self.size.replace(size) == size {
            return false;
        }
        self.settling.set(Some(Settling {
            started,
            phase: Phase::Waiting,
        }));
        true
    }

    pub(crate) fn takes(&self, tab: i64, width: usize, height: usize, painting: Painting) -> bool {
        let Some(mut settling) = self.settling.get() else {
            return true;
        };
        if !drawn_at(self.size.get(), width, height) {
            return false;
        }
        if settling.phase == Phase::Drawn {
            return true;
        }
        if !self.displays(tab) {
            return false;
        }
        settling.phase = settling.next(tab, painting);
        self.settling.set(Some(settling));
        if settling.phase == Phase::Preview(tab) {
            later(REPAINT_MS, move || {
                repaint(|engine| {
                    let known = engine.tabs.get(&tab)?;
                    let window = engine.windows.get(&known.window)?;
                    let now = window.shared.settling.get()?;
                    let waits = (now.started, now.phase) == (settling.started, Phase::Preview(tab))
                        && window.focus.active == Some(tab)
                        && window.shared.displays(tab);
                    waits.then(|| known.browser.clone())
                });
            });
            return false;
        }
        true
    }

    pub(super) fn waits_for_page(&self) -> bool {
        self.settling
            .get()
            .is_some_and(|settling| settling.phase != Phase::Drawn)
    }

    pub(super) fn finish_resize(&self, started: Instant) -> bool {
        let Some(current) = self.settling.get().filter(|state| state.started == started) else {
            return false;
        };
        self.settling.set(None);
        current.phase != Phase::Drawn
    }
}

impl Settling {
    fn next(self, tab: i64, painting: Painting) -> Phase {
        if painting == Painting::Memory
            && self.phase != Phase::Preview(tab)
            && self.phase != Phase::Drawn
        {
            Phase::Preview(tab)
        } else {
            Phase::Drawn
        }
    }
}

pub(crate) fn drawn_at(size: Size, width: usize, height: usize) -> bool {
    // CEF uses gfx::ScaleToCeiledSize with single-precision multiplication.
    // Widening 1.1f before multiplying by 1000 would expect 1101, not 1100.
    let pixels = |points: u32| (points as f32 * size.scale).ceil() as usize;
    (width, height) == (pixels(size.width), pixels(size.height))
}

#[cfg(target_os = "macos")]
pub(crate) fn redraw(window: i64, delay: i64) -> bool {
    later(delay, move || {
        repaint(|engine| {
            let shared = engine.shared_of(window)?;
            let tab = shared.layer.borrow_mut().as_mut()?.take_redraw()?;
            engine.browser_of(tab)
        });
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn look_at_stills(window: i64, delay: i64) {
    later(delay, move || {
        with(|engine| {
            let shared = engine.shared_of(window)?;
            shared.layer.borrow_mut().as_mut()?.looked();
            Some(())
        });
    });
}

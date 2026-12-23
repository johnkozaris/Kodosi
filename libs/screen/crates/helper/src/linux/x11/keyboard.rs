//! Which key of the X server types what.

use x11rb::{
    connection::Connection as _, protocol::xproto::ConnectionExt as _,
    rust_connection::RustConnection,
};
use xkeysym::Keysym;

use super::problem;
use crate::linux::typing::Stroke;

/// Where a key keeps its characters, and whether Shift and the third level lead there.
const LEVELS: [(usize, bool, bool); 4] = [
    (0, false, false),
    (1, true, false),
    (4, false, true),
    (5, true, true),
];

pub(super) struct Keyboard {
    first: u8,
    per: usize,
    keysyms: Vec<u32>,
    spares: Vec<u8>,
    next_spare: usize,
    lent: Vec<u8>,
}

impl Keyboard {
    pub(super) fn read(x: &RustConnection) -> Result<Self, String> {
        let setup = x.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let mapping = x
            .get_keyboard_mapping(first, last.saturating_sub(first).saturating_add(1))
            .map_err(problem)?
            .reply()
            .map_err(problem)?;
        let per = usize::from(mapping.keysyms_per_keycode).max(1);
        let spares = mapping
            .keysyms
            .chunks(per)
            .zip(first..=last)
            .filter(|(keysyms, _)| keysyms.iter().all(|keysym| *keysym == 0))
            .map(|(_, key)| key)
            .collect();
        Ok(Self {
            first,
            per,
            keysyms: mapping.keysyms,
            spares,
            next_spare: 0,
            lent: Vec::new(),
        })
    }

    pub(super) fn reread(&mut self, x: &RustConnection) {
        if let Ok(mut read) = Self::read(x) {
            read.spares.retain(|spare| !self.lent.contains(spare));
            read.spares.extend(self.lent.iter().copied());
            read.lent = std::mem::take(&mut self.lent);
            read.next_spare = self.next_spare;
            *self = read;
        }
    }

    pub(super) fn find(&self, keysym: Keysym) -> Option<Stroke> {
        let keysym = keysym.raw();
        if keysym == 0 {
            return None;
        }
        LEVELS.into_iter().find_map(|(level, shift, third)| {
            let mut keys = self.keysyms.chunks(self.per);
            let place = keys.position(|keysyms| keysyms.get(level) == Some(&keysym))?;
            Some(Stroke {
                key: u32::from(self.first) + u32::try_from(place).ok()?,
                shift,
                third,
            })
        })
    }

    pub(super) fn key(&self, keysym: Keysym) -> Option<u32> {
        self.find(keysym).map(|stroke| stroke.key).or_else(|| {
            let mut keys = self.keysyms.chunks(self.per);
            let place = keys.position(|keysyms| keysyms.contains(&keysym.raw()))?;
            Some(u32::from(self.first) + u32::try_from(place).ok()?)
        })
    }

    pub(super) fn third(&self) -> Option<u32> {
        self.key(Keysym::ISO_Level3_Shift)
            .or_else(|| self.key(Keysym::Mode_switch))
    }

    pub(super) fn lend(&mut self, x: &RustConnection, keysym: Keysym) -> Option<Stroke> {
        if self.spares.is_empty() {
            return None;
        }
        let spare = self.spares[self.next_spare % self.spares.len()];
        self.next_spare = self.next_spare.wrapping_add(1);
        let keysyms = vec![keysym.raw(); self.per];
        drop(x.change_keyboard_mapping(1, spare, u8::try_from(self.per).ok()?, &keysyms));
        let at = usize::from(spare.checked_sub(self.first)?) * self.per;
        self.keysyms
            .get_mut(at..at + self.per)?
            .copy_from_slice(&keysyms);
        if !self.lent.contains(&spare) {
            self.lent.push(spare);
        }
        Some(Stroke {
            key: spare.into(),
            shift: false,
            third: false,
        })
    }

    pub(super) fn give_back(&mut self, x: &RustConnection) {
        let Ok(per) = u8::try_from(self.per) else {
            return;
        };
        let empty = vec![0; self.per];
        for spare in self.lent.drain(..) {
            drop(x.change_keyboard_mapping(1, spare, per, &empty));
        }
    }
}

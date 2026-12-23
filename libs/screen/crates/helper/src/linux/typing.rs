//! How keys and buttons are held and let go, over libei and over X11 alike.

use std::collections::HashMap;

use stream::viewer::{
    Input, KeyAction, MouseAction, MouseButton,
    modifier::{ALT, CONTROL, META, SHIFT},
};

use crate::common::{is_modifier, single, typed};

const MODIFIERS: [(u8, [&str; 2]); 4] = [
    (SHIFT, ["ShiftLeft", "ShiftRight"]),
    (CONTROL, ["ControlLeft", "ControlRight"]),
    (ALT, ["AltLeft", "AltRight"]),
    (META, ["MetaLeft", "MetaRight"]),
];

/// The key that writes a character in the layout of the desktop, and what it needs with it.
#[derive(Clone, Copy)]
pub(super) struct Stroke {
    pub(super) key: u32,
    pub(super) shift: bool,
    pub(super) third: bool,
}

#[derive(Default)]
pub(super) struct Held {
    keys: HashMap<String, u32>,
    buttons: Vec<MouseButton>,
}

pub(super) trait Hands: Sized {
    fn held(&mut self) -> &mut Held;
    fn press(&self, key: u32, down: bool);
    fn click(&self, button: MouseButton, down: bool);
    fn point(&mut self, at: (f64, f64));
    fn scroll(&mut self, across: f64, down: f64);
    /// The key at this place of the keyboard.
    fn named(&self, code: &str) -> Option<u32>;
    fn writing(&self, character: char) -> Option<Stroke>;
    /// The key for the third level of a layout.
    fn third(&self) -> Option<u32>;
    /// Says whether it could write any of the text.
    fn write(&mut self, text: &str) -> bool;

    /// Plays all but a text, which each desktop writes in parts.
    fn play(&mut self, input: &Input, at: Option<(f64, f64)>) {
        match input {
            Input::Mouse {
                action,
                button,
                delta_x,
                delta_y,
                modifiers,
                ..
            } => {
                if let Some(at) = at {
                    self.point(at);
                }
                match action {
                    MouseAction::Press => {
                        self.held().buttons.push(*button);
                        self.holding(*modifiers, |hands| hands.click(*button, true));
                    }
                    MouseAction::Release => {
                        self.held().buttons.retain(|held| held != button);
                        self.holding(*modifiers, |hands| hands.click(*button, false));
                    }
                    MouseAction::Wheel => {
                        self.holding(*modifiers, |hands| hands.scroll(*delta_x, *delta_y));
                    }
                    MouseAction::Move => {}
                }
            }
            Input::Key {
                action: KeyAction::Up,
                code,
                ..
            } => {
                if let Some(key) = self.held().keys.remove(code) {
                    self.press(key, false);
                }
            }
            Input::Key {
                key,
                code,
                text,
                modifiers,
                ..
            } => self.key(key, code, text.as_deref(), *modifiers),
            Input::Text { .. } => {}
        }
    }

    fn key(&mut self, character: &str, code: &str, text: Option<&str>, modifiers: u8) {
        let shortcut = modifiers & (CONTROL | META) != 0 && !is_modifier(code);
        if let Some(text) = text.filter(|text| !shortcut && typed(text))
            && self.write(text)
        {
            return;
        }
        let letter = single(character).filter(|_| shortcut);
        let by_letter = letter.and_then(|letter| self.writing(letter.to_ascii_lowercase()));
        let Some(key) = by_letter
            .map(|stroke| stroke.key)
            .or_else(|| self.named(code))
        else {
            return;
        };
        if let Some(repeated) = self.held().keys.insert(code.to_owned(), key) {
            self.press(repeated, false);
        }
        let modifiers = if is_modifier(code) { 0 } else { modifiers };
        self.holding(modifiers, |hands| hands.press(key, true));
    }

    /// Holds what the viewer holds, as far as its keys did not arrive.
    fn holding(&mut self, modifiers: u8, act: impl FnOnce(&mut Self)) {
        let mut added = Vec::new();
        for (bit, codes) in MODIFIERS {
            let held = &self.held().keys;
            if modifiers & bit != 0 && !codes.iter().any(|code| held.contains_key(*code)) {
                added.extend(self.named(codes[0]));
            }
        }
        for key in &added {
            self.press(*key, true);
        }
        act(self);
        for key in added.iter().rev() {
            self.press(*key, false);
        }
    }

    /// Writes one character, whatever is held.
    fn strike(&mut self, stroke: Stroke) {
        let third = self.third();
        let [shifts, _, alts, _] = MODIFIERS.map(|(_, codes)| codes.map(|code| self.named(code)));
        let held: Vec<u32> = self.held().keys.values().copied().collect();
        let mut lifted = Vec::new();
        let mut added = Vec::new();
        let mut held_shifts = shifts
            .into_iter()
            .flatten()
            .filter(|key| held.contains(key));
        if !stroke.shift {
            lifted.extend(held_shifts);
        } else if held_shifts.next().is_none() {
            added.extend(shifts[0].or(shifts[1]));
        }
        if let Some(third) = third {
            match (held.contains(&third), stroke.third) {
                (true, false) => lifted.push(third),
                (false, true) => added.push(third),
                _ => {}
            }
        }
        let alts = alts.into_iter().flatten();
        lifted.extend(alts.filter(|alt| Some(*alt) != third && held.contains(alt)));
        for key in &lifted {
            self.press(*key, false);
        }
        for key in &added {
            self.press(*key, true);
        }
        self.press(stroke.key, true);
        self.press(stroke.key, false);
        for key in added.iter().rev() {
            self.press(*key, false);
        }
        for key in lifted.iter().rev() {
            self.press(*key, true);
        }
    }

    fn let_go(&mut self) {
        let held = std::mem::take(self.held());
        for button in held.buttons {
            self.click(button, false);
        }
        for key in held.keys.into_values() {
            self.press(key, false);
        }
    }
}

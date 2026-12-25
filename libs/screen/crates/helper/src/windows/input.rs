use std::collections::HashMap;

use stream::viewer::{
    Input, KeyAction, MouseAction, MouseButton,
    modifier::{ALT, CONTROL, META, SHIFT},
};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        GetKeyState, GetKeyboardLayout, HKL, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE,
        KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
        KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC_EX, MAPVK_VSC_TO_VK_EX, MOUSE_EVENT_FLAGS,
        MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT,
        MapVirtualKeyExW, SendInput, ToUnicodeEx, VK_CAPITAL, VK_CONTROL, VK_MENU, VK_SHIFT,
        VkKeyScanExW,
    },
    WindowsAndMessaging::{
        GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    },
};

use super::sources::Placed;
use crate::{
    common::{is_modifier, single, typed},
    keys,
};

const WHEEL_PER_PIXEL: f64 = 1.2;
const KEEP_STATE: u32 = 4;
const FAR: f64 = 65535.0;
const ENTER: u16 = 0x001c;
const TAB: u16 = 0x000f;
const LEFT_SHIFT: u16 = 0x002a;
const ALT_GR: u16 = 0xe038;
const MODIFIERS: [(u8, [&str; 2], u16); 3] = [
    (SHIFT, ["ShiftLeft", "ShiftRight"], LEFT_SHIFT),
    (CONTROL, ["ControlLeft", "ControlRight"], 0x001d),
    (META, ["MetaLeft", "MetaRight"], 0xe05b),
];
const LEFT_ALT: u16 = 0x0038;
const SHIFT_STATE: u8 = 1;
const ALT_GR_STATE: u8 = 6;

#[derive(Debug, Clone, Copy)]
struct Stroke {
    scan: u16,
    shift: bool,
    alt_gr: bool,
}

struct Alt {
    code: String,
    down: bool,
    used: bool,
}

#[derive(Default)]
pub(super) struct Hands {
    keys: HashMap<String, u16>,
    alt: Option<Alt>,
    button: Option<MouseButton>,
    wheel: (f64, f64),
}

impl Hands {
    pub(super) fn let_go(&mut self) {
        self.wheel = (0.0, 0.0);
        let mut inputs: Vec<INPUT> = self
            .button
            .take()
            .and_then(released)
            .map(|flags| INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dwFlags: flags,
                        ..MOUSEINPUT::default()
                    },
                },
            })
            .into_iter()
            .collect();
        inputs.extend(self.keys.drain().map(|(_, pressed)| key(pressed, false)));
        if let Some(alt) = self.alt.take().filter(|alt| alt.down)
            && let Some(scan) = keys::key(&alt.code)
        {
            inputs.push(key(scan, false));
        }
        send(&inputs);
    }

    pub(super) fn play(&mut self, input: &Input, placed: &Placed) {
        match input {
            Input::Mouse {
                action,
                x,
                y,
                button,
                delta_x,
                delta_y,
                modifiers,
                ..
            } => {
                let at = placed.pixel(*x, *y);
                let inputs = match action {
                    MouseAction::Move => {
                        send(&[mouse(at, MOUSE_EVENT_FLAGS(0), 0)]);
                        return;
                    }
                    MouseAction::Press => {
                        self.hold_alt();
                        let flags = pressed(*button);
                        if flags.is_some() {
                            self.button = Some(*button);
                        }
                        flags.map(|flags| vec![mouse(at, flags, 0)])
                    }
                    MouseAction::Release => {
                        if self.button == Some(*button) {
                            self.button = None;
                        }
                        released(*button).map(|flags| vec![mouse(at, flags, 0)])
                    }
                    MouseAction::Wheel => {
                        self.hold_alt();
                        Some(self.scroll(at, *delta_x, *delta_y))
                    }
                };
                if let Some(inputs) = inputs {
                    send(&around(&self.missing(*modifiers), inputs));
                }
            }
            Input::Key {
                action,
                key,
                code,
                text,
                modifiers,
            } => self.key(
                *action == KeyAction::Down,
                key,
                code,
                text.as_deref(),
                *modifiers,
            ),
            Input::Text { text } => {
                self.lift_alt();
                self.type_text(text, layout());
            }
        }
    }

    fn scroll(&mut self, at: (f64, f64), delta_x: f64, delta_y: f64) -> Vec<INPUT> {
        self.wheel.0 = delta_x.mul_add(WHEEL_PER_PIXEL, self.wheel.0);
        self.wheel.1 = delta_y.mul_add(-WHEEL_PER_PIXEL, self.wheel.1);
        let (across, down) = (whole(&mut self.wheel.0), whole(&mut self.wheel.1));
        let mut inputs = vec![mouse(at, MOUSE_EVENT_FLAGS(0), 0)];
        if down != 0 {
            inputs.push(mouse(at, MOUSEEVENTF_WHEEL, down));
        }
        if across != 0 {
            inputs.push(mouse(at, MOUSEEVENTF_HWHEEL, across));
        }
        inputs
    }

    fn key(&mut self, down: bool, character: &str, code: &str, text: Option<&str>, modifiers: u8) {
        if matches!(code, "AltLeft" | "AltRight") {
            self.alt_key(down, code);
            return;
        }
        if !down {
            if let Some(pressed) = self.keys.remove(code) {
                send(&[key(pressed, false)]);
            }
            return;
        }
        if let Some(alt) = &mut self.alt {
            alt.used = true;
        }
        if is_modifier(code) {
            if let Some(scan) = keys::key(code) {
                self.press(code, scan, &[]);
            }
            return;
        }
        let text = text.filter(|text| typed(text));
        if text.is_none() && matches!(character, "" | "Dead") {
            return;
        }
        let layout = layout();
        let shortcut =
            modifiers & (CONTROL | META) != 0 || (modifiers & ALT != 0 && text.is_none());
        if !shortcut
            && let Some(text) = text
            && !code.starts_with("Numpad")
        {
            self.lift_alt();
            let placed = keys::key(code).map(|scan| Stroke {
                scan,
                shift: !self.shifts().is_empty(),
                alt_gr: false,
            });
            match placed.filter(|stroke| types(*stroke, text, layout)) {
                Some(stroke) => self.press(code, stroke.scan, &[]),
                None => self.type_text(text, layout),
            }
            return;
        }
        let pressed = if shortcut {
            single(character)
                .and_then(|letter| stroke(letter, layout))
                .map(|stroke| stroke.scan)
                .or_else(|| keys::key(code))
        } else {
            keys::key(code)
        };
        if let Some(pressed) = pressed {
            self.hold_alt();
            let added = self.missing(modifiers);
            self.press(code, pressed, &added);
        }
    }

    fn type_text(&self, text: &str, layout: HKL) {
        let shifts = self.shifts();
        let mut inputs = Vec::new();
        let mut characters = text.chars().peekable();
        while let Some(character) = characters.next() {
            let named = match character {
                '\r' => {
                    characters.next_if_eq(&'\n');
                    Some(ENTER)
                }
                '\n' => Some(ENTER),
                '\t' => Some(TAB),
                _ => None,
            };
            if let Some(scan) = named {
                inputs.extend([key(scan, true), key(scan, false)]);
            } else if let Some(stroke) = stroke(character, layout) {
                strike(&mut inputs, stroke, &shifts);
            } else {
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    inputs.extend([packet(*unit, true), packet(*unit, false)]);
                }
            }
        }
        send(&inputs);
    }

    fn press(&mut self, code: &str, pressed: u16, added: &[u16]) {
        let mut inputs = Vec::new();
        if let Some(earlier) = self.keys.insert(code.to_owned(), pressed)
            && earlier != pressed
        {
            inputs.push(key(earlier, false));
        }
        inputs.extend(around(added, vec![key(pressed, true)]));
        send(&inputs);
    }

    fn shifts(&self) -> Vec<u16> {
        ["ShiftLeft", "ShiftRight"]
            .into_iter()
            .filter_map(|code| self.keys.get(code).copied())
            .collect()
    }

    fn missing(&self, modifiers: u8) -> Vec<u16> {
        let mut missing: Vec<u16> = MODIFIERS
            .into_iter()
            .filter(|(bit, codes, _)| {
                modifiers & bit != 0 && !codes.iter().any(|code| self.keys.contains_key(*code))
            })
            .map(|(_, _, scan)| scan)
            .collect();
        if modifiers & ALT != 0 && self.alt.is_none() {
            missing.push(LEFT_ALT);
        }
        missing
    }

    fn alt_key(&mut self, down: bool, code: &str) {
        if down {
            if self.alt.is_none() {
                self.alt = Some(Alt {
                    code: code.to_owned(),
                    down: false,
                    used: false,
                });
            }
            return;
        }
        let Some(alt) = self.alt.take_if(|alt| alt.code == code) else {
            return;
        };
        let Some(place) = keys::key(code) else {
            return;
        };
        if alt.down {
            send(&[key(place, false)]);
        } else if !alt.used {
            send(&[key(place, true), key(place, false)]);
        }
    }

    fn hold_alt(&mut self) {
        let Some(alt) = &mut self.alt else {
            return;
        };
        alt.used = true;
        if !alt.down
            && let Some(scan) = keys::key(&alt.code)
        {
            alt.down = true;
            send(&[key(scan, true)]);
        }
    }

    fn lift_alt(&mut self) {
        let Some(alt) = &mut self.alt else {
            return;
        };
        alt.used = true;
        if alt.down
            && let Some(scan) = keys::key(&alt.code)
        {
            alt.down = false;
            send(&[key(scan, false)]);
        }
    }
}

fn layout() -> HKL {
    // SAFETY: no out pointer is passed, and thread 0 selects this thread's layout.
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)) }
}

fn stroke(character: char, layout: HKL) -> Option<Stroke> {
    let mut units = [0; 2];
    let [unit] = character.encode_utf16(&mut units) else {
        return None;
    };
    // SAFETY: `VkKeyScanExW` only reads the layout that `layout` names.
    let found = unsafe { VkKeyScanExW(*unit, layout) };
    if found == -1 {
        return None;
    }
    let [virtual_key, state] = found.to_le_bytes();
    // SAFETY: `MapVirtualKeyExW` only reads the layout that `layout` names.
    let scan =
        unsafe { MapVirtualKeyExW(u32::from(virtual_key), MAPVK_VK_TO_VSC_EX, Some(layout)) };
    let scan = u16::try_from(scan).ok().filter(|scan| *scan != 0)?;
    let alt_gr = state & ALT_GR_STATE == ALT_GR_STATE;
    let shift = state & SHIFT_STATE != 0;
    let text = character.to_string();
    [shift, !shift]
        .into_iter()
        .map(|shift| Stroke {
            scan,
            shift,
            alt_gr,
        })
        .find(|stroke| types(*stroke, &text, layout))
}

fn strike(inputs: &mut Vec<INPUT>, stroke: Stroke, shifts: &[u16]) {
    let lifted = if stroke.shift { &[][..] } else { shifts };
    let added: Vec<u16> = [
        (stroke.shift && shifts.is_empty()).then_some(LEFT_SHIFT),
        stroke.alt_gr.then_some(ALT_GR),
    ]
    .into_iter()
    .flatten()
    .collect();
    inputs.extend(lifted.iter().map(|shift| key(*shift, false)));
    inputs.extend(added.iter().map(|pressed| key(*pressed, true)));
    inputs.extend([key(stroke.scan, true), key(stroke.scan, false)]);
    inputs.extend(added.iter().rev().map(|pressed| key(*pressed, false)));
    inputs.extend(lifted.iter().map(|shift| key(*shift, true)));
}

fn types(stroke: Stroke, text: &str, layout: HKL) -> bool {
    // SAFETY: `MapVirtualKeyExW` only reads the layout that `layout` names.
    let virtual_key =
        unsafe { MapVirtualKeyExW(u32::from(stroke.scan), MAPVK_VSC_TO_VK_EX, Some(layout)) };
    if virtual_key == 0 {
        return false;
    }
    let mut state = [0_u8; 256];
    if stroke.shift {
        state[usize::from(VK_SHIFT.0)] = 0x80;
    }
    if stroke.alt_gr {
        state[usize::from(VK_CONTROL.0)] = 0x80;
        state[usize::from(VK_MENU.0)] = 0x80;
    }
    // SAFETY: `GetKeyState` takes a key code and no pointers.
    if unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1 != 0 {
        state[usize::from(VK_CAPITAL.0)] = 1;
    }
    let mut units = [0_u16; 8];
    // SAFETY: `state` is the 256-byte key state, and `units` passes its own length.
    let written = unsafe {
        ToUnicodeEx(
            virtual_key,
            u32::from(stroke.scan & 0xff),
            &state,
            &mut units,
            KEEP_STATE,
            Some(layout),
        )
    };
    usize::try_from(written)
        .ok()
        .and_then(|written| units.get(..written))
        .is_some_and(|units| String::from_utf16(units).is_ok_and(|typed| typed == text))
}

fn around(added: &[u16], inputs: Vec<INPUT>) -> Vec<INPUT> {
    added
        .iter()
        .map(|modifier| key(*modifier, true))
        .chain(inputs)
        .chain(added.iter().rev().map(|modifier| key(*modifier, false)))
        .collect()
}

fn packet(unit: u16, down: bool) -> INPUT {
    keyboard(KEYBDINPUT {
        wScan: unit,
        dwFlags: if down {
            KEYEVENTF_UNICODE
        } else {
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
        },
        ..KEYBDINPUT::default()
    })
}

/// The key with this scan code goes down or up.
fn key(scan: u16, down: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if scan & 0xff00 == 0xe000 {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    keyboard(KEYBDINPUT {
        wScan: scan & 0xff,
        dwFlags: flags,
        ..KEYBDINPUT::default()
    })
}

fn keyboard(ki: KEYBDINPUT) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    }
}

fn mouse(at: (f64, f64), flags: MOUSE_EVENT_FLAGS, turn: i32) -> INPUT {
    // SAFETY: `GetSystemMetrics` takes no pointers.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: normalized(at.0, left, width),
                dy: normalized(at.1, top, height),
                mouseData: u32::from_ne_bytes(turn.to_ne_bytes()),
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | flags,
                ..MOUSEINPUT::default()
            },
        },
    }
}

fn normalized(at: f64, start: i32, extent: i32) -> i32 {
    ((at - f64::from(start)) * FAR / f64::from((extent - 1).max(1)))
        .round()
        .clamp(0.0, FAR) as i32
}

fn whole(turn: &mut f64) -> i32 {
    let taken = turn.trunc().clamp(f64::from(i32::MIN), f64::from(i32::MAX));
    *turn -= taken;
    taken as i32
}

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    // SAFETY: every `INPUT` is fully initialized, and the size is `size_of::<INPUT>()`.
    unsafe {
        SendInput(
            inputs,
            i32::try_from(size_of::<INPUT>()).unwrap_or_default(),
        )
    };
}

fn pressed(button: MouseButton) -> Option<MOUSE_EVENT_FLAGS> {
    match button {
        MouseButton::Left => Some(MOUSEEVENTF_LEFTDOWN),
        MouseButton::Right => Some(MOUSEEVENTF_RIGHTDOWN),
        MouseButton::Middle => Some(MOUSEEVENTF_MIDDLEDOWN),
        MouseButton::None => None,
    }
}

fn released(button: MouseButton) -> Option<MOUSE_EVENT_FLAGS> {
    match button {
        MouseButton::Left => Some(MOUSEEVENTF_LEFTUP),
        MouseButton::Right => Some(MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => Some(MOUSEEVENTF_MIDDLEUP),
        MouseButton::None => None,
    }
}

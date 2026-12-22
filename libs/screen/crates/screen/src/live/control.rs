use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use stream::viewer::{Input, Pressed};

use super::Live;
use crate::link::{ToHelper, WindowId};

const CONTROL: u8 = 2;

const META: u8 = 4;

// A tap can finish before the previous writer drains. Only finish that
// gesture; a second action needs the new writer's first acknowledged frame.
pub(super) struct InitialGesture {
    pub(super) generation: u64,
    pub(super) at: Instant,
    held: Pressed,
    pub(super) events: Vec<Input>,
}

impl Live {
    pub(super) fn can_bind(&self, id: u64, target: Option<WindowId>, generation: u64) -> bool {
        match (self.pinned, target) {
            (Some((current, _)), None) => current == id,
            (_, Some(target)) => {
                self.available()
                    && self.access.input
                    && self.sources.windows.iter().any(|w| w.identity() == target)
                    && match self.pinned {
                        None => generation == 1,
                        Some(bound) => bound == (id, target),
                    }
            }
            _ => false,
        }
    }

    pub(super) fn interrupted(&mut self, physical: bool, obstructed: bool) {
        self.authorized.store(0, Ordering::Release);
        for seat in self.seats.values_mut() {
            seat.initial = None;
        }
        self.release_inputs();
        self.writer = None;
        self.catalog.send_modify(|current| {
            current.interruption = current.interruption.wrapping_add(1);
            if physical {
                current.physical = current.physical.wrapping_add(1);
            }
            current.obstructed = obstructed;
        });
        self.publish();
    }

    pub(super) fn window_input(
        &mut self,
        viewer: &str,
        generation: u64,
        mut input: Input,
        now: Instant,
    ) {
        if !self.available()
            || !self.access.input
            || self.capture.is_none()
            || self.resizing.is_some()
        {
            return;
        }
        if let Input::Mouse { x, y, .. } = &mut input
            && let Some((width, height, _)) = self.source.and_then(|at| self.sources.size(at))
        {
            *x = x.clamp(0.0, (width - 1.0).max(0.0));
            *y = y.clamp(0.0, (height - 1.0).max(0.0));
        }
        let Some(seat) = self.seats.get_mut(viewer).filter(|s| s.watching) else {
            return;
        };
        if let Some(gesture) = &mut seat.initial {
            if now.duration_since(gesture.at) >= Duration::from_secs(2) {
                seat.initial = None;
            } else if gesture.generation == generation
                && !gesture.held.idle()
                && gesture.held.accept(&input)
            {
                if gesture.events.len() == 128 {
                    seat.initial = None;
                } else {
                    gesture.events.push(input);
                }
            }
            return;
        }
        if !seat.fresh && !input.releases() || self.fence.is_some() {
            return;
        }
        if let Some((id, number, epoch)) = &self.writer {
            if id == viewer && *epoch == generation && *number == seat.number {
                self.input(viewer, input, now);
            }
        } else if input.takes_control()
            && let Some(window) = &seat.window
        {
            let mut held = Pressed::default();
            if held.accept(&input) && (window.begin_input)(generation) {
                seat.initial = Some(InitialGesture {
                    generation,
                    at: now,
                    held,
                    events: vec![input],
                });
            }
        }
    }

    pub(super) fn input(&mut self, viewer: &str, input: Input, now: Instant) {
        let Some(seat) = self.seats.get(viewer).filter(|seat| seat.watching) else {
            return;
        };
        let input = if cfg!(target_os = "macos") || !seat.command_key {
            input
        } else {
            command_as_control(input)
        };
        if input.takes_control() {
            if self.take_control(viewer) {
                self.update_capture();
            }
        } else if self.control.as_deref() != Some(viewer) && !(self.pressed.idle() && input.hover())
        {
            return;
        }
        if !self.pressed.accept(&input) {
            return;
        }
        if self.pinned.is_some() && !input.hover() {
            self.catalog.send_if_modified(|catalog| {
                if catalog
                    .last_input
                    .is_some_and(|at| now.duration_since(at) < Duration::from_secs(1))
                {
                    return false;
                }
                catalog.last_input = Some(now);
                true
            });
        }
        self.raise_pace(now);
        self.send_input(input);
    }

    fn send_input(&mut self, input: Input) {
        if self.pinned.is_some() {
            self.say(ToHelper::WindowInput {
                serial: self.serial,
                input,
            });
        } else {
            self.say(ToHelper::Input { input });
        }
    }

    pub(super) fn take_control(&mut self, viewer: &str) -> bool {
        if self.control.as_deref() == Some(viewer)
            || !self.seats.get(viewer).is_some_and(|seat| seat.watching)
        {
            return false;
        }
        self.release_inputs();
        self.control = Some(viewer.to_owned());
        self.dirty = true;
        true
    }

    pub(super) fn release_inputs(&mut self) {
        let held = std::mem::take(&mut self.pressed);
        for input in held.released() {
            self.send_input(input);
        }
    }

    pub(super) fn changed_watchers(&mut self) {
        if self.writer.as_ref().is_some_and(|(name, number, _)| {
            !self
                .seats
                .get(name)
                .is_some_and(|s| s.watching && s.number == *number)
        }) {
            self.interrupted(false, false);
        }
        if self
            .control
            .as_ref()
            .is_none_or(|control| !self.seats.get(control).is_some_and(|seat| seat.watching))
        {
            self.release_inputs();
            self.control = self
                .seats
                .iter()
                .filter(|(_, seat)| seat.watching)
                .min_by_key(|(_, seat)| seat.number)
                .map(|(viewer, _)| viewer.clone());
        }
        let mut watchers: Vec<_> = self
            .seats
            .values()
            .filter(|seat| seat.watching)
            .map(|seat| (seat.viewer.id.clone(), seat.viewer.name.clone()))
            .collect();
        watchers.sort();
        let mut names: Vec<_> = watchers.iter().map(|(_, name)| name.clone()).collect();
        names.extend(self.operator.iter().cloned());
        if self.pinned.is_some() {
            self.catalog
                .send_modify(|catalog| catalog.watchers = watchers);
        }
        names.sort();
        names.dedup();
        let notice = (!names.is_empty()).then(|| (self.calls.notice)(&names));
        self.say(ToHelper::Notice { notice });
        self.update_capture();
        self.dirty = true;
    }
}

fn command_as_control(input: Input) -> Input {
    const CONTROL_KEY_CODE: u32 = 0x11;
    let swap = |modifiers: u8| {
        if modifiers & META == 0 {
            modifiers
        } else {
            (modifiers & !META) | CONTROL
        }
    };
    match input {
        Input::Key {
            action,
            key,
            code,
            text,
            key_code,
            modifiers,
        } => {
            let (key, code, key_code) = match code.as_str() {
                "MetaLeft" => (
                    "Control".to_owned(),
                    "ControlLeft".to_owned(),
                    CONTROL_KEY_CODE,
                ),
                "MetaRight" => (
                    "Control".to_owned(),
                    "ControlRight".to_owned(),
                    CONTROL_KEY_CODE,
                ),
                _ => (key, code, key_code),
            };
            Input::Key {
                action,
                key,
                code,
                text,
                key_code,
                modifiers: swap(modifiers),
            }
        }
        Input::Mouse {
            action,
            x,
            y,
            button,
            clicks,
            delta_x,
            delta_y,
            modifiers,
        } => Input::Mouse {
            action,
            x,
            y,
            button,
            clicks,
            delta_x,
            delta_y,
            modifiers: swap(modifiers),
        },
        text @ Input::Text { .. } => text,
    }
}

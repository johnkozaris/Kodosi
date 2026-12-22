use std::time::{Duration, Instant};

use stream::viewer::{
    Input, Pressed,
    modifier::{CONTROL, META},
};
use tokio::sync::oneshot;

use super::{Live, tokio_now};
use crate::link::{Source, ToHelper, WindowId};

const FENCE_LIMIT: Duration = Duration::from_secs(3);
const GESTURE_LIMIT: Duration = Duration::from_secs(2);
const MOST_IN_GESTURE: usize = 128;

/// A wish to hold a window, to change who works in it, or to give it back.
pub(crate) struct Bind {
    pub(crate) id: u64,
    /// Nothing gives the window back.
    pub(crate) target: Option<WindowId>,
    pub(crate) generation: u64,
    pub(crate) writer: Option<String>,
    pub(crate) operator: Option<String>,
}

/// The window that someone holds. Only its writer works in it.
pub(super) struct Bound {
    pub(super) id: u64,
    pub(super) target: WindowId,
    operator: Option<String>,
    writer: Option<Writer>,
    fence: Option<Fence>,
}

struct Writer {
    viewer: String,
    place: u64,
    generation: u64,
}

/// A change that the helper has not agreed to yet. Nobody types until then.
struct Fence {
    writer: Option<Writer>,
    ends: bool,
    until: Instant,
    reply: oneshot::Sender<bool>,
}

impl Bound {
    pub(super) fn ends(&self) -> bool {
        self.fence.as_ref().is_some_and(|fence| fence.ends)
    }

    pub(super) fn hangs(&self, now: Instant) -> bool {
        self.fence.as_ref().is_some_and(|fence| now >= fence.until)
    }

    pub(super) fn has_writer(&self) -> bool {
        self.writer.is_some()
    }

    /// The generation of the writer, if this place of the viewer is it.
    pub(super) fn generation_of(&self, viewer: &str, place: u64) -> Option<u64> {
        let writer = self.writer.as_ref()?;
        (writer.viewer == viewer && writer.place == place).then_some(writer.generation)
    }
}

/// What a viewer began before it was the writer. A tap can end before the last writer is gone, so
/// it is finished then. A second action needs a picture that the new writer has seen.
pub(super) struct Gesture {
    generation: u64,
    at: Instant,
    held: Pressed,
    events: Vec<Input>,
}

impl Live {
    pub(super) fn lists(&self, target: WindowId) -> bool {
        let mut windows = self.sources.windows.iter();
        windows.any(|window| window.identity() == target)
    }

    fn can_bind(&self, wish: &Bind) -> bool {
        match (&self.bound, wish.target) {
            (Some(bound), None) => bound.id == wish.id,
            (bound, Some(target)) => {
                self.available()
                    && self.access.input
                    && self.lists(target)
                    && bound.as_ref().map_or(wish.generation == 1, |bound| {
                        bound.fence.is_none() && (bound.id, bound.target) == (wish.id, target)
                    })
            }
            (None, None) => false,
        }
    }

    /// The answer comes once the helper agreed.
    pub(crate) fn bind(&mut self, wish: Bind, reply: oneshot::Sender<bool>) {
        let watches = |viewer: &String| self.watches(viewer);
        if !self.can_bind(&wish) || !wish.writer.as_ref().is_none_or(watches) {
            let _ = reply.send(false);
            return;
        }
        let writer = wish.writer.and_then(|viewer| {
            let place = self.seats.get(&viewer)?.place.number;
            Some(Writer {
                viewer,
                place,
                generation: wish.generation,
            })
        });
        self.release_inputs();
        self.line.take_back();
        for (viewer, seat) in &mut self.seats {
            seat.gesture.take_if(|gesture| {
                writer.as_ref().is_none_or(|writer| {
                    (&writer.viewer, writer.place) != (viewer, seat.place.number)
                        || writer.generation != gesture.generation
                })
            });
        }
        self.copied = None;
        self.serial = self.serial.wrapping_add(1);
        let writing = writer.is_some();
        let fence = Fence {
            writer,
            ends: wish.target.is_none(),
            until: tokio_now() + FENCE_LIMIT,
            reply,
        };
        match (&mut self.bound, wish.target) {
            // It changes hands in the middle of another change, so nobody knows what holds.
            (Some(bound), None) if bound.fence.is_some() => {
                self.over = true;
                return;
            }
            (Some(bound), Some(_)) => {
                (bound.writer, bound.fence) = (None, Some(fence));
            }
            (bound, target) => {
                let target = target.or(bound.as_ref().map(|bound| bound.target));
                let Some(target) = target else { return };
                *bound = Some(Bound {
                    id: wish.id,
                    target,
                    operator: wish.operator.filter(|_| !fence.ends),
                    writer: None,
                    fence: Some(fence),
                });
                for viewer in self.seats.keys() {
                    self.flow.leave(viewer);
                }
                self.seats.clear();
                self.changed_watchers();
                self.show(None);
            }
        }
        if let Some(target) = wish.target {
            self.show(Some(Source::Window { id: target.id }));
        }
        self.say(ToHelper::Fence {
            serial: self.serial,
            target: wish.target,
            writing,
        });
        self.dirty = true;
    }

    pub(super) fn fenced(&mut self, serial: u64, accepted: bool) {
        let fence = self.bound.as_mut().and_then(|bound| bound.fence.take());
        let Some(fence) = fence.filter(|_| accepted && serial == self.serial) else {
            self.over = true;
            return;
        };
        if fence.ends {
            self.bound = None;
            self.chosen = false;
            self.failed_at = None;
            self.show(self.pick());
        } else if let Some(writer) = fence.writer {
            let latest = self.flow.latest();
            let seat = self.seats.get_mut(&writer.viewer);
            let Some(seat) = seat.filter(|seat| seat.watching && seat.place.number == writer.place)
            else {
                self.over = true;
                return;
            };
            (seat.fresh_after, seat.fresh) = (latest, false);
            self.take_control(&writer.viewer);
            self.update_capture();
            if let Some(bound) = &mut self.bound {
                bound.writer = Some(writer);
            }
            self.publish();
            self.flow.refresh();
        } else {
            self.publish();
        }
        let _ = fence.reply.send(true);
    }

    /// Nobody works in the window any more: `physical` because of the person at the computer,
    /// `obstructed` because something is over it.
    pub(super) fn interrupted(&mut self, physical: bool, obstructed: bool) {
        let Some(bound) = &mut self.bound else {
            return;
        };
        bound.writer = None;
        for seat in self.seats.values_mut() {
            seat.gesture = None;
        }
        self.release_inputs();
        self.line.take_back();
        self.catalog.send_modify(|catalog| {
            catalog.interruption = catalog.interruption.wrapping_add(1);
            if physical {
                catalog.physical = catalog.physical.wrapping_add(1);
            }
            catalog.obstructed = obstructed;
        });
        self.publish();
    }

    /// The viewer shows this picture.
    pub(super) fn shown(&mut self, viewer: &str, frame: u32, now: Instant) {
        let Some(seat) = self.seats.get_mut(viewer) else {
            return;
        };
        let newer = frame.wrapping_sub(seat.fresh_after);
        if newer == 0 || newer > self.flow.latest().wrapping_sub(seat.fresh_after) {
            return;
        }
        seat.fresh = true;
        let place = seat.place.number;
        let writes = (self.bound.as_ref()).and_then(|bound| bound.generation_of(viewer, place));
        if writes.is_some()
            && let Some(gesture) = seat.gesture.take()
            && writes == Some(gesture.generation)
            && now.duration_since(gesture.at) < GESTURE_LIMIT
            && self.takes_window_input()
        {
            for input in gesture.events {
                self.input(viewer, input, now);
            }
        }
    }

    fn takes_window_input(&self) -> bool {
        self.available() && self.access.input && self.capture.is_some() && self.resizing.is_none()
    }

    pub(super) fn window_input(
        &mut self,
        viewer: &str,
        generation: u64,
        mut input: Input,
        now: Instant,
    ) {
        if !self.takes_window_input() {
            return;
        }
        if let Input::Mouse { x, y, .. } = &mut input
            && let Some((width, height, _)) = self.source.and_then(|at| self.sources.size(at))
        {
            *x = x.clamp(0.0, (width - 1.0).max(0.0));
            *y = y.clamp(0.0, (height - 1.0).max(0.0));
        }
        let (Some(seat), Some(bound)) = (self.seats.get_mut(viewer), &self.bound) else {
            return;
        };
        if !seat.watching {
            return;
        }
        if let Some(gesture) = &mut seat.gesture {
            if now.duration_since(gesture.at) >= GESTURE_LIMIT {
                seat.gesture = None;
            } else if gesture.generation == generation
                && !gesture.held.idle()
                && gesture.held.accept(&input)
            {
                if gesture.events.len() == MOST_IN_GESTURE {
                    seat.gesture = None;
                } else {
                    gesture.events.push(input);
                }
            }
            return;
        }
        if !seat.fresh && !input.releases() || bound.fence.is_some() {
            return;
        }
        if bound.has_writer() {
            if bound.generation_of(viewer, seat.place.number) == Some(generation) {
                self.input(viewer, input, now);
            }
        } else if input.takes_control()
            && let Some(window) = &seat.window
        {
            let mut held = Pressed::default();
            if held.accept(&input) && (window.begin_input)(generation) {
                seat.gesture = Some(Gesture {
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
        if self.bound.is_some() && !input.hover() {
            self.catalog.send_if_modified(|catalog| {
                let since = catalog.last_input.map(|at| now.duration_since(at));
                let news = since.is_none_or(|since| since >= Duration::from_secs(1));
                if news {
                    catalog.last_input = Some(now);
                }
                news
            });
        }
        self.flow.acted(now);
        self.send_input(input);
    }

    fn send_input(&mut self, input: Input) {
        let passes = input.hover() && !self.pressed.dragging();
        let message = if self.bound.is_some() {
            ToHelper::WindowInput {
                serial: self.serial,
                input,
            }
        } else {
            ToHelper::Input { input }
        };
        self.line.say(message, passes);
    }

    pub(super) fn take_control(&mut self, viewer: &str) -> bool {
        if self.control.as_deref() == Some(viewer) || !self.watches(viewer) {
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
        let writer = self.bound.as_ref().and_then(|bound| bound.writer.as_ref());
        if writer.is_some_and(|writer| {
            let seat = self.seats.get(&writer.viewer);
            !seat.is_some_and(|seat| seat.watching && seat.place.number == writer.place)
        }) {
            self.interrupted(false, false);
        }
        if !self
            .control
            .as_ref()
            .is_some_and(|control| self.watches(control))
        {
            self.release_inputs();
            self.control = self
                .seats
                .iter()
                .filter(|(_, seat)| seat.watching)
                .min_by_key(|(_, seat)| seat.place.number)
                .map(|(viewer, _)| viewer.clone());
        }
        let mut watchers: Vec<_> = self
            .seats
            .values()
            .filter(|seat| seat.watching)
            .map(|seat| (seat.place.viewer.id.clone(), seat.place.viewer.name.clone()))
            .collect();
        watchers.sort();
        let mut names: Vec<_> = watchers.iter().map(|(_, name)| name.clone()).collect();
        if let Some(bound) = &self.bound {
            names.extend(bound.operator.clone());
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

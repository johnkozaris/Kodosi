use std::time::{Duration, Instant};

use stream::viewer::{self, MouseAction, MouseButton};

use super::{
    Live, MOST_TEXT, News, Seat, cut,
    tabs::{BLANK, Navigation, Selection},
};
use crate::{
    input,
    link::ToEngine,
    message::{Act, Input, Motion, Pointer},
};

const POINTER_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);

pub(super) struct Control {
    pub(super) viewer: String,
    pub(super) selection: Option<Selection>,
    pub(super) deadline: tokio::time::Instant,
    pub(super) navigation: Option<Navigation>,
}

impl Control {
    pub(super) fn of(viewer: &str) -> Self {
        Self {
            viewer: viewer.to_owned(),
            selection: None,
            deadline: tokio::time::Instant::now(),
            navigation: None,
        }
    }
}

pub(super) struct Copied {
    pub(super) viewer: String,
    pub(super) text: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Actor {
    Person,
    Agent,
}

impl Live {
    pub(super) fn point(&mut self, viewer: &str, x: f64, y: f64) {
        let Some(seat) = self.seats.get(viewer) else {
            return;
        };
        let person = &seat.place.viewer.person;
        let pointer = Pointer {
            viewer: viewer.to_owned(),
            person: person.clone(),
            name: seat.place.viewer.name.clone(),
            x,
            y,
        };
        if self.state.pointers.contains(&pointer) {
            return;
        }
        put(&mut self.state.pointers, &pointer);
        if self
            .seats
            .values()
            .any(|other| other.watching.is_some() && other.place.viewer.person != *person)
        {
            self.moved.insert(viewer.to_owned());
        }
    }

    pub(super) fn forget_pointer(&mut self, viewer: &str) {
        self.state.pointers.retain(|p| p.viewer != viewer);
        self.moved.remove(viewer);
    }

    pub(super) fn publish_motion(&mut self) {
        self.next_motion = Instant::now() + POINTER_INTERVAL;
        for pointer in self
            .state
            .pointers
            .iter()
            .filter(|p| self.moved.contains(&p.viewer))
        {
            for seat in self.seats.values() {
                if seat.watching.is_some() && seat.place.viewer.person != pointer.person {
                    seat.place.mailbox.put(|news| match news {
                        Some(News::State(mut state)) => {
                            put(&mut state.pointers, pointer);
                            News::State(state)
                        }
                        Some(News::Motion(mut moved)) => {
                            put(&mut moved.motion, pointer);
                            News::Motion(moved)
                        }
                        None => News::Motion(Motion {
                            motion: vec![pointer.clone()],
                        }),
                    });
                }
            }
        }
        self.moved.clear();
    }

    /// An agent works in this window. It takes over from the people when it acts.
    pub(super) fn driven(&mut self, acting: bool) {
        self.used_at = Instant::now();
        if !acting {
            return;
        }
        self.interrupt_input();
        self.cancel_navigation();
        self.dismiss_chooser();
        self.may_download = true;
        self.actor = Actor::Agent;
    }

    pub(super) fn acted(&mut self, viewer: &str) {
        self.actor = Actor::Person;
        if let Some(waiting) = &self.chooser
            && self
                .seats
                .get(viewer)
                .is_none_or(|seat| seat.place.number != waiting.seat)
        {
            self.dismiss_chooser();
        }
        if !self.in_control(viewer) {
            self.interrupt_input();
            self.control = Some(Control::of(viewer));
        }
    }

    pub(super) fn opened(&mut self, viewer: &str) {
        let person = |view: &str| {
            let seat = self.seats.get(view)?;
            Some(&seat.place.viewer.person)
        };
        let own = self.control.as_ref().is_some_and(|control| {
            self.device.idle()
                && control.viewer != viewer
                && person(viewer).is_some()
                && person(&control.viewer) == person(viewer)
        });
        if own {
            self.close_menu(None);
            self.dismiss_chooser();
            self.control = Some(Control::of(viewer));
        }
    }

    pub(super) fn in_control(&self, viewer: &str) -> bool {
        self.control
            .as_ref()
            .is_some_and(|control| control.viewer == viewer)
    }

    pub(super) fn gone(&mut self, left: &Seat) {
        let left = &left.place.viewer;
        self.forget_pointer(&left.id);
        if self.in_control(&left.id) {
            self.interrupt_input();
            self.control = self
                .seats
                .values()
                .map(|seat| &seat.place)
                .min_by_key(|place| (place.viewer.person != left.person, place.number))
                .map(|place| Control::of(&place.viewer.id));
        }
        self.follow();
    }

    pub(super) fn interrupt_input(&mut self) {
        self.close_menu(None);
        self.device.interrupt(&self.engine.devtools);
    }

    pub(super) fn input(&mut self, viewer: &str, event: Input) {
        let switching = self.switching();
        let (acts, activity) = match &event {
            Input::Device(_) if self.state.dialog.is_some() => return,
            Input::Device(input) => {
                if let viewer::Input::Mouse { x, y, .. } = input {
                    self.point(viewer, *x, *y);
                }
                let acts = input.takes_control();
                if switching
                    || (!acts && !self.in_control(viewer) && !(self.device.idle() && input.hover()))
                {
                    return;
                }
                let hover = matches!(
                    input,
                    viewer::Input::Mouse {
                        action: MouseAction::Move,
                        button: MouseButton::None,
                        ..
                    }
                );
                (acts, !hover)
            }
            Input::Browser(Act::Paste { menu, .. } | Act::Choose { menu, .. }) => {
                let Some(open) = self.state.menu.as_ref() else {
                    return;
                };
                if switching
                    || !self.in_control(viewer)
                    || open.id != *menu
                    || open.viewer != viewer
                {
                    return;
                }
                if let Input::Browser(Act::Paste { text, .. }) = &event
                    && (open.context.is_none()
                        || text.is_empty()
                        || text.len() > MOST_TEXT
                        || text.contains('\0'))
                {
                    return;
                }
                (true, true)
            }
            Input::Browser(Act::Dialog { id, .. })
                if self.state.dialog.as_ref().is_none_or(|d| d.id != *id) =>
            {
                return;
            }
            Input::Browser(Act::Back | Act::Forward) if switching => return,
            Input::Browser(Act::Files { .. } | Act::CancelInput) => (false, false),
            Input::Browser(_) => (true, true),
        };
        if activity {
            self.used_at = Instant::now();
            self.used.send_replace(Some(self.used_at));
        }
        if acts {
            self.acted(viewer);
        }
        match event {
            Input::Device(input) => {
                let moving = matches!(
                    input,
                    viewer::Input::Mouse {
                        action: MouseAction::Move,
                        ..
                    }
                );
                self.dispatch(input);
                if moving {
                    return;
                }
            }
            Input::Browser(act) => self.act(viewer, act),
        }
        self.follow();
    }

    fn dispatch(&mut self, input: viewer::Input) {
        let starts = matches!(
            input,
            viewer::Input::Mouse {
                action: MouseAction::Press,
                ..
            } | viewer::Input::Key {
                action: viewer::KeyAction::Down,
                ..
            } | viewer::Input::Text { .. }
        );
        if let Some(session) = self.active_session()
            && self.device.send(&self.engine.devtools, session, input)
        {
            self.may_download |= starts;
        }
    }

    pub(super) fn act(&mut self, viewer: &str, act: Act) {
        match act {
            Act::CancelInput => {
                if self.in_control(viewer) {
                    // A viewer can lose focus to the context menu itself.
                    self.device.interrupt(&self.engine.devtools);
                }
            }
            Act::Open { address } => self.navigate(Navigation::Open(input::address(&address))),
            Act::Back | Act::Forward => {
                self.interrupt_input();
                if let Some(tab) = self.front().map(|tab| tab.id) {
                    self.may_download = true;
                    self.engine.command(match act {
                        Act::Back => ToEngine::Back { tab },
                        _ => ToEngine::Forward { tab },
                    });
                }
            }
            Act::Reload => self.navigate(Navigation::Reload),
            Act::Tab { id } => {
                if let Some(tab) = self.known_tab(&id) {
                    self.engine.command(ToEngine::Activate { tab });
                    self.select(Selection::Tab(tab));
                }
            }
            Act::NewTab => {
                let ask = self.engine.open_tab(self.id, BLANK);
                self.select(Selection::New(ask));
            }
            Act::CloseTab { id } => {
                if let Some(tab) = self.known_tab(&id) {
                    if self.front().is_some_and(|front| front.id == tab) {
                        self.interrupt_input();
                    }
                    self.engine.command(ToEngine::CloseTab { tab });
                }
            }
            Act::Choose { choice, .. } => self.close_menu(choice),
            Act::Paste { text, .. } => {
                self.close_menu(None);
                self.dispatch(viewer::Input::Text { text });
            }
            Act::Dialog { id, accept, text } => {
                self.answer_dialog(id, accept, text);
            }
            Act::Files { chooser, paths } => self.give_files(viewer, &chooser, &paths),
            Act::Adblock { enabled, site } => self.set_adblock(site, enabled),
        }
    }

    pub(crate) fn copy(&mut self, text: &str) {
        if self.actor == Actor::Agent {
            return;
        }
        if let Some(viewer) = self.control.as_ref().map(|control| control.viewer.clone()) {
            self.copied = Some(Copied {
                viewer,
                text: cut(text, MOST_TEXT),
            });
            self.dirty = true;
        }
    }
}

/// Each viewer has one pointer.
fn put(pointers: &mut Vec<Pointer>, pointer: &Pointer) {
    let mut known = pointers.iter_mut();
    match known.find(|known| known.viewer == pointer.viewer) {
        Some(known) => known.clone_from(pointer),
        None => pointers.push(pointer.clone()),
    }
}

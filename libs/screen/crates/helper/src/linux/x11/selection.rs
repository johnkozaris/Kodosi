//! The clipboard of an X server: what the viewer put there, and what someone copies.

use screen::link::MOST_CLIPBOARD;
use tokio::sync::mpsc;
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    protocol::{
        Event as Happened,
        xfixes::{self, ConnectionExt as _},
        xproto::{
            self, Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
            SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use super::problem;
use crate::{
    desktop::Event,
    linux::{away::Presence, clipboard::PRIVATE},
};

struct Atoms {
    clipboard: Atom,
    utf8: Atom,
    targets: Atom,
    text: Atom,
    incr: Atom,
    private: Atom,
    landing: Atom,
}

impl Atoms {
    fn intern(x: &RustConnection) -> Result<Self, String> {
        let atom = |name: &[u8]| -> Result<Atom, String> {
            Ok(x.intern_atom(false, name)
                .map_err(problem)?
                .reply()
                .map_err(problem)?
                .atom)
        };
        Ok(Self {
            clipboard: atom(b"CLIPBOARD")?,
            utf8: atom(b"UTF8_STRING")?,
            targets: atom(b"TARGETS")?,
            text: atom(b"TEXT")?,
            incr: atom(b"INCR")?,
            private: atom(PRIVATE.as_bytes())?,
            landing: atom(b"KODOSI_SCREEN_CLIPBOARD")?,
        })
    }
}

pub(super) struct Selection {
    root: Window,
    window: Window,
    atoms: Atoms,
    events: mpsc::UnboundedSender<Event>,
    presence: Option<Presence>,
    put: Option<String>,
    reading: Option<u64>,
    requestor: Option<Window>,
    incoming: Option<Vec<u8>>,
}

impl Selection {
    pub(super) fn open(
        x: &RustConnection,
        root: Window,
        events: mpsc::UnboundedSender<Event>,
        presence: Option<Presence>,
    ) -> Result<Self, String> {
        let window = hidden_window(x, root)?;
        let atoms = Atoms::intern(x)?;
        if x.xfixes_query_version(5, 0)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some()
        {
            drop(x.xfixes_select_selection_input(
                window,
                atoms.clipboard,
                xfixes::SelectionEventMask::SET_SELECTION_OWNER,
            ));
        }
        Ok(Self {
            root,
            window,
            atoms,
            events,
            presence,
            put: None,
            reading: None,
            requestor: None,
            incoming: None,
        })
    }

    fn available(&self) -> bool {
        self.presence.as_ref().and_then(Presence::away).is_none()
    }

    /// Tells what is copied from now on, as this reading.
    pub(super) fn follow(&mut self, x: &RustConnection, reading: Option<u64>) {
        self.cancel(x);
        self.reading = reading;
    }

    pub(super) fn put(&mut self, x: &RustConnection, text: String) -> bool {
        if !self.available() {
            return false;
        }
        self.cancel(x);
        drop(x.set_selection_owner(self.window, self.atoms.clipboard, CURRENT_TIME));
        let owner = x
            .get_selection_owner(self.atoms.clipboard)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map(|reply| reply.owner);
        self.put = (owner == Some(self.window)).then_some(text);
        self.put.is_some()
    }

    pub(super) fn cancel(&mut self, x: &RustConnection) {
        self.incoming = None;
        if let Some(window) = self.requestor.take() {
            drop(x.destroy_window(window));
        }
    }

    pub(super) fn happened(&mut self, x: &RustConnection, happened: &Happened) {
        match happened {
            Happened::XfixesSelectionNotify(changed)
                if changed.selection == self.atoms.clipboard =>
            {
                self.cancel(x);
                if self.available()
                    && self.reading.is_some()
                    && changed.owner != self.window
                    && changed.owner != NONE
                {
                    self.requestor = hidden_window(x, self.root).ok();
                    self.convert(x, self.atoms.targets, changed.timestamp);
                }
            }
            Happened::SelectionNotify(converted)
                if Some(converted.requestor) == self.requestor
                    && converted.selection == self.atoms.clipboard =>
            {
                if converted.target == self.atoms.targets {
                    self.forms_arrive(x, converted);
                } else if converted.target == self.atoms.utf8
                    && converted.property == self.atoms.landing
                {
                    self.copied_arrives(x);
                }
            }
            Happened::PropertyNotify(changed)
                if Some(changed.window) == self.requestor
                    && changed.atom == self.atoms.landing
                    && changed.state == xproto::Property::NEW_VALUE
                    && self.incoming.is_some() =>
            {
                self.copied_part_arrives(x);
            }
            Happened::SelectionRequest(request) => self.give(x, request),
            Happened::SelectionClear(cleared) if cleared.selection == self.atoms.clipboard => {
                self.put = None;
            }
            _ => {}
        }
    }

    fn give(&self, x: &RustConnection, request: &SelectionRequestEvent) {
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let given = match &self.put {
            Some(text) if request.selection == self.atoms.clipboard => {
                if request.target == self.atoms.targets {
                    let targets = [
                        self.atoms.targets,
                        self.atoms.utf8,
                        self.atoms.text,
                        AtomEnum::STRING.into(),
                    ];
                    x.change_property32(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        AtomEnum::ATOM,
                        &targets,
                    )
                    .is_ok()
                } else if [self.atoms.utf8, self.atoms.text, AtomEnum::STRING.into()]
                    .contains(&request.target)
                {
                    x.change_property8(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        self.atoms.utf8,
                        text.as_bytes(),
                    )
                    .is_ok()
                } else {
                    false
                }
            }
            _ => false,
        };
        let answer = SelectionNotifyEvent {
            response_type: xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if given { property } else { NONE },
        };
        drop(x.send_event(false, request.requestor, EventMask::NO_EVENT, answer));
    }

    fn convert(&self, x: &RustConnection, target: Atom, time: xproto::Timestamp) {
        let Some(window) = self.requestor else {
            return;
        };
        drop(x.convert_selection(
            window,
            self.atoms.clipboard,
            target,
            self.atoms.landing,
            time,
        ));
    }

    fn forms_arrive(&self, x: &RustConnection, converted: &SelectionNotifyEvent) {
        if converted.property == self.atoms.landing
            && self.available()
            && let Some(landed) = self.landed(x)
            && landed.type_ == u32::from(AtomEnum::ATOM)
            && let Some(forms) = landed.value32()
            && permitted_text(forms, self.atoms.utf8, self.atoms.private)
        {
            self.convert(x, self.atoms.utf8, converted.time);
        }
    }

    fn copied_arrives(&mut self, x: &RustConnection) {
        let Some(landed) = self.landed(x) else {
            return;
        };
        if landed.type_ == self.atoms.incr {
            self.incoming = Some(Vec::new());
        } else {
            self.copied(landed.value);
        }
    }

    fn copied_part_arrives(&mut self, x: &RustConnection) {
        let Some(landed) = self.landed(x) else {
            self.incoming = None;
            return;
        };
        let Some(mut incoming) = self.incoming.take() else {
            return;
        };
        if landed.value.is_empty() {
            self.copied(incoming);
        } else if incoming.len() + landed.value.len() <= MOST_CLIPBOARD {
            incoming.extend_from_slice(&landed.value);
            self.incoming = Some(incoming);
        }
    }

    fn landed(&self, x: &RustConnection) -> Option<xproto::GetPropertyReply> {
        let longest = u32::try_from(MOST_CLIPBOARD.div_ceil(4)).ok()?;
        x.get_property(
            true,
            self.requestor?,
            self.atoms.landing,
            AtomEnum::ANY,
            0,
            longest,
        )
        .ok()?
        .reply()
        .ok()
        .filter(|landed| landed.bytes_after == 0)
    }

    fn copied(&self, bytes: Vec<u8>) {
        if bytes.is_empty() || bytes.len() > MOST_CLIPBOARD {
            return;
        }
        if let Some(reading) = self.reading
            && let Ok(text) = String::from_utf8(bytes)
        {
            drop(self.events.send(Event::Copied { reading, text }));
        }
    }
}

fn hidden_window(x: &RustConnection, root: Window) -> Result<Window, String> {
    let window = x.generate_id().map_err(problem)?;
    x.create_window(
        0,
        window,
        root,
        -1,
        -1,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .map_err(problem)?;
    Ok(window)
}

fn permitted_text(forms: impl Iterator<Item = Atom>, utf8: Atom, private: Atom) -> bool {
    let mut offered = false;
    for form in forms {
        if form == private {
            return false;
        }
        offered |= form == utf8;
    }
    offered
}

#[cfg(test)]
mod tests {
    #[test]
    fn clipboard_requires_an_explicit_non_private_text_offer() {
        let permitted = |forms: &[u32]| super::permitted_text(forms.iter().copied(), 7, 8);
        assert!(permitted(&[1, 7]));
        assert!(!permitted(&[]));
        assert!(!permitted(&[1]));
        assert!(!permitted(&[7, 8]));
        assert!(!permitted(&[8, 7]));
    }
}

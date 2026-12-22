use std::{
    collections::HashMap,
    os::fd::{AsFd as _, OwnedFd},
    sync::Arc,
    thread::JoinHandle,
};

use rustix::event::{EventfdFlags, PollFd, PollFlags};
use screen::link::{MOST_CLIPBOARD, Window as Source, WindowId};
use stream::viewer::{Input, KeyAction, MouseAction, MouseButton};
use tokio::sync::{mpsc, oneshot};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    protocol::{
        Event as Happened,
        randr::{self, ConnectionExt as _},
        xfixes::{self, ConnectionExt as _},
        xinput::KeyEventFlags,
        xproto::{
            self, Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Mapping,
            PropMode, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
        },
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};
use xkeysym::Keysym;

use super::{Monitor, Server, keys, problem, window};
use crate::{
    common::{MESSAGES, is_modifier, single, typed},
    linux::{
        away::Presence,
        clipboard::PRIVATE,
        hand::{Hand, Pending, placed},
    },
    session::Event,
};

const ALT: u8 = 1;
const CONTROL: u8 = 2;
const META: u8 = 4;
const SHIFT: u8 = 8;
const MODIFIERS: [(u8, Keysym); 4] = [
    (SHIFT, Keysym::Shift_L),
    (CONTROL, Keysym::Control_L),
    (ALT, Keysym::Alt_L),
    (META, Keysym::Super_L),
];
const WHEEL_STEP: f64 = 100.0;
const MOST_NOTCHES: f64 = 20.0;
const WHEEL_UP: u8 = 4;
const WHEEL_DOWN: u8 = 5;
const WHEEL_LEFT: u8 = 6;
const WHEEL_RIGHT: u8 = 7;
const LEVELS: [Level; 4] = [
    Level {
        index: 0,
        shift: false,
        third: false,
    },
    Level {
        index: 1,
        shift: true,
        third: false,
    },
    Level {
        index: 4,
        shift: false,
        third: true,
    },
    Level {
        index: 5,
        shift: true,
        third: true,
    },
];

type Step = Box<dyn FnOnce(&mut Desked) + Send>;

/// The way to the thread that has the connection to the X server.
pub(super) struct Desk {
    steps: mpsc::Sender<Step>,
    wake: Arc<OwnedFd>,
    thread: Option<JoinHandle<()>>,
    pub(super) takes_input: bool,
}

impl Desk {
    pub(super) async fn open(
        server: Server,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
        presence: Option<Presence>,
    ) -> Result<Self, String> {
        let wake = rustix::event::eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map_err(|error| error.to_string())?;
        let wake = Arc::new(wake);
        let (steps, mut taken) = mpsc::channel(MESSAGES);
        let (ready, opened) = oneshot::channel();
        let woken = Arc::clone(&wake);
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-desk".to_owned())
            .spawn(
                move || match Desked::open(server, events.clone(), hand, presence) {
                    Ok(mut desked) => {
                        drop(ready.send(Ok(desked.takes_input)));
                        desked.run(&mut taken, &woken);
                        desked.end();
                        drop(events.send(Event::Gone(None)));
                    }
                    Err(problem) => drop(ready.send(Err(problem))),
                },
            )
            .map_err(|error| error.to_string())?;
        let takes_input = opened
            .await
            .unwrap_or_else(|_| Err("the X server did not answer".to_owned()))?;
        Ok(Self {
            steps,
            wake,
            thread: Some(thread),
            takes_input,
        })
    }

    pub(super) async fn tell(&self, step: impl FnOnce(&mut Desked) + Send + 'static) {
        if self.steps.send(Box::new(step)).await.is_ok() {
            wake(&self.wake);
        }
    }

    pub(super) async fn ask<R: Send + 'static>(
        &self,
        step: impl FnOnce(&mut Desked) -> R + Send + 'static,
    ) -> Option<R> {
        let (reply, answer) = oneshot::channel();
        self.tell(move |desk| drop(reply.send(step(desk)))).await;
        answer.await.ok()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.steps, mpsc::channel(1).0));
        wake(&self.wake);
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn wake(fd: &OwnedFd) {
    let _ = rustix::io::write(fd, &1_u64.to_ne_bytes());
}

#[derive(Debug, Clone, Copy)]
struct Level {
    index: usize,
    shift: bool,
    third: bool,
}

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

struct Keyboard {
    first: u8,
    per: usize,
    keysyms: Vec<u32>,
    spares: Vec<u8>,
    next_spare: usize,
    lent: Vec<u8>,
}

impl Keyboard {
    fn read(x: &RustConnection) -> Result<Self, String> {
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

    fn reread(&mut self, x: &RustConnection) {
        if let Ok(mut read) = Self::read(x) {
            read.spares.retain(|spare| !self.lent.contains(spare));
            read.spares.extend(self.lent.iter().copied());
            read.lent = std::mem::take(&mut self.lent);
            read.next_spare = self.next_spare;
            *self = read;
        }
    }

    fn find(&self, keysym: Keysym) -> Option<(u8, Level)> {
        let keysym = keysym.raw();
        if keysym == 0 {
            return None;
        }
        LEVELS.into_iter().find_map(|level| {
            self.keysyms
                .chunks(self.per)
                .position(|keysyms| keysyms.get(level.index) == Some(&keysym))
                .and_then(|place| self.first.checked_add(u8::try_from(place).ok()?))
                .map(|key| (key, level))
        })
    }

    fn key(&self, keysym: Keysym) -> Option<u8> {
        self.find(keysym).map(|(key, _)| key).or_else(|| {
            let place = self
                .keysyms
                .chunks(self.per)
                .position(|keysyms| keysyms.contains(&keysym.raw()))?;
            self.first.checked_add(u8::try_from(place).ok()?)
        })
    }

    fn third(&self) -> Option<u8> {
        self.key(Keysym::ISO_Level3_Shift)
            .or_else(|| self.key(Keysym::Mode_switch))
    }

    fn lend(&mut self, x: &RustConnection, keysym: Keysym) -> Option<u8> {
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
        Some(spare)
    }

    fn give_back(&mut self, x: &RustConnection) {
        let Ok(per) = u8::try_from(self.per) else {
            return;
        };
        let empty = vec![0; self.per];
        for spare in self.lent.drain(..) {
            drop(x.change_keyboard_mapping(1, spare, per, &empty));
        }
    }
}

fn pixel((x, y): (f64, f64)) -> (i16, i16) {
    let whole = |at: f64| at.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
    (whole(x), whole(y))
}

fn clipboard_window(x: &RustConnection, root: Window) -> Result<Window, String> {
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

struct Directed {
    target: WindowId,
    /// Someone holds the window, instead of only looking at it.
    held: bool,
}

pub(super) struct Desked {
    x: RustConnection,
    takes_input: bool,
    root: Window,
    window: Window,
    atoms: Atoms,
    keyboard: Keyboard,
    windows: Option<window::Catalog>,
    directed: Option<Directed>,
    events: mpsc::UnboundedSender<Event>,
    hand: Arc<Hand>,
    presence: Option<Presence>,
    injected: HashMap<u16, bool>,
    held: HashMap<String, u8>,
    pressed: Vec<u8>,
    at: Option<(i16, i16)>,
    wheel: (f64, f64),
    put: Option<String>,
    reading: Option<u64>,
    requestor: Option<Window>,
    incoming: Option<Vec<u8>>,
}

impl Desked {
    fn open(
        server: Server,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
        presence: Option<Presence>,
    ) -> Result<Self, String> {
        let (x, screen) = server
            .connect()
            .map_err(|unreached| unreached.report(&events))?;
        let root = x
            .setup()
            .roots
            .get(screen)
            .ok_or("the X server has no such screen")?
            .root;
        let window = clipboard_window(&x, root)?;
        let atoms = Atoms::intern(&x)?;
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
        if x.randr_query_version(1, 5)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some()
        {
            drop(x.randr_select_input(root, randr::NotifyMask::SCREEN_CHANGE));
        }
        let takes_input = x
            .xtest_get_version(2, 2)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some();
        let keyboard = Keyboard::read(&x)?;
        let windows = window::Catalog::open(&x, root);
        x.flush().map_err(problem)?;
        Ok(Self {
            x,
            takes_input,
            root,
            window,
            atoms,
            keyboard,
            windows,
            directed: None,
            events,
            hand,
            presence,
            injected: HashMap::new(),
            held: HashMap::new(),
            pressed: Vec::new(),
            at: None,
            wheel: (0.0, 0.0),
            put: None,
            reading: None,
            requestor: None,
            incoming: None,
        })
    }

    fn read_events(&mut self) -> Option<bool> {
        let mut read = false;
        while let Some(event) = self.x.poll_for_event().ok()? {
            self.happened(&event);
            read = true;
        }
        Some(read)
    }

    fn run(&mut self, taken: &mut mpsc::Receiver<Step>, wake: &OwnedFd) {
        while let Some(mut busy) = self.read_events() {
            loop {
                match taken.try_recv() {
                    Ok(step) => {
                        busy = true;
                        step(self);
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => return,
                }
            }
            if self.x.flush().is_err() {
                return;
            }
            // Waiting for a reply can queue events inside x11rb, where `poll` does not see them.
            if busy {
                continue;
            }
            let mut fds = [
                PollFd::new(self.x.stream(), PollFlags::IN),
                PollFd::new(wake, PollFlags::IN),
            ];
            match rustix::event::poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => return,
            }
            let mut woken = [0; 8];
            let _ = rustix::io::read(wake.as_fd(), &mut woken);
        }
    }

    fn end(&mut self) {
        self.cancel_read();
        self.let_go();
        self.keyboard.give_back(&self.x);
        drop(self.x.flush());
    }

    fn available(&self) -> bool {
        self.presence.as_ref().and_then(Presence::away).is_none()
    }

    /// Hears the person at the computer over this window.
    pub(super) fn direct(&mut self, target: Option<WindowId>, held: bool) -> Option<()> {
        self.let_go();
        self.at = None;
        self.injected.clear();
        let earlier = self.directed.take();
        if let Some(target) = target {
            let windows = self.windows.as_ref()?;
            windows.current(&self.x, target)?;
            windows.listen(&self.x, !held)?;
            self.directed = Some(Directed { target, held });
        } else if earlier.is_some() {
            self.windows.as_ref()?.unlisten(&self.x)?;
        }
        self.x.get_input_focus().ok()?.reply().ok().map(drop)
    }

    pub(super) fn is_held(&self, target: WindowId) -> bool {
        let directed = self.directed.as_ref();
        directed.is_some_and(|directed| directed.held && directed.target == target)
    }

    pub(super) fn raise(&self, window: WindowId) -> Option<()> {
        self.windows.as_ref()?.activate(&self.x, window)
    }

    pub(super) fn windows(&mut self) -> Vec<Source> {
        let windows = self.windows.as_mut();
        windows.map_or_else(Vec::new, |windows| windows.list(&self.x))
    }

    pub(super) fn follow_copies(&mut self, reading: Option<u64>) {
        self.cancel_read();
        self.reading = reading;
    }

    // Some apps ignore events that another program sends them (XSendEvent): a terminal always,
    // GTK while another window covers it. So the X server makes real input, which goes to
    // whatever is on top, or has the focus.
    pub(super) fn reach(&self, target: WindowId, input: &Input) -> Option<Option<(f64, f64)>> {
        let windows = self.windows.as_ref()?;
        let bounds = windows.current(&self.x, target)?;
        let Some(at) = placed(input, bounds.origin()) else {
            return window::focused(&self.x, target).then_some(None);
        };
        (bounds.holds(at) && windows.under(&self.x, target, pixel(at))).then_some(Some(at))
    }

    fn lost(&mut self, window: Window) {
        if !self.windows.as_mut().is_some_and(|w| w.forget(window)) {
            return;
        }
        let native = u64::from(window);
        if self.is_directed_at(native) {
            self.direct(None, false);
        }
        drop(self.events.send(Event::Closed(native)));
    }

    fn is_directed_at(&self, native: u64) -> bool {
        let directed = self.directed.as_ref();
        directed.is_some_and(|directed| directed.target.native == native)
    }

    /// The person at the computer pressed something, or moved the pointer.
    fn touched(&mut self, device: u16, pressed: Option<bool>) {
        let Some(Directed { target, held }) = self.directed else {
            return;
        };
        if pressed.is_none() && (held || self.hand.busy())
            || *self
                .injected
                .entry(device)
                .or_insert_with(|| window::injected(&self.x, device))
        {
            return;
        }
        if held {
            self.hand.touched();
        }
        let inside = if pressed == Some(true) {
            window::focused(&self.x, target)
        } else {
            window::pointed(&self.x, target)
        };
        if !inside {
            return;
        }
        self.let_go();
        if held {
            drop(self.events.send(Event::Interrupted));
        } else {
            self.hand.touched();
        }
    }

    fn happened(&mut self, happened: &Happened) {
        match happened {
            Happened::DestroyNotify(event) => self.lost(event.window),
            Happened::UnmapNotify(event) => self.lost(event.window),
            Happened::ConfigureNotify(event) if self.is_directed_at(event.window.into()) => {
                drop(self.events.send(Event::Changed));
            }
            Happened::XinputHierarchy(_) | Happened::XinputDeviceChanged(_) => {
                self.injected.clear()
            }
            Happened::XinputRawKeyPress(event) => {
                if !event.flags.contains(KeyEventFlags::KEY_REPEAT) {
                    self.touched(event.sourceid, Some(true));
                }
            }
            Happened::XinputRawButtonPress(event) => self.touched(event.sourceid, Some(false)),
            Happened::XinputRawMotion(event) => self.touched(event.sourceid, None),
            Happened::MappingNotify(changed)
                if changed.request == Mapping::KEYBOARD || changed.request == Mapping::MODIFIER =>
            {
                self.keyboard.reread(&self.x);
            }
            Happened::RandrScreenChangeNotify(_) => drop(self.events.send(Event::Changed)),
            Happened::XfixesSelectionNotify(changed)
                if changed.selection == self.atoms.clipboard =>
            {
                self.cancel_read();
                if self.available()
                    && self.reading.is_some()
                    && changed.owner != self.window
                    && changed.owner != NONE
                {
                    self.requestor = clipboard_window(&self.x, self.root).ok();
                    self.convert(self.atoms.targets, changed.timestamp);
                }
            }
            Happened::SelectionNotify(converted)
                if Some(converted.requestor) == self.requestor
                    && converted.selection == self.atoms.clipboard =>
            {
                if converted.target == self.atoms.targets {
                    self.forms_arrive(converted);
                } else if converted.target == self.atoms.utf8
                    && converted.property == self.atoms.landing
                {
                    self.copied_arrives();
                }
            }
            Happened::PropertyNotify(changed)
                if Some(changed.window) == self.requestor
                    && changed.atom == self.atoms.landing
                    && changed.state == xproto::Property::NEW_VALUE
                    && self.incoming.is_some() =>
            {
                self.copied_part_arrives();
            }
            Happened::SelectionRequest(request) => self.give_clipboard(request),
            Happened::SelectionClear(cleared) if cleared.selection == self.atoms.clipboard => {
                self.put = None;
            }
            _ => {}
        }
    }

    pub(super) fn monitors(&self) -> Vec<Monitor> {
        let listed = self
            .x
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map_or_else(Vec::new, |reply| reply.monitors);
        let mut monitors: Vec<(bool, Monitor)> = listed
            .into_iter()
            .filter(|monitor| monitor.width > 0 && monitor.height > 0)
            .map(|monitor| {
                (
                    monitor.primary,
                    Monitor {
                        x: monitor.x,
                        y: monitor.y,
                        width: monitor.width,
                        height: monitor.height,
                    },
                )
            })
            .collect();
        monitors.sort_by_key(|(primary, _)| !primary);
        if monitors.is_empty()
            && let Some(geometry) = self
                .x
                .get_geometry(self.root)
                .ok()
                .and_then(|asked| asked.reply().ok())
        {
            monitors.push((
                true,
                Monitor {
                    x: 0,
                    y: 0,
                    width: geometry.width,
                    height: geometry.height,
                },
            ));
        }
        monitors.into_iter().map(|(_, monitor)| monitor).collect()
    }

    pub(super) fn play(&mut self, pending: &Pending) -> bool {
        if !pending.current(&self.hand) {
            return false;
        }
        match &pending.input {
            Input::Mouse {
                action,
                button,
                delta_x,
                delta_y,
                modifiers,
                ..
            } => {
                let Some(at) = pending.at else { return false };
                self.point(at);
                match action {
                    MouseAction::Press => {
                        self.holding(*modifiers, |desk| desk.button(*button, true));
                    }
                    MouseAction::Release => {
                        self.holding(*modifiers, |desk| desk.button(*button, false));
                    }
                    MouseAction::Wheel => {
                        self.holding(*modifiers, |desk| desk.scroll(*delta_x, *delta_y));
                    }
                    MouseAction::Move => {}
                }
            }
            Input::Key {
                action,
                key,
                code,
                text,
                modifiers,
                ..
            } => self.key(
                *action == KeyAction::Down,
                key,
                code,
                text.as_deref(),
                *modifiers,
            ),
            Input::Text { text } => self.type_text(text, Some(pending)),
        }
        true
    }

    fn point(&mut self, at: (f64, f64)) {
        let at = pixel(at);
        // Window capture does not observe the desktop pointer. Only display
        // capture can confirm that the pointer is still where we left it.
        if self.directed.is_none()
            && self.at == Some(at)
            && self.hand.showed((f64::from(at.0), f64::from(at.1)))
        {
            return;
        }
        drop(self.x.xtest_fake_input(
            xproto::MOTION_NOTIFY_EVENT,
            0,
            CURRENT_TIME,
            self.root,
            at.0,
            at.1,
            0,
        ));
        self.at = Some(at);
        self.hand.put((f64::from(at.0), f64::from(at.1)));
    }

    fn button(&mut self, button: MouseButton, down: bool) {
        let number = match button {
            MouseButton::Left => 1,
            MouseButton::Middle => 2,
            MouseButton::Right => 3,
            MouseButton::None => return,
        };
        self.click(number, down);
        self.pressed.retain(|pressed| *pressed != number);
        if down {
            self.pressed.push(number);
        }
    }

    fn click(&self, button: u8, down: bool) {
        let kind = if down {
            xproto::BUTTON_PRESS_EVENT
        } else {
            xproto::BUTTON_RELEASE_EVENT
        };
        drop(
            self.x
                .xtest_fake_input(kind, button, CURRENT_TIME, self.root, 0, 0, 0),
        );
    }

    fn scroll(&mut self, delta_x: f64, delta_y: f64) {
        self.wheel.0 += delta_x;
        self.wheel.1 += delta_y;
        let notches = [
            (notches(&mut self.wheel.1), WHEEL_UP, WHEEL_DOWN),
            (notches(&mut self.wheel.0), WHEEL_LEFT, WHEEL_RIGHT),
        ];
        for (notches, back, forth) in notches {
            let button = if notches > 0 { forth } else { back };
            for _ in 0..notches.unsigned_abs() {
                self.click(button, true);
                self.click(button, false);
            }
        }
    }

    fn key(&mut self, down: bool, character: &str, code: &str, text: Option<&str>, modifiers: u8) {
        if !down {
            if let Some(key) = self.held.remove(code) {
                self.press(key, false);
            }
            return;
        }
        let shortcut = modifiers & (CONTROL | META) != 0 && !is_modifier(code);
        if let Some(text) = text.filter(|text| !shortcut && typed(text)) {
            self.type_text(text, None);
            return;
        }
        let by_letter = shortcut
            .then(|| single(character))
            .flatten()
            .and_then(|letter| {
                self.keyboard
                    .find(Keysym::from_char(letter.to_ascii_lowercase()))
            })
            .map(|(key, _)| key);
        let Some(key) = by_letter.or_else(|| self.keyboard.key(keys::keysym(code)?)) else {
            return;
        };
        if let Some(repeated) = self.held.insert(code.to_owned(), key) {
            self.press(repeated, false);
        }
        if is_modifier(code) {
            self.press(key, true);
        } else {
            self.holding(modifiers, |desk| desk.press(key, true));
        }
    }

    fn holding(&mut self, modifiers: u8, act: impl FnOnce(&mut Self)) {
        let added: Vec<u8> = MODIFIERS
            .into_iter()
            .filter(|(bit, _)| modifiers & bit != 0)
            .filter_map(|(_, keysym)| self.keyboard.key(keysym))
            .filter(|key| !self.holds(*key))
            .collect();
        for key in &added {
            self.press(*key, true);
        }
        act(self);
        for key in added.iter().rev() {
            self.press(*key, false);
        }
    }

    fn holds(&self, key: u8) -> bool {
        self.held.values().any(|held| *held == key)
    }

    fn press(&self, key: u8, down: bool) {
        let kind = if down {
            xproto::KEY_PRESS_EVENT
        } else {
            xproto::KEY_RELEASE_EVENT
        };
        drop(
            self.x
                .xtest_fake_input(kind, key, CURRENT_TIME, self.root, 0, 0, 0),
        );
    }

    fn type_text(&mut self, text: &str, pending: Option<&Pending>) {
        let mut characters = text.chars().peekable();
        while let Some(character) = characters.next() {
            if pending.is_some_and(|p| !p.current(&self.hand)) {
                break;
            }
            let keysym = match character {
                '\r' if characters.peek() == Some(&'\n') => continue,
                '\n' | '\r' => Keysym::Return,
                '\t' => Keysym::Tab,
                character => Keysym::from_char(character),
            };
            let stroke = self.keyboard.find(keysym).or_else(|| {
                let spare = self.keyboard.lend(&self.x, keysym)?;
                Some((spare, LEVELS[0]))
            });
            if let Some((key, level)) = stroke {
                self.stroke(key, level);
            }
        }
    }

    fn stroke(&self, key: u8, level: Level) {
        let third = self.keyboard.third();
        let held = |key: &u8| self.holds(*key);
        let shifts: Vec<u8> = [Keysym::Shift_L, Keysym::Shift_R]
            .into_iter()
            .filter_map(|keysym| self.keyboard.key(keysym))
            .collect();
        let mut lifted = Vec::new();
        let mut added = Vec::new();
        if !level.shift {
            lifted.extend(shifts.iter().copied().filter(held));
        } else if !shifts.iter().any(held)
            && let Some(shift) = shifts.first()
        {
            added.push(*shift);
        }
        if let Some(third) = third {
            match (held(&third), level.third) {
                (true, false) => lifted.push(third),
                (false, true) => added.push(third),
                _ => {}
            }
        }
        lifted.extend(
            [Keysym::Alt_L, Keysym::Alt_R]
                .into_iter()
                .filter_map(|keysym| self.keyboard.key(keysym))
                .filter(|alt| Some(*alt) != third && held(alt)),
        );
        for key in &lifted {
            self.press(*key, false);
        }
        for key in &added {
            self.press(*key, true);
        }
        self.press(key, true);
        self.press(key, false);
        for key in added.iter().rev() {
            self.press(*key, false);
        }
        for key in lifted.iter().rev() {
            self.press(*key, true);
        }
    }

    pub(super) fn let_go(&mut self) {
        for (_, key) in std::mem::take(&mut self.held) {
            self.press(key, false);
        }
        for button in std::mem::take(&mut self.pressed) {
            self.click(button, false);
        }
        self.wheel = (0.0, 0.0);
    }

    pub(super) fn take_clipboard(&mut self, text: String) -> bool {
        if !self.available() {
            return false;
        }
        self.cancel_read();
        drop(
            self.x
                .set_selection_owner(self.window, self.atoms.clipboard, CURRENT_TIME),
        );
        let owner = self
            .x
            .get_selection_owner(self.atoms.clipboard)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map(|reply| reply.owner);
        self.put = (owner == Some(self.window)).then_some(text);
        self.put.is_some()
    }

    fn give_clipboard(&self, request: &SelectionRequestEvent) {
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
                    self.x
                        .change_property32(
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
                    self.x
                        .change_property8(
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
        drop(
            self.x
                .send_event(false, request.requestor, EventMask::NO_EVENT, answer),
        );
    }

    fn cancel_read(&mut self) {
        self.incoming = None;
        if let Some(window) = self.requestor.take() {
            drop(self.x.destroy_window(window));
        }
    }

    fn convert(&self, target: Atom, time: xproto::Timestamp) {
        let Some(window) = self.requestor else {
            return;
        };
        drop(self.x.convert_selection(
            window,
            self.atoms.clipboard,
            target,
            self.atoms.landing,
            time,
        ));
    }

    fn forms_arrive(&self, converted: &SelectionNotifyEvent) {
        if converted.property == self.atoms.landing
            && self.available()
            && let Some(landed) = self.landed()
            && landed.type_ == u32::from(AtomEnum::ATOM)
            && let Some(forms) = landed.value32()
            && permitted_text(forms, self.atoms.utf8, self.atoms.private)
        {
            self.convert(self.atoms.utf8, converted.time);
        }
    }

    fn copied_arrives(&mut self) {
        let Some(landed) = self.landed() else {
            return;
        };
        if landed.type_ == self.atoms.incr {
            self.incoming = Some(Vec::new());
        } else {
            self.copied(landed.value);
        }
    }

    fn copied_part_arrives(&mut self) {
        let Some(landed) = self.landed() else {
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

    fn landed(&self) -> Option<xproto::GetPropertyReply> {
        let longest = u32::try_from(MOST_CLIPBOARD.div_ceil(4)).ok()?;
        self.x
            .get_property(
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

fn notches(pixels: &mut f64) -> i32 {
    let taken = (*pixels / WHEEL_STEP).trunc();
    if taken.abs() > MOST_NOTCHES {
        *pixels = 0.0;
        return MOST_NOTCHES.copysign(taken) as i32;
    }
    *pixels = taken.mul_add(-WHEEL_STEP, *pixels);
    taken as i32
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

    #[test]
    fn a_wheel_turn_clicks_a_bounded_number_of_notches() {
        let mut pixels = 250.0;
        assert_eq!(super::notches(&mut pixels), 2);
        assert!((pixels - 50.0).abs() < f64::EPSILON);
        let mut flung = -1e300;
        assert_eq!(super::notches(&mut flung), -20);
        assert!(flung.abs() < f64::EPSILON);
    }
}
